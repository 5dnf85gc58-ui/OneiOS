# kernel/patches/oneios-hosted/fairplay: the FairPlayIOKit service in software

Owner: corefp-darwin (the App Store/FairPlay step of 2026-12-03; docs/userland.md "App Store and FairPlay").
With `0118-fairplayiokit.patch` and the archive of this folder (`oneios-tool kernel gen fairplay`,
`kernel/build-hosted.sh` adds it to the link like keystore).

**This is not a security boundary and it is not the real FairPlay.** The phone has no Secure Enclave and the
collection's `com.apple.driver.FairPlayIOKit` (the real kext, class `FairPlayIOKit`) is left out of `kernel.kc`
(`oneios-tool prelink roots`, `FORCE_OUT` in `tools/oneios-tool/crates/oneios-prelink/src/roots.rs`; it is
obfuscated — calls through computed tables). droidvm saw fairplayd's services hang `lockdownd` and the apps
behind it on the iPad when no service of this name answered (`docs/HANDOFF-2026-11-23.md` 184-186);
`docs/agents.md` 333 and `docs/userland.md` §4 record the same for this kernel. This archive stands the
service back up in the exact shape of the software `AppleKeyStore` (`kernel/patches/oneios-hosted/keystore`,
0022) and answers the FairPlay **device-identity provisioning** surface a software identity provider can
answer.

**What it is for: a *working FairPlay channel* on this iOS boot, nothing more.** The goal is that
`fairplayd` and the daemons behind it find the FairPlayIOKit service, open it, and carry the software
device-identity surface (device identity, keyseed, verify, device type) — so the channel works instead of
hanging or restart-looping on a missing service. It is **explicitly not** about content: **no content
decryption of any kind, no playback-license emulation, no App Store purchase bypass.** Those operations stay
refused (`0xe00002c7`, logged) because they need **Apple's server-issued keys for a recognized device** — key
material this phone (no SEP) and this bridge do not have and do not fake.

## Why

fairplayd has run since 2026-11-23 ("App Store apps need it"; daemon policy group extra) but its IOKit channel
had nothing to connect to: `IOServiceGetMatchingService` for the FairPlay class found no service. This archive
stands the service back up so the channel **completes instead of hanging**, and answers the identity
provisioning a staged boot can be made to exercise with defined statuses and per-selector log accounting.

## What the boot logs already showed (before this bridge)

The session of 2026-11-23 18:24 (`out/session-logs/2026-11-23-mac-s1824/`, the Rust-runtime boot of that day,
**before any bridge existed**) shows fairplayd.H2 alive but not well — the evidence the bridge answers:

- Every fairplayd.H2 line in `xnuhost*.log` is the same one: `guest fairplayd.H2[PID] triggered unnest of range
  0x1e8a00000->0x1eaa00000 of DYLD shared region in VM map …`, and it names **22 distinct PIDs** (387, 400,
  410, 412, 448, 452, 459, 467, 479, 484, 493, 506, 511, 522, 526, 529, 534, 537, 559, 560, 567, 572) between
  guest seconds 83847 and 84281 (~7 minutes) [F]. A new PID every ~10-30 s, each re-unnesting the **same**
  range: fairplayd is being **restarted again and again**, and every start does the same DYLD work [F — the
  restart is the reading of the PIDs; the respawn reason, exit vs crash, is not in this host log [U]].
- `oneios-cpu: 10 s` puts `fairplayd.H2[387]` at **18 %** (and `oneios-cpu-sys` at 17 %) beside the busiest
  processes of the session (kernel_task 71 %, backboardd 26 %, osanalyticshelper 25 %) [F].
- The unnest is a **host-map artifact of the DYLD shared region**, not the FairPlay channel; the CPU is what a
  daemon that starts, finds no `FairPlayIOKit` service (the kext is FORCE_OUT), fails and is relaunched would
  spend — the same shape as droidvm's `lockdownd`/`accountsd` hang without the kext [U].
- **The bridge has never been on a phone:** there is no `oneios-fairplay:` line anywhere in `out/` (checked
  2026-12-03), so the real selector ABI fairplayd uses is still unmapped — see "The first staged boot".

