# Xiaomi Mi A3 (`laurel_sprout`, Qualcomm SM6125) — Project Treble Bring-Up

> **Status (2026-11-30): phone-booted.** The stock iOS 27.0.1 (`24A446`, arm64e) image set boots on the Mi A3 through
> `non-pac-emu` and the Treble bridges to backboardd's first frames on the panel (iOS's Apple-logo boot screen, CPU
> composition, `guest ready: first frame (it has content)` at +484 s), with AMFI enforcing. Not yet: the lock screen
> (still on the boot screen after a further 2+ minutes in the boot of 17:31, the guest CPU-bound), 3D (the stock 4.14
> kernel has no udmabuf or KGSL VBO), locked RAM. Section 7 has the boots, the faults and the fixes.

The **Xiaomi Mi A3** (`laurel_sprout`, Snapdragon 665 / `SM6125` / `trinket`) is OneiOS's **first non-Samsung Project
Treble test device**. Its hardware facts come from the `laurel-sprout` branch of `akshaynexus/iOSPlus10` (`b2ffcac`,
`docs/laurel_sprout/`), while its OneiOS host profile lives in:

- Host device table row (`xiaomi-mi-a3`): [`runtime/bridges/hw/host_device.rs`](../runtime/bridges/hw/host_device.rs)
  and [`tools/oneios-tool/crates/oneios-phone/src/host.rs`](../tools/oneios-tool/crates/oneios-phone/src/host.rs)
- Host profile record: [`profiles/host-xiaomi-mi-a3-sm6125.toml`](../profiles/host-xiaomi-mi-a3-sm6125.toml)
- Project Treble architecture & capability probes: [`docs/treble.md`](treble.md)

## 1. Why the Mi A3 for Project Treble Bring-Up

1. **First non-Samsung host row**: exercises `hw-backend=treble` + `hw-backend-fallback=1` by default without altering
   any Galaxy S24 Ultra (`galaxy-s24-ultra`) or Samsung default.
2. **Legacy 4.14 HIDL vendor**: runs LineageOS 24 atop a downstream Linux 4.14 kernel with legacy HIDL VINTF manifests
   (`/dev/hwbinder`), testing Treble fallback paths (`panel0-backlight`, generic evdev touch/keys, thermal zones,
   `power_supply`, HIDL Bluetooth/camera reporting).
3. **Safe A/B dual-boot testbench**: unlocked bootloader (`verifiedbootstate=orange`) with A/B slots (active `_b` on
   stock / dual-boot Android on `_a`), and standard PM6125 PON + GPIO 5 side keys that OneiOS never grabs so the way
   back to Android always works.

## 2. Verified Hardware Summary

Marks: **[F]** from `akshaynexus/iOSPlus10` (`laurel-sprout` `b2ffcac`), **[I]** inferred, **[U]** unknown until
measured on the phone under OneiOS.

