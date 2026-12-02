// SPDX-License-Identifier: BSD-2-Clause-Patent
// OneiOS, hosted kernel: the FairPlayIOKit service of a guest with no Secure Enclave.
//
// THIS IS NOT A SECURITY BOUNDARY, and it IS NOT THE REAL FAIRPLAY. The real kext
// (com.apple.driver.FairPlayIOKit) is obfuscated (calls through computed tables) and left out of the kernel
// collection (FORCE_OUT: kernel/prelink/README.md "Which kexts"). droidvm saw fairplayd's services hang
// lockdownd and the apps behind it without a service of this name. This file stands the service back up so
// that fairplayd's IOKit channel completes instead of hanging:
//
//   - the IORegistry class "FairPlayIOKit" exists (fairplayd's IOServiceGetMatchingService finds it), and
//   - IOServiceOpen succeeds and every IOConnectCallMethod selector is answered at once with a defined status
//     and logged once per selector and process, exactly as the software AppleKeyStore treats libaks's queries
//     (kernel/patches/oneios-hosted/keystore): selector N answers succeed as an open handshake, everything
//     else returns kIOReturn(0xe00002c7) — "not answered by this service" — with the calling process named,
//     so the boot log records the real selector ABI fairplayd uses on the first staged boot.
//
// The handshake set (selectors 0-5, no outputs, like libaks's) answers "open/init" so a selector 0 does not
// make the client drop and reopen the connection on every call while the ABI is unknown.  There is no
// FairPlay crypto here and none is claimed: the real DRM key/attestation operations need Apple's per-device
// key material (a Secure Enclave / attestation this phone has no path to), so every other selector is a
// logged refusal, and a full App Store sign-in remains out of reach until evidence from the staged boots
// (oneios-tool corefp boot LOG) maps what remains.  Apple's libCoreFP.so (Apple Music for Android) is the
// staged audit artifact of that mapping; it contains no FairPlay key code (it imports only bionic libc:
// oneios-tool corefp deps) and cannot sit inside a kernel IOKit service either.
//
// Default off: oneios-fairplay=1 starts it (no booted A/B comparison exists yet; an S24 Ultra default is
// not flipped).  The opt-in kit is built by `oneios-tool kernel gen fairplay` (the archive of this folder,
// force-loaded like keystore) and staged by `oneios-tool image fairplay-patch` / build.sh --patch-fairplay;
// the boot-log evidence it produces is `oneios-fairplay: ...` lines and the per-selector accounting below.
#include <IOKit/IOLib.h>
#include <IOKit/IOService.h>
#include <IOKit/IOUserClient.h>
#include <libkern/c++/OSMetaClass.h>
#include <mach/kmod.h>
#include <pexpert/pexpert.h>
#include <string.h>

extern kmod_info_t g_kernel_kmod_info;
extern "C" void proc_selfname(char *buf, int size);
extern "C" void oneios_late_init_fairplay(void) __asm__("__GLOBAL__sub_I_OneiOSFairPlay.cpp");

namespace {
constexpr IOReturn kFairPlayUnsupported = (IOReturn)0xe00002c7;   // like the software keystore's unknown selectors
constexpr uint32_t kMaxSelector = 32;                             // above it: logged, without the per-process table
volatile uint32_t gSelectorCount[kMaxSelector];
volatile uint32_t gSelectorLogged[kMaxSelector];                  // 1 the first call was logged, 2 its first failure too
}

extern "C" {
// 1 classes registered, 2 service made, 3 started; 0x80 | n refused at step n; 0x40 switched off.
volatile uint32_t oneios_fairplay_stage;
volatile uint32_t oneios_fairplay_opens, oneios_fairplay_calls, oneios_fairplay_refused_opens;
void oneios_fairplay_start(void);
IOService *native_fairplay_allocate(void);
// OneiOSFairPlay.cpp's hooks (the classes' counterpart of NativeKeyStoreEvents.cpp's).
void native_fairplay_open_refused(void) { __atomic_add_fetch(&oneios_fairplay_refused_opens, 1, __ATOMIC_RELAXED); }
bool native_fairplay_state_enabled(void) { return true; }
void native_fairplay_open(void) { __atomic_add_fetch(&oneios_fairplay_opens, 1, __ATOMIC_RELAXED); }
}

// Each selector is logged the first time it is called and the first time it fails, with the calling process:
// the boot log then names what fairplayd asks of FairPlayIOKit that this service does not answer.
extern "C" void native_fairplay_call(uint32_t selector, int32_t result)
{
    __atomic_add_fetch(&oneios_fairplay_calls, 1, __ATOMIC_RELAXED);
    if (selector >= kMaxSelector) {
        IOLog("oneios-fairplay: selector %u: 0x%x\n", selector, (uint32_t)result);
        return;
    }
    __atomic_add_fetch(&gSelectorCount[selector], 1, __ATOMIC_RELAXED);
    const uint32_t level = result ? 2 : 1;
    const uint32_t before = __atomic_fetch_or(&gSelectorLogged[selector], level, __ATOMIC_RELAXED);
    if (before & level) return;
    char name[32] = "";
    proc_selfname(name, sizeof name);
    IOLog("oneios-fairplay: selector %u from %s: 0x%x%s\n", selector, name, (uint32_t)result,
          result == (int32_t)kFairPlayUnsupported ? " (not answered by this service)" : "");
}