## What it is

`kernel/patches/oneios-hosted/fairplay/OneiOSFairPlay.cpp` is an `IOService` of class **`FairPlayIOKit`** (with
the `CFBundleIdentifier` property `com.apple.driver.FairPlayIOKit` and `OneiOSSoftwareFairPlay`) and a
`FairPlayIOKitUserClient`, both subclassing the kernel's own classes (no binding to a collection class), with:

| Piece | What |
|---|---|
| The start | `oneios_fairplay_start` from `oneios_board_late_start` (0118): reads the `oneios-fairplay` boot arg, registers the two classes in a module load, makes and **self-tests** the device identity (stage 2; `0x82` if it fails), attaches the service and publishes the identity in the registry. |
| Selectors 0-5 | the open/init handshake (like libaks's): succeed with no outputs, so a client does not drop and reopen on every call while the ABI is unknown. |
| Selector 6 — **device identity** | the per-device identity blob: a self-signed, self-describing certificate ("OFP1", v1, device id, public half, HMAC-SHA-256 self-signature), the same on every boot. Returned as a 104-byte structure. |
| Selector 7 — **keyseed** | a 32-byte key derived from the device root for a caller-supplied label (a label is optional; the default is `keyseed`). `keyseed` handling: a stable per-device, per-label key a client can use as an opaque key. |
| Selector 8 — **verify identity** | check a presented blob's self-signature; a well-formed blob this service did not sign (or any wrong size) answers `0xe00002c7` "not answered by this service". Since selector 10, it also verifies an `OFS1` scoped-identity blob. |
| Selector 9 — **device type** | the OneiOS device-type answer (a 36-byte structure: a 4-byte OneiOS type code and the 32-byte device-model string the booter published), mirroring the FairPlay core provider's `getDeviceType` — OneiOS's own enum, never an Apple type code. Published in the registry as `OneiOSFairPlayDeviceType` (the code) and `OneiOSFairPlayDeviceTypeModel`. |
| Selector 10 — **scoped identity sign** | mirror the FairPlay device-identity provider's `sign(DataBufferView, IBag, BundleInfoWrapper, byte)`: input `[1 byte mode][1 byte scope length][scope (≤64)][request bytes (≤256)]`, mode `0` basic / `1` full (anything else refused); the output is a 140-byte `OFS1` blob — device id, scope hash, request hash, mode, HMAC self-signature — that selector 8 verifies. |
| Every other selector | `0xe00002c7` "not answered by this service", logged once per selector and process so the boot log names what fairplayd asks that this service does not answer. |

**The numbers are provisional.** The real kext is obfuscated, so the selector ABI fairplayd actually calls is
unknown until a staged boot logs it (`oneios-fairplay: selector N from NAME`). The bridge answers this surface
under OneiOS's own numbers 6-10 and logs every other selector — the first staged boot's log is therefore the
selector map; remapping to whatever a boot names is a trivial same-commit change of the kernel constants and
the mirrored tool table (`tools/oneios-tool/crates/oneios-corefp/src/selectors.rs`; `kernel/tests/host.sh`
checks the two agree).

## What Apple Music does on Android (the client-side map, 7.1.0-beta)

Where the 9 and 10 shapes come from: **Apple's own Android client produces its FairPlay device identity in
software, with no Secure Enclave and no platform keychain.** That is the factual finding of reading the
7.1.0-beta bundle (`/tmp/apkm7/so/lib/arm64-v8a/`; `oneios-tool` has no command for this — it was read with
`readelf`/`strings` on the host). It is not protocol bytes — the crypto in the FPDI library is internal — but
the interface names, JNI signatures, bag keys and callbacks below are real strings from the binaries. What a
**working FairPlay channel** needs from the identity provider is exactly this surface: a device type, a device
identity to present, and a way to sign channel data with it. The content side (the FPS content-key-context
check and the DRM license-challenge callback below) is where the channel would *decrypt*, and is the boundary
this bridge refuses.

- **The provider interfaces (`libAMSKit.so`, namespace `AMSCore`, JavaCPP bindings).** Two virtual interfaces
  and a dlopen provider:
  - `AMSCore::IFairPlayDeviceIdentityProvider` — the reachable pure virtual is `sign()` ("Cannot call pure
    virtual function AMSCore::IFairPlayDeviceIdentityProvider::sign()."); `makeDefault()` is a factory.
  - `AMSCore::IFairPlayCoreProvider` — the reachable pure virtual is `getDeviceType()`, returning an
    expected-integer ("...ExpectedInteger ... FairPlayCoreProviderImpl.getDeviceType()").
  - `AMSCore::FPDI::DlopenNativeFairPlayDeviceIdentityProvider` — the concrete provider,
    `makeDlopenNativeFairPlayDeviceIdentityProvider(Session, library-path)`: it **dlopens the FPDI library by
    name and `dlsym`s its obfuscated exports** (the random `d2234hmbdf@@VERS_..`-style symbols of
    `libFPDIFor3P.so` are all referenced from `libAMSKit.so`'s strings).
- **The exact JNI signatures** (the JavaCPP binding classes `FairPlayDeviceIdentityProviderImpl` /
  `FairPlayCoreProviderImpl`, package `com.apple.mediaservices.amskit.bindings`):
  - `public native DataBufferTask FairPlayDeviceIdentityProviderImpl.sign(DataBufferView, IBag, BundleInfoWrapper, byte)`
  - `public native ExpectedInteger FairPlayCoreProviderImpl.getDeviceType()`
  - (sibling: `MescalProviderImpl.sign(DataBufferView, IBag, BundleInfoWrapper)` — the classic mescal sign has
    **no** mode byte; the FPDI sign adds it.)
  - `DataBufferView` is a read-only byte view (`data()`/`size()`, built from a `DataBuffer` or a raw
    pointer+length): the request payload the sign covers. `IBag` is Apple's plist-like bag (typed getters:
    "Bag type is not a map/bool/string/double/int"). `BundleInfoWrapper` is the app bundle info (not taken by
    the kernel bridge: the guest's bundle identity is not known to it, so it is not pretended). The **byte** is
    the **FPDI mode selector** — "Handling FPDI basic sign request" / "Handling FPDI full sign request" /
    "invalid FPDI mode provided" — so `0` basic / `1` full, the shape selector 10 mirrors.
- **Wiring in the session** (`ams.fairplay` is the module/config namespace key beside `ams.accounts`,
  `ams.bag`, `ams.jni`, …): `Session.set/getInterface<ServiceProviderInterface, IFairPlayCoreProvider /
  IFairPlayDeviceIdentityProvider>`, `SessionBuilder.setFairPlayCoreProvider / setFairPlayDeviceIdentityProvider`,
  `IFairPlayDeviceIdentityProvider.makeDefault`.
- **The FPDI library `libFPDIFor3P.so` ("FairPlay Device Identity for 3P")** is self-contained: `NEEDED` only
  libc/libz/libm/libstdc++/liblog/libdl — **no AMSKit, no CoreFP, no OpenSSL**: its crypto is internal or
  statically linked, and its strings are stripped (no certs, no URLs — the two `android.googlesource.com`
  strings are clang build metadata). It exports only symbol-versioned obfuscated names.
- **`libstoreapi.so` is the concrete driver** (`NEEDED` libCoreFP/libCoreADI/libCoreLSKD/**libFPDIFor3P**), with
  a JavaCPP face under `com.apple.android.music.foothill.javanative`: `FPDIInterface$FPDIAttrRef` /
  `FPDIContextRef` / `FPDIFunctionPointers` and Companion functions `FPDIInit, FPDICreate, FPDISetup,
  FPDISign, FPDIAttrInit, FPDIAttrSetAttestationMode, FPDIAttrSetPrimeMode, FPDIAttrSetPrivacyLevel,
  FPDIAttrSetContextStashingPolicy, …` (matching AMSKit's `failedFPDI*` error names). The library asks the host
  for material through callbacks — `PlatformIDCallback.call(BytePointer out, IntPointer len)` (a platform ID)
  and `DRMLicenseChallengeCallback` — and holds `FairPlayHWInfo` (ID + length) and `FairPlayAndroidHWInfo` (an
  `AndroidHwID` with per-field enum/length/filled flags; `ro.arch` read via `__system_property_get`): the
  **device-local material** fed into the session. The bag config keys the client reads are
  `fpdi-config/order`, `fpdi-config/hash-algo`, `fpdi-config/session-duration`, `fpdi-config/signed-actions`
  — the signature's format order, hash algorithm, session lifetime and signed-actions scope. AMSKit states the
  client explicitly does **not** use the platform keychain: "Primary keychain usage is not supported".
- **Where the result goes:** the signed identity rides Apple-server requests as the **`X-Apple-FPDISignature`**
  HTTP header (`EncodeHTTPRequestTaskOptionsBuilder.withFairPlayProviderIdentity` /
  `getFairPlayDeviceIdentityInfo` — "returned none" when absent).
- **`libCoreFP.so`'s fairplay content is trust anchors, not identity material:** its 6 fairplay hits are the
  embedded Apple FairPlay CA roots in DER ("Apple FairPlay AAA Certification Authority", "Apple FairPlay
  Certification Authority", "Apple FairPlay Certificate Authority" and a `FairPlayCore.3333AF140930AF0003AF0000010`
  chain tag) — the CAs used to verify FairPlay content/DRM, not the device credential. `libandroidappmusic.so`
  carries the same certs plus the FairPlay Streaming path
  (`SVFootHillSessionCtrl::verifyFairPlayCanProcessCKC` — the content-key-context check), and **no** provider
  construction (it does not link `libAMSKit.so`).

**The point.** A self-asserted, software-scoped device identity — signed locally from device-local material,
bounded by a bag-configured session and carried as a request header — is exactly what Apple's Android client
does without a Secure Enclave. What it cannot do, for the same reason here: prove genuine Apple hardware or
sign with an Apple-issued key (Apple's services decide whether to accept the token). Unknowns [U]: the exact
bytes/crypto inside the obfuscated FPDI library, the numeric FPDI mode values and the numeric type codes —
none of which this bridge invents (see "The numbers are provisional").

### The per-device identity

- **Device root**: SHA-256 of a label and the Data store's own identity (its APFS volume UUID and seed hash,
  read from the `oneios,role = "data"` registry entry the booter provides). It is the same on every boot of
  that store and different on another phone with another store — a Data store is per phone, and resetting it
  changes the identity, like a real device restore. If the store's node is not in the registry at start
  (defensive), the root falls back to a constant in the file (stable, but the same on every phone) and the
  start line says which was used.

  In other words, the identity is not held across boots in a file it writes; it is **derived** from the
  per-phone Data store, so the same store re-flows the same identity, and a store cloned to another phone
  carries its identity with it (like a restore). The persisted per-device material is the store itself; the
  bridge also publishes the identity in the registry so userland can read it:
  `OneiOSFairPlayDeviceId` (64 hex of the device id), `OneiOSFairPlaySelfSigned` (true) and
  `OneiOSFairPlayRootStoreKeyed` (whether the root came from the store or the constant fallback).
- **Identity key**: AES-256-CBC of a label+slot under the root — exactly how keystore derives its class keys
  (`OneiOSKeyStore.cpp makeClassKeys`). Secret, kernel-resident; the blob returns only the public half and a
  self-signature, never the key.
- **The certificate is self-signed, not Apple-issued**: no Apple key and no Apple server put in a signature. The
  public half is a derived digest, **not an RSA modulus**: the kernel's `libkern/crypto/rsa.h` exposes only
  public-key construction and verification, no key generation, so a real RSA keypair is not available to an
  IOKit service (stated plainly, not hidden). The HMAC-SHA-256 self-signature is genuine HMAC (RFC 2104), so a
  blob verifies against this service and against nothing else.

### The start self-test

Like keystore's, it starts nothing if it fails. It pins **RFC 4231 test case 1** (HMAC-SHA-256 of `Hi There`
with a 20-byte `0x0b` key → `b0344c61…2cff7`), which fixes the HMAC and the SHA-256 it uses; it re-derives the
key for a fixed (slot, label) twice and demands equal bytes; it demands different bytes when the slot or the
label changes; it signs and verifies the identity blob and rejects a tampered byte and a blob signed with a
different key; and it signs and verifies the **scoped-identity blob** (selector 10) — rejecting a tampered
scope hash, an undefined mode, a wrong key, and demanding that different scope labels bind different scope
hashes, and that an empty scope and request still verify. The scoped blob's HMAC layout is the same genuine
RFC 2104 HMAC as the identity blob, over the same cross-checked SHA-256/HMAC primitives.

## Honest limits (keystore/README.md's list, mirrored)

- **It is a working channel, not content decryption.** The DRM key/attestation operations — content-key
  decryption, playback-license emulation, any App Store purchase bypass, the SEP/attestation — are **not
  answered**, for one reason: they need **Apple's server-issued keys for a recognized device**, per-device key
  material (sealed in a Secure Enclave on a real iPhone) this phone has no path to. Claiming them would be
  faking acceptance, so they come back `0xe00002c7` and are logged with the calling process.
- No RSA keypair (kernel `rsa.h` is pub-only), no Apple-signed certificate. A caller that demands an Apple
  certificate will not get one from this service, and the README says so.
- The **device-type answer (9) is OneiOS's own enum** — `1` = "OneiOS hosted software FairPlay device" plus the
  device-model string the booter published (fallback `oneios-xnuhost`); it does not invent an Apple type code,
  and neither it nor the model string asserts Apple hardware.
- The **scoped identity sign (10)** signs with this service's per-device key, never an Apple key; the scope is a
  caller-chosen label (a "bag label" in the README's sense), not Apple's bag. It is a self-asserted software
  scope, marked as such in this file and the log, so an Apple server that demands an Apple-issued device
  signature will still refuse — the same honest line Apple's own Android client has without a Secure Enclave.
- `keystore` answers keybag selectors and refuses nothing it can honestly compute; here the honest boundary is
  that a device identity (key + self-signed cert), keyseed keys, a device-type answer and a scoped identity
  sign are computable without Apple, and the DRM operations are not.

## It is off by default

`oneios-fairplay=1` starts it (no booted A/B comparison exists yet; an S24 Ultra default is not flipped without
one, per the owner's rule). The archive is force-loaded like `keystore`; `oneios-fairplay=0` is never needed in
a boot that does not pass `=1`.

## Host checks

`kernel/tests/host.sh` (the 0118 block): the archive is in `build-hosted.sh`'s entry list and the defconfig's
force-load list; the patch wires `oneios_fairplay_start` into `oneios_board_late_start`; the start gate is
checked before the service is allocated **and before the identity crypto runs**; the boot default is off; the
selectors 6-10 are defined (device identity, keyseed, verify identity, device type, scoped identity sign), the
self-test exists and pins the RFC 4231 vector, and the mirrored Rust table (`selectors.rs`) matches the
kernel's numbers and names. `cargo test` in the tool runs the selector-map and `corefp boot` selector-report
unit tests; `tools/oneios-tool/tests/corefp/run.sh` runs a synthetic boot with `oneios-fairplay: selector N …`
lines (6, 9, 10) through the report.

**Compile proof.** `oneios-tool kernel gen fairplay` compiles `OneiOSFairPlay.cpp` with the `iokit`
compile record's flags (arm64e, `-fapple-kext`, `-std=gnu++2b`) against the kernel headers — the same compile
and `require_definitions` the kernel build runs for this archive — and passed (this also fixed a latent typo in
that check's expected symbols: the Mach-O class-meta symbols carry an extra leading underscore, `__ZN13…` /
`__ZN23…`). The HMAC the certificate self-signature and self-test use was cross-checked on the host, once, with
the functions compiled **verbatim** against OpenSSL's `SHA256_*`: the RFC 4231 vector and a long-key, long-message
and empty-message input all equal OpenSSL's `HMAC(EVP_sha256(), …)`, and the **scoped-identity blob's** HMAC
(the fixed 108-byte prefix of an `OFS1` blob) matches OpenSSL's HMAC on the same prefix bytes (the keystore
precedent kept its OpenSSL cross-check uncommitted too). The kernel's AES `deriveKey` uses the same
`libkern/crypto/aes.h` functions keystore's wrap already cross-checked. **Not booted here** (the Mac drives the
phone); what a staged boot must show: the start line, the `oneios-fairplay: selector N from fairplayd: 0x…`
lines (the selector map, and which of 6-10 fairplayd actually reaches), `OneiOSFairPlayDeviceId` and
`OneiOSFairPlayDeviceType(Model)` in the registry, and `corefp boot LOG` free of fairplayd's `error = 3` and
the lockdownd/accountsd hang.

## What fairplayd fronts on this boot (the channel) — and how the boot proves it works

**The channel.** On this boot the FairPlay *channel* is: `fairplayd.H2` (launchd label
`com.apple.fairplayd.H2`; daemon policy group extra — enabled since 2026-11-23, "App Store apps need it"; the
kernel's `oneios-jobs:` enable-list keeps it on for a Data store from an older seed, and
`oneios-disable-jobs=` with 0053's three labels + `com.apple.fairplayd.H2` is the off-switch) looks up the
`FairPlayIOKit` class through IOKit, `IOServiceOpen`s it and drives the user client with
`IOConnectCallMethod` selectors. In a boot *without* this bridge that lookup finds nothing and fairplayd
restart-loops (the 22-PID evidence above); in a boot *with* it the service is present, the open/init handshake
(selectors 0-5) succeeds, and the software device-identity surface (device identity, keyseed, verify, device
type) answers with real data — the identity fairplayd and the Store-chain daemons behind it (itunesstored,
appstored, itunescloudd, amsaccountsd, …) would carry into their request signing. **`sapd` (docs/sapd.md,
opt-in `--patch-sapd`) runs beside this bridge on the same boot**: it is a *different layer* — the
storefront-signing service that makes the `X-Apple-ActionSignature` the App Store / Weather chain's requests
need (fairplayd's IOKit channel stays as-is; sapd signs via Apple's CoreFP under Unicorn, not via the kernel
bridge). Both run; neither is the other.

Starting with this commit, **both fairplayd's bridge and sapd are the "do they run together on the boot"**
question the owner asked: the fairplay stage (0118) + `--patch-fairplay` and the sapd stage (docs/sapd.md) +
`--patch-sapd` are two opt-in stages of the same make-image run. — the identity fairplayd and the Store-chain daemons behind it (itunesstored,
appstored, itunescloudd, amsaccountsd, …) would carry into their request signing. That is the whole surface
this archive promises: the channel carries the identity, and the DRM-seeded operations (content keys, playback
licenses, SE attestation) are refused with `0xe00002c7` because they need Apple's server-issued keys for a
recognized device.

**The staged-boot evidence lines that the channel works** (in order, all in `phone log --save FILE` or a
pulled `ioslog.txt`, read with `oneios-tool corefp boot`):

1. `oneios-fairplay: FairPlayIOKit started in software (device root …) …` — the service is up and self-tested.
2. `oneios-fairplay: selector N (name) from fairplayd: 0x0` — fairplayd opens the class and drives the
   handshake + the identity surface: this is the **selector map** (which of 6-10 fairplayd reaches; provisional
   until here).
3. `OneiOSFairPlayDeviceId` / `OneiOSFairPlayDeviceType(Model)` in `ioreg -c FairPlayIOKit` (or the phone
   tooling) — the identity is published for the channel's clients.
4. The fairplayd restart loop is gone: no fresh fairplayd.PID every ~10-30 s (the 2026-11-23 shape), no
   `fairplayd: error = 3` after the first, no `Hang detected: lockdownd/accountsd` in `corefp boot LOG` — the
   daemon stays alive on the channel.
5. `oneios-jobs:` keeps `com.apple.fairplayd.H2` enabled — the policy still wants it, and now it has its
   service.
Any selector the real fairplayd uses that is not 0-10 appears as `selector N (unimplemented) from fairplayd:
0xe00002c7 (not answered by this service)`; a DRM-seeded op appears the same way *by design* (no decryption,
no playback licenses, no purchase bypass — the one-line reason is above and in "Honest limits").

## What fairplayd.H2's own binary told us (2026-12-03, static)

Before any boot, the shipped `fairplayd.H2` arm64e binary was read statically
(`kernel/patches/oneios-hosted/fairplay/ABI-fairplayd.md` has the full evidence
table and how it was verified):

- It opens the user client through **`IOConnectCallStructMethod` only** (no
  scalar/async variants) at **209 call sites**, and `IOServiceOpen`s **five**
  times with **type 0** where the argument is a spilled immediate (two of five).
- The entitlements grant exactly two user-client classes —
  `com.apple.driver.FairPlayIOKitUserClient` (as
  `com_apple_driver_FairPlayIOKitUserClient`) and `AvpFairPlayUserClient` —
  and `IOServiceMatching` is called 12 times with runtime-decrypted class
  strings (stack-resident), so at least these two must be matchable/openable.
- Four wire selectors are spilled as immediates and verified at their sites:
  **21** (552-byte in-place payload, 6 sites — the workhorse), **22/23**
  (NULL-input status queries, small outputs), **26** (16-byte control op, 2
  sites). The other ~199 selectors are computed at runtime by the obfuscator
  (init-seed → `mul 0x5af17641` → table lookups) and are **not** statically
  readable; none of the observable numbers overlaps the provisional 0–10.
- Besides IOKit it fronts a MIG Mach-RPC subsystem (mach_msg, 0x460-byte
  receives, `NDR_record`), XPC services, bootstrap check-in/lookup, the
  `com.apple.fairplayd.resync-fpkeybag` distributed notification, a CFMachPort
  receiver, MobileGestalt, and per-caller entitlement checks via
  `SecTask*WithAuditToken`.

The provisional numbers 6–10 stand until the first staged boot logs the real
map (`oneios-fairplay: selector N from …`); the new facts constrain the remap
(reusable in/out buffers, out-length-by-reference, open type 0, the two UC
names) but do not rename any selector on their own.

## The first staged boot finalizes the selector map

Until a boot logs an `oneios-fairplay: selector N from …` line, the numbers 6-10 (and the whole ABI) are
OneiOS's own — that is the whole point of the per-selector logging. **The Mac stages and boots it:**

1. Build the kernel with series 0118 and the fairplay archive (`kernel/build-hosted.sh` with your
   `HOSTED_OUT=<name>`; `kernel gen fairplay` runs between the passes, force-loaded like keystore) and prelink
   it — this laptop's part. The archive's compile is proven here (`kernel gen fairplay`, the `iokit` record's
   flags); the kernel build and the boot are the Mac's.
2. Stage the kernel beside the set: `oneios-tool image fairplay-patch SET --kernel /path/kernel.kc` prints the
   phone swap commands (the old kernel's sha256 stays in `phone sums`), or `phone manifest DIR --stage` for the
   kernel's files. Keep the old kernel.kc so it can be staged back.
3. Turn the bridge on for that boot only: `oneios-tool phone conf set oneios-fairplay 1` (and unset it after —
   it is a lasting debug switch, not a default; an S24 Ultra default is not flipped without an A/B comparison).
4. `phone switch`, then pull the evidence: `phone log --save FILE` (or `phone pull-log DIR` for iOS's own log)
   and `oneios-tool corefp boot FILE`.

What the boot must show, in order: `oneios-fairplay: FairPlayIOKit started in software (device root …)`, the
`oneios-fairplay: selector N (name) from fairplayd: 0x…` lines (which of 6-10 fairplayd reaches and what else
it asks — **this is the selector map, and it is provisional until here**), `OneiOSFairPlayDeviceId` and
`OneiOSFairPlayDeviceType(Model)` in the registry (`ioreg -c FairPlayIOKit` or the phone tooling), and the
`corefp boot` report's fairplayd rows:
the one-shot `error = 3` gone, no `Hang detected` on lockdownd/accountsd, and the fairplayd restart loop
(no fresh fairplayd PIDs every ~10-30 s). A selector the real fairplayd uses that is not 0-10 shows up in
that log as `selector N (unimplemented)`, and the remap is a same-commit change of the kernel constants plus
the mirrored `selectors.rs` table.