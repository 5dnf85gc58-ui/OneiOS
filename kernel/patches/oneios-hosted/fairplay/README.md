# kernel/patches/oneios-hosted/fairplay: the FairPlayIOKit service in software

Owner: corefp-darwin (the App Store/FairPlay step of 2026-12-03; docs/userland.md "App Store and FairPlay").
With `0118-fairplayiokit.patch` and the archive of this folder (`oneios-tool kernel gen fairplay`,
`kernel/build-hosted.sh` adds it to the link like keystore).

**This is not a security boundary and it is not the real FairPlay.** The phone has no Secure Enclave and the
collection's `com.apple.driver.FairPlayIOKit` (the real kext, class `FairPlayIOKit`) is left out of `kernel.kc`
(`oneios-tool prelink roots`, `FORCE_OUT` in `tools/oneios-tool/crates/oneios-prelink/src/roots.rs`; it is
obfuscated — calls through computed tables). droidvm saw fairplayd's services hang `lockdownd` and the apps
behind it on the iPad when no service of this name answered (`docs/HANDOFF-2026-11-23.md` 184-186);
`docs/agents.md` 333 and `docs/userland.md` §4 record the same for this kernel.

## Why

fairplayd has run since 2026-11-23 ("App Store apps need it"; daemon policy group extra) but its IOKit channel
had nothing to connect to: `IOServiceGetMatchingService` for the FairPlay class found no service. This archive
stands the service back up so the channel **completes instead of hanging**:

- the IORegistry class **`FairPlayIOKit`** exists (and the `CFBundleIdentifier` property
  `com.apple.driver.FairPlayIOKit`, the matching keys a client may use);
- `IOServiceOpen` succeeds and every `IOConnectCallMethod` selector is **answered at once with a defined status
  and logged once per selector and process** (`oneios-fairplay: selector N from NAME: 0x...`), the same
  accounting the software AppleKeyStore gives libaks (`kernel/patches/oneios-hosted/keystore`), so the boot log
  names what fairplayd asks that this service does not answer;
- selectors 0-5 answer success with no outputs (the open/init handshake, by analogy with libaks's — a failure
  there makes a client drop the connection and reopen on every call); everything else answers
  `0xe00002c7` "not answered by this service" and is logged.

**What is not here, on purpose:** no FairPlay DRM/attestation crypto. The real operations need Apple's
per-device key material (a Secure Enclave / attestation this phone has no path to), so answering them would be
faking the acceptance. The mapped selector ABI of the first staged boots (`oneios-tool corefp boot LOG`) is
what decides what a later version answers. Apple's `libCoreFP.so` (Apple Music for Android) is the staged audit
artifact of that mapping: it is an ARM64 Android ELF importing only bionic libc (`oneios-tool corefp deps`) and
it contains no FairPlay key code, so it cannot and does not sit inside this kernel service.

## It is off by default

`oneios-fairplay=1` starts it (no booted A/B comparison exists yet; an S24 Ultra default is not flipped without
one, per the owner's rule). The archive is force-loaded like `keystore`; `oneios-fairplay=0` is never needed in
a boot that does not pass `=1`.

## Host checks

`kernel/tests/host.sh`: the archive is in `build-hosted.sh`'s entry list and the defconfig's force-load list;
the patch wires `oneios_fairplay_start` into `oneios_board_late_start`; the start gate is checked before the
service is allocated; the boot default is off. The archive itself compiles inside a kernel build
(`oneios-tool kernel gen fairplay`, from the compile records of the first pass): not run here, the phone is the
test. What a staged boot must show: `oneios-fairplay: FairPlayIOKit started in software: ...`, then
`oneios-fairplay: selector N from fairplayd: 0x...` lines (the selector map), and the `corefp boot LOG`
report stops showing fairplayd's one-shot `error = 3` and the lockdownd/accountsd hang behind it.