| Subsystem | Hardware / Fact | OneiOS Handling |
|---|---|---|
| **Identity** | Model `Mi A3`, device `laurel_sprout`, SoC `SM6125` (Snapdragon 665 / `Trinket`), board platform `trinket` [F] | Matched by `Mi A3`, `laurel_sprout`, `SM6125`/`Trinket`, or `trinket` (tolerates empty `ro.soc.model` common on 4.14 LineageOS builds). |
| **CPUs & ISA** | 4× Kryo 260 Gold (`0x51AF8002`, Cortex-A73 class) + 4× Kryo 260 Silver (`0x51AF8014`, Cortex-A53 class) [F]. `/proc/cpuinfo` `Features: fp asimd evtstrm aes pmull sha1 sha2 crc32 cpuid` — **ARMv8.0 only: NO PAC (`paca`/`pacg`), NO LSE (`atomics`), NO RCpc (`lrcpc`), NO PAN** [F] | `bridgectl treble` (`probe_cpu_isa`) reports `cpu isa: armv8.0 (pac=no, lse=no, rcpc=no) -> no hardware PAC; needs arm64 iOS (e.g. iOS 16.5 20F66) or PAC-lowered userland`. See section 3 below. |
| **RAM** | 6 GB (`MemTotal 5738336 kB`) [F] | Fixed, locked RAM (`ram-giveback=0`, prefault, `mlock`) via `ram=auto`; never swapped. |
| **Display & Backlight** | 720×1560 @ 60 Hz, 320 dpi (`@2x` scale = 360×780 pt), Samsung `s6e8fco` or GVO `r692a9` AMOLED, DCS backlight max `2047`, waterdrop notch 179.2×53 px (corners 75 px) [F] | Row defaults: `panel-fallback=720x1560@60`, `width=720`, `height=1560`, `scale=2`, `hz=60`, `ONEIOS_BRIGHT_MAX=2047`. |
| **GPU** | Adreno 610 v1 (`/dev/kgsl-3d0`, `chipid 0x06010000`, `a610`, 320–950 MHz, no GMU) [F]. Downstream 4.14 kernels typically omit `/dev/udmabuf` [I] | `gpu=auto`, `astc=0`. When `/dev/udmabuf` is absent, `probe_gpu` explicitly reports `no /dev/udmabuf (4.14 kernel?): falls back to 2D until udmabuf is available` and xnuhost runs cleanly in 2D. |
| **Touch & Side Keys** | Goodix GT9883 or FocalTech FT3518 evdev touchscreen (non-Samsung); PM6125 PON / GPIO 5 side keys [F] | Generic evdev capability lookup (`INPUT_PROP_DIRECT` + `BTN_TOUCH` + `ABS_MT_*`). Side keys (`KEY_POWER`, `KEY_VOLUMEUP`, `KEY_VOLUMEDOWN`) are unconditionally `never_grab = true` (`takeover: false`). |
| **Wi-Fi / Bluetooth** | Qualcomm WCN3990 [F] | Treble STA interface discovery (`wlan0`) + HIDL Bluetooth probe (`hci_hidl.rs`). Status in an active session: [U]. |
| **Audio** | MAX98927 speaker amp + WCD937x codec [F] | Android NDK AAudio (`oneios-audio`) + MediaCodec (`oneios-encoder`). Status on Mi A3: [U]. |
| **Power & Haptics** | PMI632 smb5 charger & LDO ERM vibrator [F] | `hw-backend=treble`, `hw-backend-fallback=1` (generic `power_supply` + HIDL/evdev vibrator fallback). Status on Mi A3: [U]. |
| **Camera** | Qualcomm CAMSS gen1 (legacy HIDL `ICameraProvider`) [F] | Reported by `bridgectl treble` as HIDL fallback (`degraded` until a HIDL camera bridge exists). |
| **Android Vendor** | LineageOS 24 on 4.14 kernel, legacy HIDL vendor HALs, unlocked bootloader (`verifiedbootstate=orange`), A/B slots (`_b` stock / `_a` dual-boot) [F] | `return-graceful-ms=4000` so guest `logd` flushes logs to the Data store on return. |

## 3. ARMv8.0 iOS Image Guidance (No Hardware PAC)

Stock **iOS 27 (`24A446`, `iPhone18,2`)** ships an **`arm64e`** userland compiled with ARMv8.3 Pointer Authentication
(`paca`/`pacg`), LSE atomics (`atomics`), and RCpc (`lrcpc`). Because the Mi A3's Kryo 260 cores are **ARMv8.0 only**
(no hardware PAC), unmodified `arm64e` binaries trap (`SIGILL`) on PAC instructions that are not NOP-space encodings
(or fail authentication checks) unless either:

1. **Start with plain `arm64` iOS 16.5 (`20F66`, `iPhone10,3`) — recommended first boot**:
   Use [`profiles/ios-16.5-a56.toml`](../profiles/ios-16.5-a56.toml), whose OS, SystemOS, and AppOS userland is pure
   `arm64` (A11 / `T8015`, no PAC required), paired with the hosted kernel collection. This exercises the full
   `xnuhost` + Project Treble bridge stack on the Mi A3 without hitting missing-PAC traps in userland.
2. **PAC-lowered `arm64e` userland (future research)**:
   Running `arm64e` iOS 27 on ARMv8.0 hosts requires lowering/stripping non-NOP PAC instructions and LSE/RCpc encodings
   in the dyld shared cache and executables (similar to the no-PAC research noted in `iOSPlus10` / `UniXNU-zeta`):
   offline as `oneios-tool a64 lower` ([a64-lowering.md](a64-lowering.md), host-tested only), or at run time with the
   stock image as `non-pac-emu` (xnuhost rewrites and emulation), the route the phone boots of section 7 took.

