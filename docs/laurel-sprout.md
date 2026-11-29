# Xiaomi Mi A3 (`laurel_sprout`, Qualcomm SM6125) — Project Treble Bring-Up

> **Status (2026-11-30): Host-tested only — not yet booted with OneiOS on the Mi A3.**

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
   in the dyld shared cache and executables (similar to the no-PAC research noted in `iOSPlus10` / `UniXNU-zeta`). That
   is not yet implemented in OneiOS.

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
