# Opt-in Gunyah / `crosvm` VM Acceleration

> **Status: Host-tested only — not yet booted on a phone.**
> **Galaxy S24 Ultra default is unchanged:** `vm-backend=xnuhost` remains the default. No S24 Ultra hardware default is
> flipped, and `xnuhost`'s `switches:` log line is byte-for-byte unchanged (`line: false` on all five Gunyah switches).

This document describes the opt-in Qualcomm Gunyah + `crosvm` VM backend (`oneios-gunyah`), why `xnuhost` remains the
required default on locked-bootloader Galaxy S24 Ultra devices, what unlocked/permissive Snapdragon devices need to run
it, and how to build, package, probe, and configure it.

---

## 1. Why Gunyah / `crosvm` exists alongside `xnuhost`

In OneiOS's standard hosted mode (`vm-backend=xnuhost`, see [architecture.md](architecture.md) and [booter.md](booter.md)),
XNU runs as an ordinary Linux process on One UI's kernel:

- Every iOS system call and Mach trap is intercepted via seccomp in a task process and handed to a vCPU thread (~**70 µs**
  per syscall round trip).
- Every hosted page fault / pmap update crosses the `task_map` / userfaultfd boundary (~**30 µs** per page fault).
- That is roughly **20–30× slower** than hardware EL1 execution on an iPhone for trap-heavy and fault-heavy workloads
  (app launch, `dyld`, `SpringBoard` transitions, CoreAnimation IPC).

Under Qualcomm's **Gunyah** hypervisor driven by **`crosvm`**, XNU runs natively in EL1 with hardware Stage-1 and Stage-2
MMU translation:

- iOS syscalls, Mach traps, and page faults stay entirely inside guest EL1/EL0 hardware exception paths — no seccomp
  trap relay, no per-iOS-task Linux process, and no hosted `XNU_HOSTED` pmap/userfaultfd layer.
- Guest devices reuse the same Droid-VM virtio-mmio stack (`virtio-gpu` + `drm2kgsl`, `virtio-blk`, `virtio-input`,
  `virtio-snd`, `virtio-net`, `virtio-media`) and the standard VM kernel (`kernel/build-linux.sh`), rather than the
  `XNU_HOSTED` kernel (`kernel/build-hosted.sh`).

---

## 2. Galaxy S24 Ultra (`SM8650`) locked-bootloader reality

Although stock Galaxy S24 Ultra (`SM-S928B`, SM8650, GKI 6.1) exposes `/dev/gunyah` (`gunyah_loader`, `gh_rm_drv`), a
real probe recorded in [agents.md](agents.md) (2026-11-10, `tools/gunyah/README.md` survey) proved that unsigned guest
VMs cannot start on locked S24 Ultra firmware:

- **QTVM image authentication refusal:** attempting to launch in the OEM QTVM slot (`vmid 49`, `pas-id 34`) fails in
  Qualcomm's Resource Manager with **`VM_AUTH_IMAGE` (`0x5600000a`), error 6** — unsigned guest images are rejected by
  firmware policy.
- **Non-QTVM `VM_START` and LEND refusals:** non-QTVM `VM_START` calls are refused, and a memory-LEND launch path
  panicked and reset the device.
- **SM8650 GKI 6.1 kernel bugs:** stock SM8650 6.1 kernels also hit `gunyah_kvcalloc` and SCM VMID allocation bugs that
  require out-of-tree kernel fixes on unlocked kernels.

Because OneiOS's home target is a locked-bootloader Galaxy S24 Ultra running One UI beside iOS, **`xnuhost` remains the
unconditional default (`vm-backend=xnuhost`)**. Gunyah is strictly opt-in for unlocked or permissive Snapdragon hosts.

---

## 3. Prerequisites and tradeoffs (unlocked / permissive Snapdragon devices)

On an unlocked or permissive Snapdragon device (for example, an SM8750 device or a custom-kernel SM8650 build where
unsigned Gunyah guests are permitted), running `vm-backend=gunyah` requires:

1. **Hypervisor device:** `/dev/gunyah` present and accessible to root with unsigned guest launch permitted by firmware.
2. **`crosvm` binary:** an arm64 Android `crosvm` built with Gunyah + Droid-VM virtio-gpu (`drm2kgsl`) support, either
   auto-discovered on the host or pointed to explicitly via `gunyah-crosvm=/path/to/crosvm`.
3. **Out-of-tree GPL-2.0 host kernel modules (supplied separately by the device owner):**
   - `gunyah_host_share` (Gunyah host memory sharing),
   - `gunyah_kvcalloc` (SM8650 large-table allocation workaround),
   - `gh_unmovable` (unmovable Gunyah CMA/guest pages),
   - `udmabuf` (on GKI 6.1 kernels that do not build `CONFIG_UDMABUF=y` in; stock S24 Ultra already has `/dev/udmabuf`).
   - **Licensing boundary:** these kernel modules are GPL-2.0 (see [references.md](references.md), `Droid-VM/gunyah_host_mod`)
     and are **never** bundled in OneiOS's MIT runtime package. `oneios-tool package` explicitly refuses any `*.ko`
     (including `*.ko.gz`, `*.ko.xz`, `*.ko.zst`) placed in a runtime staging directory.