## 4. Bring-Up and Read-Only Verification Commands

All diagnostic commands below are **strictly read-only** and safe to run while LineageOS is running.

### On the Mi A3 (via `adb` / root shell)

```sh
# 1. Verify host identity, KGSL chipid, udmabuf, and CPU count
adb push scripts/port/verify-host.sh /data/local/tmp/verify-host.sh
adb shell su -c 'sh /data/local/tmp/verify-host.sh'

# 2. Check host detection from the Mac/PC using oneios-tool
oneios-tool phone status

# 3. Capture read-only hardware + VINTF snapshot (including treble.txt)
oneios-tool phone hw --out out/mi-a3-hw

# 4. Run the full Project Treble capability, CPU ISA, power, input, and HAL readiness probe
adb push <STAGE>/bin/bridgectl /data/local/tmp/bridgectl
adb shell su -c '/data/local/tmp/bridgectl host'
adb shell su -c '/data/local/tmp/bridgectl treble'
```

### Offline Replay on a PC (using a captured snapshot)

```sh
ONEIOS_HOST_PROPS=out/mi-a3-hw/props.txt \
ONEIOS_HOST_ROOT=out/mi-a3-hw/root \
cargo run --manifest-path runtime/Cargo.toml --bin bridgectl -- treble
```

### Session Defaults Applied Automatically by `xnuhost`

When `xnuhost` detects the Mi A3 (`host-device=auto`, the default), it applies the `xiaomi-mi-a3` row automatically:

```ini
gpu=auto
panel-fallback=720x1560@60
width=720
height=1560
scale=2
hz=60
return-graceful-ms=4000
astc=0
hw-backend=treble
hw-backend-fallback=1
# plus environment default: ONEIOS_BRIGHT_MAX=2047
```

Any explicit setting in `/data/local/tmp/oneios/config/xnuhost.conf` (via `oneios-tool phone conf set ...`) or on the
command line overrides the table row.

## 5. Expected Phone Proof Lines

When first run on the physical Mi A3, verify these proof lines:

- **`scripts/port/verify-host.sh`**:
  - `host: model=Mi A3 device=laurel_sprout soc=... board=trinket`
  - `verify-host: profile ok (xiaomi-mi-a3)`
  - `kgsl chipid: 0x06010000` (or hex equivalent)
  - `cpus: 8`
- **`oneios-tool phone status`**:
  - `host: xiaomi-mi-a3 (Xiaomi Mi A3 (laurel_sprout, SM6125)), matched by ro.product.model=Mi A3; defaults: gpu=auto, panel-fallback=720x1560@60, width=720, height=1560, scale=2, hz=60, return-graceful-ms=4000, astc=0, hw-backend=treble, hw-backend-fallback=1, ONEIOS_BRIGHT_MAX=2047`
- **`bridgectl treble`**:
  - `host: xiaomi-mi-a3 (matched by ...)`
  - `treble: recommended hw-backend=treble (gpu=auto)`
  - `cpu isa: armv8.0 (pac=no, lse=no, rcpc=no) -> no hardware PAC; needs arm64 iOS (e.g. iOS 16.5 20F66) or PAC-lowered userland`
  - `backlight: /sys/class/backlight/panel0-backlight/brightness (max_brightness=2047, class=backlight)`
  - `gpu: kgsl-adreno (udmabuf=no, ...) -> no /dev/udmabuf (4.14 kernel?): falls back to 2D until udmabuf is available`
    (or `udmabuf=yes ... -> 3D via drm2kgsl + Turnip` if a custom kernel enables `CONFIG_UDMABUF`)
  - `input: ... (touch=1, ..., side_keys=... [never_grab], ...)` with `qpnp_pon` / `gpio-keys` marked `[never_grab]`
  - `treble host-hal: ready` (or `degraded` if optional audio/camera paths differ)
