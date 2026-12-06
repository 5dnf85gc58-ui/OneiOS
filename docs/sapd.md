# sapd: the App Store's action signature, made on the phone (Rust)

`tools/sapd` is a small storefront-signing service, written in Rust by OneiOS as a clean port of
[ipatool](https://github.com/majd/ipatool) v2.7.0's SAP (Mescal) engine. On the iOS boot it listens on
`127.0.0.1:8099` and answers `POST /sign` from the App Store / Weather chain, producing the
`X-Apple-ActionSignature` that Apple's storefront-token, catalog and Today/Weather requests must carry.
The App Store / Weather catalog can then be browsed — **without an Apple ID and without signing in**.

It runs **beside** the FairPlayIOKit kernel bridge of PR #110
(`kernel/patches/oneios-hosted/fairplay`, series 0118, `oneios-fairplay=1`): the kernel bridge keeps
fairplayd's IOKit channel complete (a working FairPlay channel — device identity, keyseed, verify, device
type), and sapd makes the *signature* the storefront chain needs. The two are different layers of the same
chain and both run.

## The honest boundary

**sapd signs; it does not decrypt or bypass.** The signature comes from Apple's own software — the macOS
CoreFP binary, run under the Unicorn emulator — so it has no Secure Enclave and no Apple-issued per-device
key. Apple's servers still decide what a given signature may buy. Specifically:

- **Works**: storefront / catalog / Today / Weather browse as content (the reference manifest is hakios's
  "App Store catalog", checked on Darwin 27). The `X-Apple-ActionSignature` header is present and
  authorised.
- **Not attempted**: app download/install, Apple Music content streaming, playback licenses, any purchase
  bypass. Those stay **gated by Apple's server-side device recognition** — the same honest line:
  Apple's servers accept or refuse the signature. This is the design, not a secret.

Signing happens on the phone's own Wi-Fi (sapd does the small SAP setup handshake with Apple once, then
signs from then on). Nothing runs on a host computer.

## What it is

The reference engine (`ipatool/internal/sap`, MIT) runs Apple's **x86-64 CoreFP** from a macOS 10.9
update in the **Unicorn emulator** (which translates x86-64 to arm64 while it runs), and does SAP's setup
handshake with Apple once, then signs whatever it is given. This is the `tools/sapd` Rust crate — a
byte-compatible port of that state machine: the same phases (assets → machine open → initialize →
certificate → exchange → sign), the same numbers, the same boundary. The port is a from-scratch Rust
implementation of the protocol (not a copy of the Go code), verified against the reference's own image
data on this host.

The crate is one source tree that builds for two targets (`oneios-tool build guest sapd`):

| Target | Use |
|---|---|
| Host (linux/macOS) | the build-time asset fetch and the host tests (`scripts/sapd/host-test.sh`) |
| `aarch64-apple-ios` | the phone binary `sapd-ios`, ldid-signed with `tools/sapd/sapd-ent.plist` |

Modules (`tools/sapd/src`): `assets` (the four pinned Apple files, fetched by byte range from Apple's
update package and verified by size + SHA-256), `xar` + `cpio` (the container readers), `machimage`
(Apple's x86-64 Mach-O: fat slice, segments, symbol table, export trie, dyld rebase/bind opcodes —
verified to match go-macho's lists exactly for CoreFP/CommerceKit/CommerceCore), `unicorn` (the Unicorn C
API FFI), `machine` + `shims` (the SAP guest: memory regions, scratch, SysV calls, the entry points, and
the shim services the Apple binaries import), `protocol` (the SAP setup certificate GET + exchange POST),
`signer`, `service` (the HTTP `/sign` + `/healthz` surface on the loopback).

## The build

The Rust guest builder owns the orchestration (no Python, no Go module in the tree, no Apple file in the
repo — everything it downloads or builds lands in git-ignored `out/`):

```sh
oneios-tool build guest sapd                                  # host + verified assets
oneios-tool build guest sapd --component host,ios,assets,inject  # the complete phone kit
oneios-tool build guest sapd --component inject               # injection alone
oneios-tool --jobs 8 build guest sapd --ios --inject          # host/assets + iOS + injection
```

`--out DIR` selects the kit directory (default `out/sapd`), and `JOBS=N` or the top-level `--jobs N`
bounds compile lanes. Independent host, iOS and injection lanes split that budget; the standalone default
is `host,assets`. `build guest all` requires the **complete** kit (`host,ios,assets,inject`) unless
`--no-sapd` is explicit. Normal builds do not run test suites.

1. **Unicorn 2.1.4** — the pinned, SHA-256-verified host wheel; for iOS, the pinned tarball with
   ipatool's iOS patch (`tools/sapd/patches/unicorn-ios.patch`, MIT), built by cmake into `libunicorn.a`.