class FairPlayIOKitUserClient final : public IOUserClient {
    OSDeclareDefaultStructors(FairPlayIOKitUserClient)
public:
    IOReturn clientClose() override { terminate(); return kIOReturnSuccess; }
    IOReturn externalMethod(uint32_t selector, IOExternalMethodArguments *args, IOExternalMethodDispatch *,
                            OSObject *, void *) override {
        IOReturn rc = kFairPlayUnsupported;
        if (!args) {
            rc = kIOReturnError;
        } else if (selector <= 5) {
            // The open/init handshake, by analogy with libaks's (a failure makes a client drop the connection
            // and reopen on every call): succeed with no outputs so the channel completes while the ABI is
            // still being mapped, and log — the staged boot's oneios-fairplay lines name the real selectors.
            args->scalarOutputCount = 0;
            rc = kIOReturnSuccess;
        }
        native_fairplay_call(selector, (int32_t)rc);
        return rc;
    }
};
OSDefineMetaClassAndStructors(FairPlayIOKitUserClient, IOUserClient)

class FairPlayIOKit final : public IOService {
    OSDeclareDefaultStructors(FairPlayIOKit)
    IOReturn open(task_t task, void *security, UInt32 type, OSDictionary *properties, IOUserClient **out) {
        if (out) *out = nullptr;
        if (!native_fairplay_state_enabled() || !out) {
            native_fairplay_open_refused();
            return kIOReturnNotReady;
        }
        FairPlayIOKitUserClient *client = new FairPlayIOKitUserClient;
        if (!client) return kIOReturnNoMemory;
        if (!client->initWithTask(task, security, type, properties) || !client->attach(this)) {
            client->release();
            return kIOReturnError;
        }
        if (!client->start(this)) {
            client->detach(this);
            client->release();
            return kIOReturnError;
        }
        native_fairplay_open();
        *out = client;
        return kIOReturnSuccess;
    }
public:
    bool start(IOService *provider) override {
        if (!IOService::start(provider)) return false;
        setName("FairPlayIOKit (software bridge)");
        if (!setProperty("CFBundleIdentifier", "com.apple.driver.FairPlayIOKit") ||
            !setProperty("OneiOSSoftwareFairPlay", true)) {
            IOService::stop(provider);
            return false;
        }
        registerService();
        return true;
    }
    IOReturn newUserClient(task_t t, void *s, UInt32 type, OSDictionary *p, IOUserClient **out) override {
        return open(t, s, type, p, out);
    }
    IOReturn newUserClient(task_t t, void *s, UInt32 type, IOUserClient **out) override {
        return open(t, s, type, nullptr, out);
    }
};
OSDefineMetaClassAndStructors(FairPlayIOKit, IOService)

extern "C" IOService *native_fairplay_allocate(void) { return new FairPlayIOKit; }

void oneios_fairplay_start(void)
{
    if (oneios_fairplay_stage) return;
    uint32_t enabled = 0;
    PE_parse_boot_argn("oneios-fairplay", &enabled, sizeof enabled);
    if (!enabled) {
        oneios_fairplay_stage = 0x40;
        IOLog("oneios-fairplay: off (oneios-fairplay=1 starts it; no booted A/B comparison yet)\n");
        return;
    }
    const OSSymbol *name = OSSymbol::withCString("FairPlayIOKit");
    const bool taken = name && OSMetaClass::getMetaClassWithName(name);
    OSSafeReleaseNULL(name);
    if (taken) {
        oneios_fairplay_stage = 0x81;
        IOLog("oneios-fairplay: a class FairPlayIOKit exists already (the real kext is in the collection): not started\n");
        return;
    }
    void *module = OSMetaClass::preModLoad(g_kernel_kmod_info.name);
    if (!module) {
        oneios_fairplay_stage = 0x81;
        return;
    }
    oneios_late_init_fairplay();
    if (OSMetaClass::postModLoad(module)) {
        oneios_fairplay_stage = 0x81;
        IOLog("oneios-fairplay: the classes did not register\n");
        return;
    }
    oneios_fairplay_stage = 1;
    IOService *resources = IOService::getResourceService();
    IOService *service = native_fairplay_allocate();
    if (!service || !resources || !service->init() || !service->attach(resources)) {
        OSSafeReleaseNULL(service);
        oneios_fairplay_stage = 0x83;
        IOLog("oneios-fairplay: the service could not be made or attached\n");
        return;
    }
    oneios_fairplay_stage = 2;                  // before start: the service is registered inside it and may be opened at once
    if (!service->start(resources)) {
        service->detach(resources);
        service->release();
        oneios_fairplay_stage = 0x84;
        IOLog("oneios-fairplay: the service did not start\n");
        return;
    }
    service->release();
    oneios_fairplay_stage = 3;
    IOLog("oneios-fairplay: FairPlayIOKit started in software: the service registers, IOServiceOpen succeeds, every "
          "IOConnectCallMethod selector is answered and logged (oneios-fairplay: selector N from NAME). The DRM key "
          "operations are not provided (no Apple device key/SE): the first staged boot's log maps what remains. "
          "Not a security boundary.\n");
}