- **`xnuhost.log`** (first real boot with an `arm64` image):
  - `host: xiaomi-mi-a3 (Xiaomi Mi A3 (laurel_sprout, SM6125)), matched by ...`
  - `hw: <bridge>: backend treble (hw-backend=treble)` across bridges (with `falling back to samsung` where a legacy
    4.14 HIDL vendor lacks an AIDL service, thanks to `hw-backend-fallback=1`)
  - `gpu: treble probe: kgsl-adreno (udmabuf=no, ...) -> no /dev/udmabuf (4.14 kernel?): falls back to 2D until udmabuf is available`
  - `brightness: panel on: /sys/class/backlight/panel0-backlight/brightness` (capped at `2047`)
- **`xnuhost.log` with the stock `arm64e` iOS 27 and `non-pac-emu`** (seen on the phone 2026-11-30, section 7):
  - `non-pac-emu: on (host lacks hardware PAC; ...)`, `non-pac-emu: kernel LSE stub pool 4 MiB at ...`
  - `gpu: 2D: oneios-gpu-metal=0: no Metal accelerator; CoreAnimation composites on the CPU`
  - every 60 s: `non-pac-emu: 60 s: +N emulated (...), +H Mach-O header pages kept as signed, +S pages of signed
    headers given Apple's words back` (and `+F fp16`); no `not emulated` line, no
    `Launch Constraint Violation (enforcing)` line
  - `oneios-hid: touch screen: 1 user client(s) on the event service: IOHIDEventServiceUserClient (pid N, backboardd)`
    and `oneios-display: framebuffer opened by backboardd[N]`

## 6. Host Test Coverage (Current)

- `runtime/bridges/hw/test_treble.rs`: `cpu_isa_probe_distinguishes_armv80_armv83_and_x86` and
  `synthetic_xiaomi_mi_a3_laurel_sprout_treble_integration` (empty `ro.soc.model`, ARMv8.0 no-PAC `/proc/cpuinfo`,
  4.14 KGSL without `/dev/udmabuf`, `panel0-backlight` max `2047`, legacy HIDL VINTF manifest, Goodix touch +
  `never_grab` side keys, S24 Ultra default invariance).
- `runtime/bridges/hw/test_hw_backend.rs`: `xiaomi-mi-a3` table entry, `host_names()`, matching by model/device/platform.
- `runtime/xnuhost/src/config/tests.rs`: `xiaomi-mi-a3` config merge and Treble backend resolution alongside S24 Ultra
  invariance.
- `tools/oneios-tool/crates/oneios-phone/src/host.rs`: mirrored table (`table_matches_the_bridges`), matching, and
  `phone status` host line.
- `scripts/port/test-verify-host.sh`: `Mi A3` / `laurel_sprout` with `SM6125`, `Trinket`, and empty `ro.soc.model` +
  `board=trinket`, plus refusal of mismatched SoC/board/device.
- `runtime/core/src/insn.rs` `signed_header_bytes_cover_load_commands_past_the_first_page` and
  `runtime/xnuhost/src/arm64_emu.rs` `pages_of_a_signed_header_range_keep_apples_words` (section 7: the signed header
  range), `fp16_fmov_immediate_and_compare` (FEAT_FP16 scalar emulation).
- `runtime/xnuhost/src/config/tests.rs` `two_d_metal_off_adds_once_and_keeps_an_explicit_value` (no Metal accelerator
  in a 2D session); `runtime/xnuhost/src/sysreg.rs` `gic_and_sysreg` (PAC words are left to `emulate_kernel`).

## 7. Phone bring-up of iOS 27 (`24A446`, arm64e) on the Mi A3 (2026-11-30)

