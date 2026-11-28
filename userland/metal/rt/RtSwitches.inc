// OneiOS: the switches of the bridge on metal2vulkan-rt (userland/metal/rt, docs/switches.md), read once as the plug-in
// loads, before any device is made. Appended to the staged NativeAdrenoMetalPlugin.mm by userland/metal/build.sh `stage`
// with METAL_RUNTIME=rt only (the 624bab3 build has none of these).
//   boot-args-add=oneios-dont-care=1      Metal's DontCare stores as DONT_CARE (rt 0005 on, an A/B of the speed only: it
//                                         loses the draws before a split pass's split; the bridge reads
//                                         METAL2VULKAN_DONT_CARE_STORES=1). Without it they store, the default.
//   boot-args-add=oneios-queue-priority=0 no global queue priority (rt 0006 off; the plug-in's variable is
//                                         METAL2VULKAN_QUEUE_PRIORITY=default, which the bridge takes as none)
//   boot-args-add=oneios-sysmem=1         force Turnip system-memory rendering (TU_DEBUG=sysmem,nocb) as an A/B;
//                                         the default on 8-bit BGRA displays is TU_DEBUG=nocb (Turnip's autotuner
//                                         choosing GMEM or sysmem per pass with turnip-gmem-mutable-swap.patch,
//                                         avoiding sysmem's stale runs and garbled composited layers on Adreno 750;
//                                         sheng-tu-debug= still overrides).
#include <dlfcn.h>
#include <os/log.h>
#include <stdlib.h>
#include <string.h>
#include <sys/sysctl.h>

namespace oneios_rt {

// Whether the kernel's boot-args hold `word` as a whole word.
static bool bootWord(const char *args, const char *word) {
    const size_t length = strlen(word);
    for (const char *at = strstr(args, word); at; at = strstr(at + 1, word)) {
        const char end = at[length];
        if ((at == args || at[-1] == ' ') && (end == 0 || end == ' ')) return true;
    }
    return false;
}

// Disable QuartzCore's Apple-GPU lossy texture and CGImage compression paths across all iOS 27 builds:
// NativeAdrenoMetalPlugin.mm writes CADeviceIsVirtualized=0, which otherwise leaves CADeviceUseCompression enabled,
// causing QuartzCore to compress >=32x32 CGImages (app icons) and lossy textures with Apple GPU layouts that Turnip
// cannot decode. Looking up option numbers by name via CAGetDebugOptionEnvVariableName works across 24A446 and 24B156
// even if QuartzCore's init_debug already ran before this plug-in loaded.
static void disableAppleCompression() {
    setenv("CA_DISABLE_LOSSY_TEXTURES", "1", 0);
    setenv("CA_DISABLE_COMPRESSED_CG_IMAGES", "1", 0);
    auto nameFn = reinterpret_cast<const char *(*)(unsigned)>(dlsym(RTLD_DEFAULT, "CAGetDebugOptionEnvVariableName"));
    auto setOption = reinterpret_cast<void (*)(unsigned, bool)>(dlsym(RTLD_DEFAULT, "CASetDebugOption"));
    if (!nameFn || !setOption) return;
    unsigned found = 0;
    for (unsigned option = 0; option < 1024 && found < 2; ++option) {
        const char *text = nameFn(option);
        if (!text) continue;
        if (!strcmp(text, "CA_DISABLE_LOSSY_TEXTURES") || !strcmp(text, "CA_DISABLE_COMPRESSED_CG_IMAGES")) {
            setOption(option, true);
            ++found;
        }
    }
}

__attribute__((constructor)) static void rtSwitches() {
    disableAppleCompression();
    char args[1024] = {};
    size_t size = sizeof(args) - 1;
    const bool haveArgs = (sysctlbyname("kern.bootargs", args, &size, nullptr, 0) == 0);
    if (haveArgs && bootWord(args, "oneios-dont-care=1")) setenv("METAL2VULKAN_DONT_CARE_STORES", "1", 1);
    // The plug-in sets "high" later in the render server without overwriting: "default" set here first stays.
    if (haveArgs && bootWord(args, "oneios-queue-priority=0")) setenv("METAL2VULKAN_QUEUE_PRIORITY", "default", 1);
    // On 8-bit BGRA displays, default to TU_DEBUG=nocb (no concurrent binning; Turnip's autotuner selects GMEM or
    // sysmem per pass with turnip-gmem-mutable-swap.patch, matching NativeAdrenoMetalPlugin.mm). Forcing sysmem,nocb
    // left stale runs and garbled composited layers on Adreno 750 once several apps had run; keep oneios-sysmem=1 as
    // an A/B override. overwrite=0 so sheng-tu-debug= and /private/var/ngpu/tu_debug still win.
    if (!haveArgs || !strstr(args, "sheng-tu-debug=")) {
        const bool wantSysmem = haveArgs && bootWord(args, "oneios-sysmem=1");
        setenv("TU_DEBUG", wantSysmem ? "sysmem,nocb" : "nocb", 0);
    }
    // Bound backboardd's freed-BO cache (48 + 12 MiB instead of Turnip's 96 + 16 MiB default; clients already use
    // 16 + 8 MiB via NativeAdrenoMetalPlugin.mm) so host KGSL imported_mem (udmabuf) stays bounded during post-boot
    // bursts while keeping hot frame BOs cached. overwrite=0 so explicit overrides still win.
    if (getprogname() && !strcmp(getprogname(), "backboardd")) {
        setenv("TU_DARWIN_BO_CACHE_MB", "48", 0);
        setenv("TU_DARWIN_BO_CACHE_SMALL_MB", "12", 0);
    }
    const char *tu = getenv("TU_DEBUG");
    const char *dc = getenv("METAL2VULKAN_DONT_CARE_STORES");
    const char *qp = getenv("METAL2VULKAN_QUEUE_PRIORITY");
    os_log(OS_LOG_DEFAULT, "OneiOS rt switches: TU_DEBUG=%{public}s dont_care=%{public}s queue_priority=%{public}s bootargs=%d",
           tu ? tu : "(unset)", dc ? dc : "0", qp ? qp : "(default)", haveArgs ? 1 : 0);
}

}  // namespace oneios_rt