4. **2 MiB hugepage / CMA pool vs One UI way-back cost:**
   - Gunyah requires contiguous guest memory backed by 2 MiB hugepages / CMA (`gunyah-mem-mib`).
   - Reserving a large hugepage pool removes that RAM from Android's reclaimable pool while active. `gunyah-mem-mib=0`
     (auto) bounds guest memory by available hugepages minus `ram-session-reserve` so One UI's return path (`surfaceflinger`,
     the composer, the fork's watcher, and `zygote` restart) keeps the headroom it needs.
   - As with `xnuhost`, the way back to One UI must always work: no grabbing side keys (`event0`, `event2`, `event4`),
     no realtime threads, stay in the session cgroup/namespace, and keep `ram-session-reserve` intact.

---

## 4. Switches (`xnuhost.conf` / `--set`)

All five switches are registered in [runtime/switches/src/lib.rs](../runtime/switches/src/lib.rs) and validated by
[runtime/xnuhost/src/config.rs](../runtime/xnuhost/src/config.rs). Every switch has `line: false`, so `xnuhost`'s
`switches:` log line is unchanged at defaults and when modified.

| Key | Values | Default | Meaning | Phone |
|---|---|---|---|---|
| `vm-backend` | `xnuhost\|gunyah\|auto` | `xnuhost` | `xnuhost`: hosted XNU process (default, required on locked S24 Ultra). `gunyah`: opt-in Gunyah/`crosvm` VM runner. `auto`: probe Gunyah and fall back to `xnuhost`. | Host-tested only (not booted) |
| `gunyah-mem-mib` | `0..=65536` | `0` | Guest RAM in MiB for Gunyah (`0` = auto-sized from available 2 MiB hugepages minus `ram-session-reserve`). | Host-tested only (not booted) |
| `gunyah-vcpus` | `0..=8` | `0` | Guest vCPU count for Gunyah (`0` = auto from host CPU topology). | Host-tested only (not booted) |
| `gunyah-crosvm` | path (< 512 bytes) | `""` (empty) | Optional explicit path to the `crosvm` binary; empty auto-discovers. | Host-tested only (not booted) |
| `gunyah-force` | `0\|1` | `0` | `1`: bypass host probe safety gates for experimental unlocked-kernel testing (may panic or reset a locked device). `0`: respect probe verdict. | Host-tested only (not booted) |

Example fragment in `<stage>/config/xnuhost.conf` (via `oneios-tool phone conf set`):

```text
vm-backend=auto
gunyah-mem-mib=4096
gunyah-vcpus=6
gunyah-crosvm=/data/local/tmp/crosvm
gunyah-force=0
```

---

## 5. Commands

### Probing and dry-run checks

```sh
# Read-only host capability probe via bridgectl (checks /dev/gunyah, hugepages, modules, crosvm)
bridgectl gunyah
bridgectl gunyah --json

# Standalone runner probe, preflight check, and dry-run command preview (starts no VM)
oneios-gunyah probe --json
oneios-gunyah check
oneios-gunyah --dry-run
```

### Building `bin/oneios-gunyah`

See [building.md](building.md) section 4 for toolchain prerequisites (NDK 28.2, `aarch64-linux-android`):

```sh
# Full runtime build including static bin/oneios-gunyah (requires runtime/gunyah/Cargo.toml)
runtime/build.sh --with-gunyah out/stage
# Equivalent environment toggle:
WITH_GUNYAH=1 runtime/build.sh out/stage

# Build only static bin/oneios-gunyah (no external/virglrenderer required; default output out/gunyah)
runtime/build.sh gunyah
runtime/build.sh gunyah out/stage-gunyah
```

When `runtime/gunyah/Cargo.toml` is present, `runtime/build.sh STAGE` builds and stages static `bin/oneios-gunyah`
automatically; when it is absent, standard `runtime/build.sh STAGE` is unchanged and `--with-gunyah` / `gunyah` fails
clearly with exit 1.

### Packaging with `--with-gunyah`

See [releases.md](releases.md) for manifest and verification rules:

```sh
# Standard package (no gunyah_runner field when bin/oneios-gunyah is absent)
runtime/package.sh 0.1.0-dev

# Package requiring bin/oneios-gunyah (fails if not staged; records "gunyah_runner": "bin/oneios-gunyah")
runtime/package.sh --with-gunyah 0.1.0-dev

# Package with a prebuilt arm64 oneios-gunyah binary
GUNYAH_BIN=out/gunyah/bin/oneios-gunyah runtime/package.sh --with-gunyah 0.1.0-dev
```

When `bin/oneios-gunyah` is staged and executable, `oneios-tool package manifest` includes it in `files` (`0755`) and
adds `"gunyah_runner": "bin/oneios-gunyah"` to `runtime.json`. When absent, `"gunyah_runner"` is omitted so existing
manifests remain byte-for-byte backward-compatible. Standard `scripts/release/release.sh` defaults are untouched.

---

## 6. Verification status

- **Host-tested only — not yet booted on a phone.**
- Verified on the build host:
  - Switch catalog + `xnuhost` config parsing, validation, error messages, precedence, and unchanged `switches:` line
    (`cargo test -p oneios-switches -p xnuhost --lib`).
  - `oneios-package` manifest emission with/without `bin/oneios-gunyah` and `.ko` kernel-module refusal
    (`cargo test -p oneios-package`).
  - `runtime/package.sh --with-gunyah` staging, `gunyah_runner` manifest field, default-absent manifest check, and `.ko`
    refusal (`runtime/package/test.sh`).
  - Static repository invariants (`.github/scripts/check-invariants.sh`).