The Mi A3 (`514dc63dc64d`, LineageOS 24, Linux 4.14.357, `adb root`, no `su`) runs the stock iOS 27.0.1 image set
(`os.img` of 2026-11-10, Apple's trust caches unchanged) and the hosted 24A446 kernel (`kernel.kc` `37b7dcc7a78b`) with
`non-pac-emu` active (the host has no PAC, LSE or RCpc; section 3, route 2, taken without lowering the image). Session
config (`phone conf push`): `host-device=xiaomi-mi-a3`, `hw-backend=treble`, `hw-backend-fallback=1`,
`non-pac-emu=1`, `ram=2G`. The session was started by hand with the runtime's `bin/xnuhost ... --cpus 4 --mode takeover`
and `bin/oneios-display --session ... --takeover --logical 720x1560 --hz 60 --format bgra` (no OneOS app on this phone:
`phone switch`/`phone return` need the fork's `oneios_root.sh`; xnuhost was stopped with SIGTERM, its graceful stop:
`xnuhost I exit 0`).

### What the ARMv8.0 path needed (each found in a phone log, fixed, then booted)

| Fault (proof lines) | Cause | Fix |
|---|---|---|
| `fts_ts` (event2) not taken as the touch screen (double-tap-to-wake keys) | the Treble input classifier read its key bits first | `treble_input.rs`: a direct-touch device with `ABS_MT_*` is `Touchscreen`, `never_grab`; touch 103-408 us after the scan on the phone |
| `xnuhost --selftest` failed `PAC` on a non-PAC host | the selftest demanded hardware PAC | `session/host.rs`: passes when `non-pac-emu` is active |
| 1.35 M user traps a minute; kernel LSE traps; FIPS POST failing | PAC/LSE/RCpc words trap on every execution | 1:1 rewrites at fixup (`insn::non_pac_one_word*`), kernel LSE stub pool, in-stub user emulation (LL/SC), libcorecrypto's FIPS `__TEXT` kept unrewritten: 22/22 `FIPSPOST_USER` in 7.07 s, 292-804 user traps a minute |
| launchd respawned `usermanagerd` (229 times), `searchd` (173), `keybagd` exited: `AMFI: Launch Constraint Violation (enforcing), error info: c[8]p[1]m[5]e[5], (in-tc-with-constraint-category) launching proc[vc: 0 ...]`, then `exited with exit reason (namespace: 9 code: 0x1) - OS_REASON_EXEC`; SpringBoard and backboardd waited forever (`oneios-ubt` stacks: SpringBoard in `FBSystemShellInitialize` -> `-[RBSConnection _handshake]`, backboardd in `+[BSServicesConfiguration bootstrapConfiguration]` -> RunningBoardServices; runningboardd silent after `Cache loaded`, where the S24 Ultra's next asks usermanagerd for personas) | exec hashes a binary's header **and load commands** (its first 16 KiB signing page) from RAM at every exec. The non-PAC fixup skipped only a page that *starts* with the Mach-O magic; usermanagerd's load commands end at 4448 bytes and its `__text` starts at 4520 (keybagd 4416), in the second 4 KiB page, which got the rewrites after the first run. The first exec of each (`keybagd[12]`, `usermanagerd[13]`, launchd's early boot tasks) passed; every later exec found the hash wrong: `CS_VALID` lost (`vc: 0`) or the load refused | `insn::macho_signed_header_bytes` + `arm64_emu::note_signed_header_run`: when a header page is mapped, the pages after it up to the end of its signed range get Apple's words back (the originals the fixup kept) and stay unrewritten (their traps are emulated). Lasting count: `+S pages of signed headers given Apple's words back` on the 60 s `non-pac-emu:` line. `sheng-no-lc=1` (the kernel's launch-constraint skip) was tried first: it removed the AMFI lines but not the exits, which proved the constraint failure was a symptom; it is **not** a default |
| backboardd opened the HID services and the framebuffer (+439 s, boot of 17:07 with the fix above, AMFI enforcing), then died of SIGILL: `non-pac-emu: word 0x1eee1001 at pc 0x199e23e60 ... is not emulated`, `sheng-exit: backboardd[63] status 0x4`; chronod then aborted in QuartzCore `query_displays` (`sheng-exc: chronod[105] exception type=0xa`), and launchd restarted backboardd in a loop | `0x1eee1001` is `fmov h1, #1.0` (FEAT_FP16, followed by `fcmp h0, h1`): QuartzCore's render path; the Kryo 260 has no FP16 (`Features: fp asimd ...`, no `fphp`) | `arm64_emu::emulate_fp16` on the trapped thread's saved state, the scalar FP16 family: `fmov Hd, #imm8`, `fcmp`/`fcmpe` (NZCV, FPSR.IOC), and (boot 3 met `0x1ee60128` = `fmov w8, h9` next) `fmov` between general registers and halves, `fmov`/`fabs`/`fneg`/`fsqrt`, the 2-source arithmetic with `fmaxnm`/`fminnm`, `fcsel`, `fmadd` and siblings, `scvtf`/`ucvtf`/`fcvtzs`/`fcvtzu`; computed in f64 and rounded to the nearest half (ties to even). Counted as `+N fp16` on the 60 s `non-pac-emu:` line |
| Metal clients got a device that refused every open (`oneios-gpu: the host offers no 3D` and `droidvm-gpu: Metal accelerator stage 5`, `oneios-gpu-report: ... refusals +1 (op 1 0xe00002c7)`) | the default boot arguments' `droidvm-gpu-metal=1` publishes the Adreno accelerator whatever the host offers | xnuhost adds `oneios-gpu-metal=0` when no renderer was opened (`config::two_d_metal_off`): `gpu: 2D: oneios-gpu-metal=0: no Metal accelerator; CoreAnimation composites on the CPU`. A 3D session (the S24 Ultra's default) never reaches it |