2. **The Rust crate** — `cargo build` for the host and/or `--target aarch64-apple-ios` for the phone; the
   iOS binary is signed with ldid + `tools/sapd/sapd-ent.plist` when ldid is available. The complete
   default kit also requires ldid for its injection libraries and fails clearly when it is absent.
3. **The Apple assets** — `sapd assets fetch` verifies the four pinned files under
   `out/sapd/sapd-home/.../apple-assets-v2` and reuses a complete, SHA-256-verified cache. It pulls byte ranges
   from Apple's OS X 10.9 update package only when that cache is absent or invalid, then verifies and installs it.
4. **The inject dylibs** (`--component inject`, needs the iOS SDK + ldid) — hakios's `inject_mescal.m` +
   `inject_store.c`, fetched from a pinned hakios commit and compiled with the repo's `scripts/ios`
   toolchain into `out/sapd/lib/libhakios-mescal.dylib` / `libhakios-store.dylib`.

Result (`out/sapd`, the reference's `SAPD_DIR`): `sapd-ios`, `sapd-host`, the four Apple files under
`sapd-home/`, and the inject dylibs under `lib/`. `build guest all` also validates the local FairPlay
CoreFP kit and writes `fairplay-kit.json` beside the guest addon unless `--no-fairplay` is explicit.

**Build-host requirements:** cargo/rustc, clang + llvm tools, cmake, ninja, curl and network to Apple for
host/assets. The iOS component additionally needs the repo's ld64 SDK toolchain and Rust target; injection
needs ldid (found in `PATH` or the iOS cctools directory). Missing tools for an explicitly selected
component are errors. A phone boot remains a separate Mac-driven test.

## Staging into the image (opt-in)

`sapd` is too big for the RAM disk, so it goes in the flash image like the reference. On OneiOS the
mapping is:

- **the seed tree** (`/private/var/oneios` on the guest): `oneios/sapd/sapd-ios`, the four Apple files
  under `oneios/sapd/sapd-home/.../apple-assets-v2`, `oneios/sapd/lib/*.dylib`, and a **oneios-init
  service** (`oneios/services.d/sapd.conf` + `oneios/enabled/sapd`) that starts sapd at boot — the repo's
  own service manager (docs/userland.md), the equivalent of hakios's `rc.jobs` line. sapd reads its
  asset cache read-only from flash and sets its own `HOME` to `sapd-home`.
- **the overlay** (`overlay/userland/sapd`) — the same files for the runtime to hand the guest.
- **the launchd compiled cache** (optional, `--os-root`): adds
  `EnvironmentVariables: DYLD_INSERT_LIBRARIES=/private/var/oneios/sapd/lib/libhakios-mescal.dylib` to
  the store/AMS daemons (`--procs`, default `appstored amsaccountsd accountsd itunesstored itunescloudd
  jetpackassetd weatherd weatherservicesd`). The inject library only hooks processes that carry the AMS
  Mescal classes and does nothing in the others; when sapd does not answer each hook falls back to the
  phone's own (broken) path, so the default-off build is safe.

Use `oneios-tool build image ... --patch-sapd out/sapd` (also `oneios-tool image build`) to install the
service in a new seed; it is on by default in this branch, with `--no-sapd` as the opt-out. This leaves the
stock OS launchd cache intact. `oneios-tool image sapd-patch --os-root DIR` is a separate operation for a
writable OS tree.

For an **existing Data store**, build a service addon instead of replacing `data.seed`:

```sh
oneios-tool build helpers core                 # oneios-init for a store that has no service manager
oneios-tool image sapd-patch --sapd-dir out/sapd --no-launchd --addon out/sapd-service.gpuaddon
oneios-tool phone addon out/sapd-service.gpuaddon
```

Use `--merge EXISTING.gpuaddon` to preserve Metal, camera, and unrelated services in one sidecar. Hosted patch
0121 mounts only OneiOS's `services.d`, `enabled`, and `sapd` directories, read-only, over the existing store;
other seed services remain visible and Apple's launchd cache is untouched. Service mounts are on by default
(`oneios-service-addon=0` disables them), and `--disable-sapd` stages sapd without its enabled marker. The phone
boot must prove the mounts, signatures, and listener; this migration was host-tested only.

**Loading the Mescal hook and FairPlay fast-fail stub on the addon path (hosted patch 0124).** The addon path
never edits Apple's launchd cache, so hosted patch **0124** adds `DYLD_INSERT_LIBRARIES` at exec time in the
kernel instead and marks the gated image `CS_GET_TASK_ALLOW` (clearing `CS_RESTRICT`) so dyld honours the
insert for Apple's platform binaries. Both dylibs are staged in the addon's `addons/` directory so hosted 0031
union-mounts them at `/System/Library/Extensions/` (where Apple's Sandbox and System Policy permit
`file-read-*` and `file-map-executable`, and `owner-trust.json` supplies their CDHashes):

- `/System/Library/Extensions/libhakios-mescal.dylib` -> the store/AMS/Weather/media daemons and apps
  (`appstored`, `amsaccountsd`, `accountsd`, `itunesstored`, `itunescloudd`, `jetpackassetd`, `weatherd`,
  `weatherservicesd`, `com.apple.weatherkit.authservice`, `storekitd`, `storekitagent`, `gamed`, `musicd`,
  `videosubscriptionsd`, `bookassetd`, `bookdatastored`, `promotedcontentd`, `sportsd`, `watchlistd`,
  `newsd`, `networkserviceproxy`, `AppStore`, `MobileStore`, `Music`, `Books`, `News`, `Podcasts`, `Weather`,
  `WeatherWidget` — `locationd` is excluded because the constructor deadlocks it).
- `/System/Library/Extensions/liboneios-fairplay.dylib` (`tools/sapd/fairplay_serve.c`, patterned after
  hakios's `inject_fairplay.c` serve mode) -> `fairplayd.H2`: checks in to `com.apple.fairplayd` and
  `com.apple.fairplayd.versioned` (direct per-port `mach_msg` worker threads, avoiding Protobox's Mach trap 20
  denial) and answers every MIG routine with `KERN_FAILURE`, plus rejects peers on `com.apple.fairplayd.xpc`
  via `dlsym`-resolved XPC APIs, so `fairplayd.H2` stays resident (stopping its 10 s exit(0) loop) and AMS
  FairPlay calls fail fast instead of hanging forever in `AMSURLRequestEncoder`.

The gate is `oneios-sapd-inject` (default on; `oneios-sapd-inject=0` is the opt-out) plus 0121's
`/private/var/oneios/enabled/sapd` marker. On a store without sapd the marker is absent and the patch is
inert — no S24 Ultra default changes for a non-sapd boot. Each gated exec logs
`OneiOS sapd-inject: <leaf> gets DYLD_INSERT_LIBRARIES=/System/Library/Extensions/...` to `xnuhost.log`.

### Reading sapd's output

sapd's lines go through one `log()` sink (`tools/sapd/src/service.rs`). `oneios-init` sends a service's
stdout/stderr to a per-service file (`/private/var/oneios/log/sapd.log`), which no `oneios-tool phone`
command reads — which is why the 2026-12-05 boot showed sapd only as a CPU line and never its own log. On the
phone sapd now **also mirrors each line to the kernel console** (`/dev/console`), so it surfaces in
`oneios-tool phone log` / `xnuhost.log` as a `guest …` line (the same serial path the guest's own kernel
output takes). It is best-effort — a missing or unwritable console never blocks a sign — and the host build
logs to stderr alone. So `sapd: listening on 127.0.0.1:8099`, `sapd: signer ready` and `sign(N bytes) -> …`
are all readable with `oneios-tool phone log --save FILE` without pulling the Data store. The hook's own
`hakios: mescal: … -> sapd` lines come from inside the Apple daemons and reach iOS's os_log, so they show in
`oneios-tool phone pull-log` (ioslog.txt).

The inject library is **hakios's own code** (`components/apple-id/src/inject_mescal.m`,
`inject_store.c`; MIT for hakios's own work — docs/references.md), fetched from a pinned hakios commit and
built here; it does not embed Apple code (it hooks Apple's ObjC classes at runtime) so it is not
committed — it is built from hakios's pinned sources, credited in docs/references.md, and the exact
pinned commit is the guest builder's `HAKIOS_INJECT_COMMIT` / `--hakios-inject-commit` setting.

## Host tests

`scripts/sapd/host-test.sh` runs on the build host:
1. `cargo test` in `tools/sapd` — config/protocol validation, the cpio + XAR readers, the Mach-O loader
   and its dyld rebase/bind decode (the host test cross-checks the decoded lists against the pinned
   Apple files; the port's lists matched go-macho's exactly), and the HTTP surface.
2. the four pinned Apple files fetched and SHA-256 verified (network, cached).
3. the **full engine against Apple's real servers**: signer build (cert from `s.mzstatic.com`, setup
   exchange to `fpinit.itunes.apple.com`) and a real `/sign` — a 501-byte `X-Apple-ActionSignature`.
4. the HTTP surface over the loopback (`POST /sign` 200, `GET /healthz` ok).

The migrated Rust guest build was also host-verified on 2026-12-04: the complete three-lane kit produced a
signed Mach-O arm64 `sapd-ios` with the expected three entitlements and both signed arm64e injection dylibs.
The direct Cargo fallback (no `SAPD_UNICORN_LIB`) passed the same 20 unit tests. **Not covered here:** a phone
boot (the Mac drives the phone).

### What a staged boot on the phone must show

From `phone log --save FILE` (xnuhost.log; the `guest …` lines) and `phone pull-log` (iOS os_log) once the
kit is staged — on the addon path via the `--addon` step, or in a seed via `--patch-sapd`:

```
OneiOS sapd-inject: appstored gets the Mescal hook via DYLD_INSERT_LIBRARIES   xnuhost.log, patch 0124, per gated daemon exec
guest … sapd: listening on 127.0.0.1:8099   xnuhost.log, right after boot (the /dev/console mirror)
guest … sapd: signer ready                   once Wi-Fi is up and the SAP setup handshake has finished
guest … sign(N bytes) -> signature N bytes   one line per signature asked for
hakios: mescal: … -> sapd …                  ioslog.txt (pull-log): the inject hook delegating a sign to sapd
```

The `OneiOS sapd-inject:` lines prove the kernel added the insert; the `hakios:` lines prove dyld actually
loaded the hook into the daemon. If the inject lines appear for the daemons but no `hakios:` line follows,
dyld pruned `DYLD_INSERT_LIBRARIES` for the platform binary despite `get-task-allow` — the next step is a
wider AMFI dyld-policy relaxation for the gated set (see `kernel/patches/oneios-hosted/README.md`, 0124).

**Phone boots 2026-12-06 (S24 Ultra, iOS 27.2.1 `24B156`, kernel with 0121 + 0124 + `OB_CH_OSLOG`, merged
addon).** Verified live on the phone:
- `oneios-service-addon` mounted `services.d`, `enabled`, `bin`, and `sapd` (`stage 5, status 0`), `sapd.conf`
  runs with `bootstrap=1` (so `sapd-ios` inherits `TASK_BOOTSTRAP_PORT` for DNS), and `Signer::new()` fetches
  Apple's setup certificate before initializing Unicorn (so offline retries cost < 1 ms / 0% CPU).
- `liboneios-fairplay.dylib` stayed resident in `fairplayd.H2`, serving `com.apple.fairplayd`,
  `com.apple.fairplayd.versioned`, and fast-failing `com.apple.fairplayd.xpc`.
- `build_sapd.rs` patches hakios's `inject_mescal.m` to replace `dispatch_semaphore_wait` (Mach trap 38, denied
  by `Autobox`) with `pthread_mutex_t` + `pthread_cond_timedwait` (60 s timeout), hook lazy-loaded
  `AppleMediaServices`, and fix ARC ownership/parameter typing on `-[AMSMescalFairPlay initWithMescalType:logKey:error:]`
  (`NSInteger` + `ns_consumed` / `ns_returns_retained`, eliminating the AppStore/`promotedcontentd` SIGSEGV).
- **Live results:** `sapd: listening on 127.0.0.1:8099`, `sapd: signer ready`, consecutive
  `sign(N bytes) -> signature 501 bytes` responses, and `hakios: mescal: ... -> sapd 501 bytes, finished promise`
  all confirmed live. **Weather** loaded live forecasts, **App Store** loaded Today and catalog with zero
  crashes, and **Music** loaded catalog/browsing via `sapd` (while signed-out subscription/FairPlay Streaming
  playback stays restricted by Apple's servers and `fairplayd` fast-fail, per "The honest boundary" above).

Before Wi-Fi connects sapd retries warm-up up to 90 times (3 s interval) without spinning up Unicorn until the
certificate fetch succeeds. After a successful warm-up, requests reuse the same signer held by the listener,
handling concurrent client connections on per-connection worker threads. The listener binds before starting the
warm-up so a failed bind does not start a setup exchange. The App Store open on Today with its stories and
Weather showing a forecast are the acceptance proxies.

## References

- `ipatool` v2.7.0 `internal/sap` (MIT) — the protocol state machine this crate ports; `tools/sapd` is a
  clean Rust re-implementation, not a copy.
- `oosexgang/hakios-xnu-kernel` (MIT for its own work) tools/sapd + components/apple-id inject — the
  reference integration (the STOREFRONT wiring) this OneiOS feature is mapped from; `inject_mescal.m` /
  `inject_store.c` are fetched and built from it. docs/references.md.
- `unicorn-engine` 2.1.4 (GPL-2.0 for its own code) — the emulator; built as a static lib, never
  redistributed here (out/ is git-ignored).
- Apple's OS X 10.9 update package — the source of the four pinned files (Apple's code; fetched, never
  committed).

## Not one-boot probe

This is a real service (a signer + a boot job + an opt-in image stage), not a probe. The only "probe"
surface is a cheap lasting `sign(N bytes) -> …` log line that a staged boot needs to prove the chain.
