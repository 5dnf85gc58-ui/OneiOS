# oneios-gui: OneiOS Studio (GPUI Desktop Companion)

A standalone, GPU-accelerated Rust desktop GUI for `oneios-tool` and OneiOS workflows, built with **GPUI** and **GPUI Kit / `gpui-component`**. Designed around an OpenCode-inspired terminal-native aesthetic: warm near-black canvas (`#131111`), stepped hairline surfaces (`#181616` / `#201d1d`), `4px` corners, `1px` borders, integrated `TitleBar` and `StatusBar`, collapsible navigation rail, global collapsible bottom Console drawer, and a fuzzy Command Palette (`Ctrl+K` / `Cmd+K`), with instant OpenCode Dark / Light switching.

`tools/oneios-gui/` is intentionally a **standalone Cargo package** separate from `tools/oneios-tool/Cargo.toml` so the headless CLI stays fast, lightweight, and keeps its `no preserve_order` invariant untouched.

## Features

1. **Dashboard (`Ctrl+1` / `Cmd+1`)**
   - Auto-detects connected **ADB** (`adb devices -l`) and **Fastboot** (`fastboot devices -l`) devices, queries device properties (`model`, `codename`, `SoC`, active A/B slot, `ro.treble.enabled`, `ro.oneios.treble.standalone`, live `pidof xnuhost`, root status, and live `/data/local/tmp/oneios/{logs,session}/*.log` inventory), and classifies **Treble Boot (iOS)**, **Samsung / OneOS**, **Treble / Android One**, and **Fastboot** cleanly.
   - Focused Hero Device Bar with context-aware primary actions (e.g., for live Treble Boot: `Follow Live xnuhost.log`, `Pull & Analyze Live Log`, `Treble Telemetry`, `Open Treble Hub`; for Samsung/OneOS: `Switch to iOS`, `Return to One UI`, `Follow Live xnuhost.log`, `Open Samsung Hub`).
   - Guided 2-column workflow modes and a compact strip of both live on-phone logs and locally saved session logs.

2. **Samsung / OneOS Hub (`Ctrl+2` / `Cmd+2`)**
   - Session Control: `phone switch` (optional `--version-code`), `phone return`, `phone status`, `phone sums`, `phone image-check`, `phone display-restart`, and `phone pull-log`.
   - OneOS Android app controls (`oneios-tool app install`, `stage-scripts`, `version`, `doctor`) and runtime/image staging (`phone stage runtime` / `runtime-asis`, `phone manifest DIR --stage`).
   - Filterable `xnuhost.conf` switch table backed by `oneios-tool phone conf show|set|unset|clear` and `oneios-tool switches --json` (edits `/data/local/tmp/oneios/config/xnuhost.conf` outside `image/` and `manifest.json`).

3. **Project Treble / Android One Hub (`Ctrl+3` / `Cmd+3`)**
   - Live Treble Boot Telemetry Bar showing slot, `xnuhost` PID, and 1-click `Live Telemetry`, `Follow Live xnuhost.log`, and `Pull Log`.
   - Compact safety contract note plus a two-step arming switch before slot-writing GSI commands (`install-slot-b`, `switch-ios`, `switch-android`, `mark-good`; `--reboot` stays off unless explicitly enabled).
   - Structured 2x2 pipeline: Hardware Probe (`phone hw`, `bridgectl treble`, `a64 selftest`), Non-PAC A64 Table (`a64 lower` + stage to `/data/local/tmp/oneios/config/a64-patch-table.bin`), Standalone Launcher (`scripts/phone/treble-standalone.sh`), and Slot `_b` GSI Manager (`scripts/treble/build-gsi.sh` including read-only `export-img`).

4. **Build Studio (`Ctrl+4` / `Cmd+4`)**
   - Dense OpenCode-style build table with inline inputs, status tags, and streaming output into the global Console drawer (with Stop/Copy/Clear) for:
     - `oneios-tool` (release)
     - Runtime (`runtime/build.sh STAGE`)
     - Hosted XNU kernel (`HOSTED_OUT=<name> kernel/build-hosted.sh` — requires an explicit non-default `HOSTED_OUT` name)
     - Prelink (`kernel/prelink/build.sh`)
     - iOS Image Set (`scripts/image/build.sh`)
     - OneOS Android APK (`oneios-tool app build`)
   - Fast host test strip (`runtime/host-tests.sh` without `QEMU=1`, `kernel/tests/host.sh`, `cargo test` for `oneios-tool`).

5. **Logs & Diagnostics Workbench (`Ctrl+5` / `Cmd+5`)**
   - Resizable split workbench (`h_resizable`):
     - **On Phone (Live)** inventory listing every real `.log` discovered in `/data/local/tmp/oneios/logs/` and `/data/local/tmp/oneios/session/` (click row to stream live `tail -F`; 1-click Pull button safely pulls root-owned logs into `out/session-logs/<date>/` and opens them for `oneios-tool log` analysis), plus quick `xnuhost` and `dmesg` streams.
     - **Saved Locally** browser indexing `out/session-logs/` and `out/logs/` plus custom path loader.
   - **120 FPS virtualized log viewport** (`uniform_list` + `Scrollbar::vertical`) with batched real-time streaming, working auto-tail, click selection, and **Shift+click range selection**.
   - Instant search + filter chips (`All`, `Errors`, `GPU`, `Display`, `CPU/Perf`, `Non-PAC`, `Input`) with counts.
   - 1-row analyzer strip (`Summary`, `Timeline`, `GPU`, `CPU`, `Display`, `Perf`, `Stacks`, `Panic`, plus expandable `iOS Log` row for `phone pull-log` / `ioslog health|keyboard|haptics`).
   - 1-click **Save Snapshot**, **Copy Selected**, **Copy Filtered**, **Copy Full**, and **Bug Report** (Markdown).

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+1` .. `Ctrl+5` (`Cmd+1` .. `Cmd+5` on macOS) | Switch workspace tab |
| `Ctrl+K` (`Cmd+K`) | Open / close Command Palette |
| `Ctrl+B` (`Cmd+B`) | Toggle left navigation rail |
| `Ctrl+J` (`Cmd+J`) | Toggle global bottom Console drawer |
| `Ctrl+R` (`Cmd+R`) | Rescan ADB/Fastboot devices & phone/local logs |
| `Ctrl+Shift+T` (`Cmd+Shift+T`) | Toggle OpenCode Dark / Light theme |
| `Escape` | Close Command Palette |

## Build, Test & Launch

### Linux Prerequisites

`gpui-kit` renders via Vulkan/WGPU on Wayland or X11. Ensure standard desktop development libraries are installed (`wayland`, `libx11`, `libxcb`, `libxkbcommon`, `vulkan-loader`, `fontconfig`, `freetype2`).

### Run Unit Tests

```sh
cargo test --manifest-path tools/oneios-gui/Cargo.toml
```

### Build & Launch

```sh
cargo build --release --manifest-path tools/oneios-gui/Cargo.toml
./tools/oneios-gui/target/release/oneios-gui
```

Or run directly in debug mode:

```sh
cargo run --manifest-path tools/oneios-gui/Cargo.toml
```

`oneios-gui` automatically discovers the OneiOS repository root (or honors `ONEIOS_REPO`) and locates `oneios-tool` via `$ONEIOS_TOOL`, `tools/oneios-tool/target/release/oneios-tool`, `PATH`, or `cargo run` fallback.