### Result (boot of 2026-11-30 17:31, all fixes above, AMFI enforcing, `xnuhost` sha256 `eba33865c736...`)

```
xnuhost I gpu: 2D: oneios-gpu-metal=0: no Metal accelerator; CoreAnimation composites on the CPU
guest     [Event: boot] Early boot complete. Continuing system boot.                        (+292 s)
guest     oneios-display: framebuffer opened by backboardd[63], type 0: status 0            (+438 s)
guest     oneios-display: swap 1 accepted (reason 0)
xnuhost I guest ready: first frame (it has content)                                       (+484 s)
oneios-display: first frame posted (720x1560 buffer, stride 768, format 5 BGRA_8888, ...; held 482.5 s for session/ready)
```

No `Launch Constraint Violation (enforcing)` line, no `not emulated` word, backboardd alive; `adb exec-out screencap`
shows iOS's Apple-logo boot screen on the panel. Open, in order:

- **The lock screen.** SpringBoard had not drawn it 2+ minutes after the first frame: the guest is CPU-bound
  (`oneios-cpu: backboardd 215%, lsd 165%, ...`; host `CPU 402% of 800`). xnuhost runs with `--cpus 4` on this
  8-core phone (the earlier helper's choice), every `mach_absolute_time` traps (`droidvm-timebase-hz=24000000` on a
  19.2 MHz counter: launchd's mach trap -3 about 10,000 times in 30 s), and backboardd composites on the CPU.
- **chronod** aborts once per start in QuartzCore `query_displays` (`abort` from `ensure_displays`, reached from
  SwiftUI's environment setup in ChronoKit): the widget renderer, not on the boot path; not looked into yet.
- **RAM:** `ram=2G` is held, not locked (`memory: ram=2048 MiB is more than this host can hold without swapping it
  (677 MiB fit)`): the row's headroom terms leave 677 MiB on this 6 GB phone. Owner rule: locked RAM; a fit for the
  Mi A3 is still to be worked out.

### GPU: 2D is the limit of the stock 4.14 kernel

`gpuctl routes` on the Mi A3 (2026-11-30): `/dev/kgsl-3d0` opens (Adreno 610v1), but no route takes guest RAM (a
memfd) to KGSL: `a 4 GiB VBO (KGSL_MEMFLAGS_VBO): Invalid argument (22)`; `udmabuf of memfd pages FAIL
UDMABUF_CREATE: No such file or directory`; neither `/dev/dma_heap/system` nor `qcom,system` exists; and the user-memory
import by address (`SVM import at 0xADDR`, eight addresses, `USE_CPU_MAP` with and without `IOCOHERENT`, then plain)
answers `EINVAL` everywhere. Only `KGSL GPUOBJ_ALLOC + mmap` passes, KGSL's own memory, which is not where the guest's
buffers live. So drm2kgsl's design (guest pages imported into KGSL) cannot run on this kernel, and the session is 2D:
the CPU composites, the display helper shows the frames. A 3D path needs a kernel with `CONFIG_UDMABUF` (or KGSL's
VBO), i.e. a custom LineageOS kernel for `laurel_sprout`, then `gpuctl routes` again; not done.
