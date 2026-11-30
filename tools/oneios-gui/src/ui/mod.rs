mod build_studio;
mod dashboard;
mod logs_view;
mod samsung;
pub mod theme;
mod treble;

pub use theme::{OpenCodePalette, apply_opencode_theme};

use crate::commands;
use crate::conf::{
    ConfEntry, SwitchSpec, curated_default_switches, parse_switches_json, parse_xnuhost_conf,
};
use crate::device::{ConnectedDevice, DevicePlatform, DeviceScanReport, scan_devices};
use crate::logs::{
    LogEntry, LogFilter, SessionLogFile, discover_session_logs, pull_remote_log_to_session,
    save_entries_snapshot,
};
use crate::paths::RepoPaths;
use crate::runner::{CancelHandle, CommandSpec, StreamEvent, run_capture, spawn_streaming};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::TitleBar;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, UniformListScrollHandle, Window, actions, div,
    prelude::FluentBuilder, px,
};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;

actions!(
    oneios_gui,
    [
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        ToggleCommandPalette,
        CloseCommandPalette,
        ToggleSidebar,
        ToggleTerminalDrawer,
        RefreshAll,
        ToggleTheme
    ]
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspaceTab {
    Dashboard,
    SamsungOneOs,
    TrebleAndroidOne,
    BuildStudio,
    LogsExplorer,
}

impl WorkspaceTab {
    pub const ALL: &'static [WorkspaceTab] = &[
        WorkspaceTab::Dashboard,
        WorkspaceTab::SamsungOneOs,
        WorkspaceTab::TrebleAndroidOne,
        WorkspaceTab::BuildStudio,
        WorkspaceTab::LogsExplorer,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Dashboard => "Dashboard",
            Self::SamsungOneOs => "Samsung / OneOS",
            Self::TrebleAndroidOne => "Treble / Android One",
            Self::BuildStudio => "Build Studio",
            Self::LogsExplorer => "Logs & Diagnostics",
        }
    }

    pub fn shortcut_hint(self) -> &'static str {
        match self {
            Self::Dashboard => "1",
            Self::SamsungOneOs => "2",
            Self::TrebleAndroidOne => "3",
            Self::BuildStudio => "4",
            Self::LogsExplorer => "5",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Dashboard => IconName::LayoutDashboard,
            Self::SamsungOneOs => IconName::Frame,
            Self::TrebleAndroidOne => IconName::Cpu,
            Self::BuildStudio => IconName::HardDrive,
            Self::LogsExplorer => IconName::SquareTerminal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Idle,
    Running,
    Passed,
    Failed(Option<i32>),
    Cancelled,
}

impl RunStatus {
    pub fn label(self) -> String {
        match self {
            Self::Idle => "Idle".to_string(),
            Self::Running => "Running".to_string(),
            Self::Passed => "Passed".to_string(),
            Self::Failed(Some(code)) => format!("Exit {code}"),
            Self::Failed(None) => "Failed".to_string(),
            Self::Cancelled => "Cancelled".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildTargetId {
    OneiosTool,
    Runtime,
    HostedKernel,
    Prelink,
    ImageSet,
    OneosApk,
    RuntimeHostTests,
    KernelHostTests,
    OneiosToolTests,
}

pub struct ConsoleState {
    pub title: String,
    pub command_preview: String,
    pub lines: Vec<(bool, String)>,
    pub status: RunStatus,
    pub cancel: Option<CancelHandle>,
}

impl Default for ConsoleState {
    fn default() -> Self {
        Self {
            title: "Console".to_string(),
            command_preview: String::new(),
            lines: Vec::new(),
            status: RunStatus::Idle,
            cancel: None,
        }
    }
}

impl ConsoleState {
    pub fn start(&mut self, title: impl Into<String>, preview: String, handle: CancelHandle) {
        self.title = title.into();
        self.command_preview = preview;
        self.lines.clear();
        self.status = RunStatus::Running;
        self.cancel = Some(handle);
    }

    pub fn push_line(&mut self, is_stderr: bool, text: String) {
        const MAX_LINES: usize = 8000;
        if self.lines.len() >= MAX_LINES {
            self.lines.drain(0..500);
        }
        self.lines.push((is_stderr, text));
    }

    pub fn finish(&mut self, code: Option<i32>, cancelled: bool) {
        self.cancel = None;
        if cancelled {
            self.status = RunStatus::Cancelled;
        } else if code == Some(0) {
            self.status = RunStatus::Passed;
        } else {
            self.status = RunStatus::Failed(code);
        }
    }

    pub fn full_text(&self) -> String {
        self.lines
            .iter()
            .map(|(_, l)| l.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogMode {
    LiveStream,
    SessionBrowser,
}

#[derive(Debug, Clone)]
enum PaletteAction {
    SwitchTab(WorkspaceTab),
    FollowLive(String),
    PullLiveXnuhost,
    ScanDevices,
    TrebleTelemetry,
    PhoneStatus,
    SwitchToIos,
    ReturnToOneUi,
    BuildOneiosTool,
    RunRuntimeTests,
    RunKernelTests,
    ToggleConsole,
    ToggleSidebar,
    ToggleTheme,
}

#[derive(Debug, Clone)]
struct PaletteEntry {
    category: &'static str,
    title: &'static str,
    subtitle: &'static str,
    shortcut: Option<&'static str>,
    action: PaletteAction,
}

pub struct OneiOSApp {
    pub(super) focus_handle: FocusHandle,
    pub(super) paths: RepoPaths,
    pub(super) active_tab: WorkspaceTab,
    pub(super) dark_mode: bool,
    pub(super) sidebar_collapsed: bool,

    // Global bottom terminal drawer
    pub(super) show_terminal_drawer: bool,
    pub(super) drawer_shows_build: bool,

    // Command palette overlay (Ctrl+K / Cmd+K)
    pub(super) show_command_palette: bool,
    pub(super) palette_input: Entity<InputState>,

    // Device state
    pub(super) scanning_devices: bool,
    pub(super) scan_report: DeviceScanReport,
    pub(super) selected_serial: Option<String>,

    // Toast notification banner
    pub(super) toast: Option<(String, bool)>,

    // Shared command console (Dashboard / Samsung / Treble)
    pub(super) hub_console: ConsoleState,

    // Samsung / OneOS inputs & conf state
    pub(super) samsung_version_code_input: Entity<InputState>,
    pub(super) samsung_stage_runtime_input: Entity<InputState>,
    pub(super) samsung_stage_manifest_input: Entity<InputState>,
    pub(super) samsung_app_apk_input: Entity<InputState>,
    pub(super) conf_key_input: Entity<InputState>,
    pub(super) conf_val_input: Entity<InputState>,
    pub(super) conf_filter_input: Entity<InputState>,
    pub(super) conf_entries: Vec<ConfEntry>,
    pub(super) conf_loaded: bool,
    pub(super) switch_catalog: Vec<SwitchSpec>,

    // Treble / Android One inputs & safety toggle
    pub(super) treble_hw_out_input: Entity<InputState>,
    pub(super) treble_cache_input: Entity<InputState>,
    pub(super) treble_table_out_input: Entity<InputState>,
    pub(super) treble_cpus_input: Entity<InputState>,
    pub(super) treble_ram_input: Entity<InputState>,
    pub(super) treble_export_img_input: Entity<InputState>,
    pub(super) treble_gsi_reboot: bool,
    pub(super) treble_gsi_armed: bool,

    // Build Studio inputs & status
    pub(super) build_stage_input: Entity<InputState>,
    pub(super) build_hosted_out_input: Entity<InputState>,
    pub(super) build_prelink_kernel_input: Entity<InputState>,
    pub(super) build_image_profile_input: Entity<InputState>,
    pub(super) build_image_kc_input: Entity<InputState>,
    pub(super) build_console: ConsoleState,
    pub(super) build_statuses: HashMap<BuildTargetId, RunStatus>,
    pub(super) active_build_target: Option<BuildTargetId>,

    // Logs & Diagnostics Explorer
    pub(super) log_mode: LogMode,
    pub(super) log_filter: LogFilter,
    pub(super) log_search_input: Entity<InputState>,
    pub(super) log_custom_path_input: Entity<InputState>,
    pub(super) ioslog_target_input: Entity<InputState>,
    pub(super) log_auto_scroll: bool,
    pub(super) log_source_label: String,
    pub(super) active_log_file: Option<PathBuf>,
    pub(super) active_remote_log_path: Option<String>,
    pub(super) log_entries: Vec<LogEntry>,
    pub(super) selected_log_lines: BTreeSet<usize>,
    pub(super) last_clicked_log_line: Option<usize>,
    pub(super) log_scroll_handle: UniformListScrollHandle,
    pub(super) live_log_cancel: Option<CancelHandle>,
    pub(super) live_log_file_kind: String,
    pub(super) pulling_phone_log: bool,
    pub(super) session_logs: Vec<SessionLogFile>,
    pub(super) analyzer_console: ConsoleState,
    pub(super) show_analyzer_drawer: bool,
    pub(super) show_ioslog_bar: bool,

    _subscriptions: Vec<Subscription>,
}

impl Focusable for OneiOSApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl OneiOSApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let paths = RepoPaths::discover();
        let session_logs = discover_session_logs(&paths.root);

        let palette_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Type a command, tab, or live log action... (Enter to run)")
        });

        let samsung_version_code_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Optional versionCode (e.g. 580)")
        });
        let samsung_stage_runtime_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Unpacked runtime dir")
                .default_value("out/stage/runtime")
        });
        let samsung_stage_manifest_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Dir with kernel.kc / image files")
                .default_value("out/kernel/24A446")
        });
        let samsung_app_apk_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Optional APK path or CI tag (empty = built)")
        });
        let conf_key_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Key (e.g. wifi)"));
        let conf_val_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Value (e.g. auto)"));
        let conf_filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filter switches by name or description...")
        });

        let treble_hw_out_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Output dir for phone hw dump")
                .default_value("out/hw-probe")
        });
        let treble_cache_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Path to dyld_shared_cache_arm64e")
                .default_value("out/ios27-cache/dyld_shared_cache_arm64e")
        });
        let treble_table_out_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Output a64-patch-table.bin path")
                .default_value("out/treble/a64-patch-table.bin")
        });
        let treble_cpus_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Optional --cpus (e.g. 8)"));
        let treble_ram_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Optional --ram (e.g. 2560M)"));
        let treble_export_img_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Output .img path for export-img")
                .default_value("out/treble/oneios-gsi.img")
        });

        let build_stage_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Runtime STAGE dir")
                .default_value("out/stage/runtime")
        });
        let build_hosted_out_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Required HOSTED_OUT name")
                .default_value("gui-hosted")
        });
        let build_prelink_kernel_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Path to hosted xnu.macho")
                .default_value("out/kernel/current-hosted-gui-hosted/xnu.macho")
        });
        let build_image_profile_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Profile TOML")
                .default_value("profiles/ios-27.0.1-iPhone18,2.toml")
        });
        let build_image_kc_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("kernel.kc path (empty = --no-kernel)")
                .default_value("out/kernel/24A446/kernel.kc")
        });

        let log_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filter lines (substring, case-insensitive)...")
        });
        let log_custom_path_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Open custom .log path..."));
        let ioslog_target_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("data.img / .logarchive / pulled dir")
                .default_value("out/pulled-ioslog")
        });

        let search_sub = cx.subscribe_in(
            &log_search_input,
            window,
            |_this, _, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let conf_filter_sub = cx.subscribe_in(
            &conf_filter_input,
            window,
            |_this, _, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let palette_sub = cx.subscribe_in(
            &palette_input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if this.show_command_palette => {
                    let q = this.palette_input.read(cx).value().to_string();
                    if let Some(first) = Self::filtered_palette_entries(&q).into_iter().next() {
                        this.execute_palette_action(first.action, window, cx);
                    }
                }
                _ => {}
            },
        );

        let mut app = Self {
            focus_handle: cx.focus_handle(),
            paths,
            active_tab: WorkspaceTab::Dashboard,
            dark_mode: true,
            sidebar_collapsed: false,
            show_terminal_drawer: false,
            drawer_shows_build: false,
            show_command_palette: false,
            palette_input,
            scanning_devices: false,
            scan_report: DeviceScanReport::default(),
            selected_serial: None,
            toast: None,
            hub_console: ConsoleState::default(),
            samsung_version_code_input,
            samsung_stage_runtime_input,
            samsung_stage_manifest_input,
            samsung_app_apk_input,
            conf_key_input,
            conf_val_input,
            conf_filter_input,
            conf_entries: Vec::new(),
            conf_loaded: false,
            switch_catalog: curated_default_switches(),
            treble_hw_out_input,
            treble_cache_input,
            treble_table_out_input,
            treble_cpus_input,
            treble_ram_input,
            treble_export_img_input,
            treble_gsi_reboot: false,
            treble_gsi_armed: false,
            build_stage_input,
            build_hosted_out_input,
            build_prelink_kernel_input,
            build_image_profile_input,
            build_image_kc_input,
            build_console: ConsoleState::default(),
            build_statuses: HashMap::new(),
            active_build_target: None,
            log_mode: LogMode::SessionBrowser,
            log_filter: LogFilter::All,
            log_search_input,
            log_custom_path_input,
            ioslog_target_input,
            log_auto_scroll: true,
            log_source_label: "No log selected".to_string(),
            active_log_file: None,
            active_remote_log_path: None,
            log_entries: Vec::new(),
            selected_log_lines: BTreeSet::new(),
            last_clicked_log_line: None,
            log_scroll_handle: UniformListScrollHandle::new(),
            live_log_cancel: None,
            live_log_file_kind: "xnuhost".to_string(),
            pulling_phone_log: false,
            session_logs,
            analyzer_console: ConsoleState::default(),
            show_analyzer_drawer: false,
            show_ioslog_bar: false,
            _subscriptions: vec![search_sub, conf_filter_sub, palette_sub],
        };

        app.refresh_devices(cx);
        app.load_switch_catalog(cx);
        app
    }

    pub(super) fn palette(&self) -> OpenCodePalette {
        OpenCodePalette::for_mode(self.dark_mode)
    }

    pub(super) fn platform_accent(&self, platform: DevicePlatform) -> Hsla {
        let p = self.palette();
        match platform {
            DevicePlatform::TrebleBoot => p.accent_green,
            DevicePlatform::AndroidOneTreble => p.accent_green,
            DevicePlatform::SamsungOneOs => p.accent_blue,
            DevicePlatform::Fastboot => p.accent_amber,
            DevicePlatform::GenericAndroid => p.ink_secondary,
        }
    }

    pub(super) fn active_device(&self) -> Option<&ConnectedDevice> {
        if let Some(sel) = &self.selected_serial
            && let Some(found) = self.scan_report.devices.iter().find(|d| &d.serial == sel)
        {
            return Some(found);
        }
        self.scan_report.devices.first()
    }

    pub(super) fn selected_serial_opt(&self) -> Option<String> {
        self.active_device().map(|d| d.serial.clone())
    }

    pub(super) fn set_toast(
        &mut self,
        message: impl Into<String>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.toast = Some((message.into(), is_error));
        cx.notify();
    }

    pub(super) fn copy_text(&mut self, text: String, label: &str, cx: &mut Context<Self>) {
        if text.is_empty() {
            self.set_toast(format!("Nothing to copy for {label}."), true, cx);
            return;
        }
        let line_count = text.lines().count();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.set_toast(
            format!("Copied {label} ({line_count} lines) to clipboard"),
            false,
            cx,
        );
    }

    pub(super) fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_command_palette = true;
        self.palette_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_command_palette {
            self.show_command_palette = false;
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    pub(super) fn refresh_devices(&mut self, cx: &mut Context<Self>) {
        if self.scanning_devices {
            return;
        }
        self.scanning_devices = true;
        let paths = self.paths.clone();
        self.session_logs = discover_session_logs(&paths.root);
        cx.notify();

        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let report = scan_devices(&paths);
            let _ = tx.send_blocking(report);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(report) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.scanning_devices = false;
                    let keep_serial = this.selected_serial.as_ref().and_then(|sel| {
                        report
                            .devices
                            .iter()
                            .find(|d| &d.serial == sel)
                            .map(|d| d.serial.clone())
                    });
                    this.selected_serial = keep_serial
                        .or_else(|| report.devices.first().map(|d| d.serial.clone()));
                    let count = report.devices.len();
                    this.scan_report = report;
                    if count == 0 {
                        this.set_toast("No ADB or Fastboot devices connected", false, cx);
                    } else {
                        let summary = this
                            .active_device()
                            .map(|d| format!("{} · {}", d.display_name(), d.platform.label()))
                            .unwrap_or_else(|| format!("{count} device(s)"));
                        this.set_toast(format!("Detected {summary}"), false, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn load_switch_catalog(&mut self, cx: &mut Context<Self>) {
        if !self.paths.oneios_tool.is_compiled() {
            return;
        }
        let spec = commands::switches_json(&self.paths);
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let res = run_capture(&spec).ok().and_then(|(code, out, _)| {
                if code == Some(0) {
                    Some(parse_switches_json(&out))
                } else {
                    None
                }
            });
            let _ = tx.send_blocking(res);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(switches)) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.switch_catalog = switches;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn refresh_phone_conf(&mut self, cx: &mut Context<Self>) {
        let serial = self.selected_serial_opt();
        let spec = commands::phone_conf_show(&self.paths, serial.as_deref());
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let res = run_capture(&spec);
            let _ = tx.send_blocking(res);
        });
        self.set_toast("Loading xnuhost.conf from phone...", false, cx);

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    match res {
                        Ok((Some(0), stdout, _)) => {
                            this.conf_entries = parse_xnuhost_conf(&stdout);
                            this.conf_loaded = true;
                            this.set_toast(
                                format!(
                                    "Loaded {} active override(s) from xnuhost.conf",
                                    this.conf_entries.len()
                                ),
                                false,
                                cx,
                            );
                        }
                        Ok((code, stdout, stderr)) => {
                            let detail = if !stderr.trim().is_empty() {
                                stderr.trim().to_string()
                            } else {
                                stdout.trim().to_string()
                            };
                            this.set_toast(
                                format!(
                                    "phone conf show exited {:?}: {}",
                                    code,
                                    detail.lines().next().unwrap_or("error")
                                ),
                                true,
                                cx,
                            );
                        }
                        Err(e) => this.set_toast(e, true, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn run_hub_command(&mut self, spec: CommandSpec, cx: &mut Context<Self>) {
        if let Some(prev) = self.hub_console.cancel.take() {
            prev.cancel();
        }
        let preview = spec.preview_command();
        let label = spec.display_label.clone();
        match spawn_streaming(spec) {
            Ok((handle, rx)) => {
                self.hub_console.start(label.clone(), preview, handle);
                self.drawer_shows_build = false;
                self.show_terminal_drawer = true;
                self.set_toast(format!("Running: {label}"), false, cx);
                cx.notify();

                cx.spawn(async move |this, cx| {
                    while let Ok(first_ev) = rx.recv().await {
                        let mut batch = vec![first_ev];
                        while batch.len() < 512 {
                            match rx.try_recv() {
                                Ok(ev) => batch.push(ev),
                                Err(_) => break,
                            }
                        }
                        let keep_going = this
                            .update(cx, |this, cx| {
                                for ev in batch {
                                    match ev {
                                        StreamEvent::Line { is_stderr, text } => {
                                            this.hub_console.push_line(is_stderr, text);
                                        }
                                        StreamEvent::Exited { code, cancelled } => {
                                            this.hub_console.finish(code, cancelled);
                                            let msg = format!(
                                                "{}: {}",
                                                this.hub_console.title,
                                                this.hub_console.status.label()
                                            );
                                            let is_err = matches!(
                                                this.hub_console.status,
                                                RunStatus::Failed(_)
                                            );
                                            this.set_toast(msg, is_err, cx);
                                        }
                                        StreamEvent::Error(err) => {
                                            this.hub_console.push_line(true, err.clone());
                                            this.hub_console.finish(None, false);
                                            this.set_toast(err, true, cx);
                                        }
                                    }
                                }
                                cx.notify();
                            })
                            .is_ok();
                        if !keep_going {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(e) => {
                self.hub_console.status = RunStatus::Failed(None);
                self.hub_console.push_line(true, e.clone());
                self.drawer_shows_build = false;
                self.show_terminal_drawer = true;
                self.set_toast(e, true, cx);
            }
        }
    }

    pub(super) fn run_build_target(
        &mut self,
        target: BuildTargetId,
        spec: CommandSpec,
        cx: &mut Context<Self>,
    ) {
        if let Some(prev) = self.build_console.cancel.take() {
            prev.cancel();
        }
        let preview = spec.preview_command();
        let label = spec.display_label.clone();
        match spawn_streaming(spec) {
            Ok((handle, rx)) => {
                self.active_build_target = Some(target);
                self.build_statuses.insert(target, RunStatus::Running);
                self.build_console.start(label.clone(), preview, handle);
                self.drawer_shows_build = true;
                self.show_terminal_drawer = true;
                self.set_toast(format!("Build started: {label}"), false, cx);
                cx.notify();

                cx.spawn(async move |this, cx| {
                    while let Ok(first_ev) = rx.recv().await {
                        let mut batch = vec![first_ev];
                        while batch.len() < 512 {
                            match rx.try_recv() {
                                Ok(ev) => batch.push(ev),
                                Err(_) => break,
                            }
                        }
                        let keep_going = this
                            .update(cx, |this, cx| {
                                for ev in batch {
                                    match ev {
                                        StreamEvent::Line { is_stderr, text } => {
                                            this.build_console.push_line(is_stderr, text);
                                        }
                                        StreamEvent::Exited { code, cancelled } => {
                                            this.build_console.finish(code, cancelled);
                                            let status = this.build_console.status;
                                            this.build_statuses.insert(target, status);
                                            if target == BuildTargetId::OneiosTool
                                                && status == RunStatus::Passed
                                            {
                                                this.paths =
                                                    RepoPaths::from_root(this.paths.root.clone());
                                                this.load_switch_catalog(cx);
                                            }
                                            this.set_toast(
                                                format!(
                                                    "{}: {}",
                                                    this.build_console.title,
                                                    status.label()
                                                ),
                                                matches!(status, RunStatus::Failed(_)),
                                                cx,
                                            );
                                        }
                                        StreamEvent::Error(err) => {
                                            this.build_console.push_line(true, err.clone());
                                            this.build_console.finish(None, false);
                                            this.build_statuses
                                                .insert(target, RunStatus::Failed(None));
                                            this.set_toast(err, true, cx);
                                        }
                                    }
                                }
                                cx.notify();
                            })
                            .is_ok();
                        if !keep_going {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(e) => {
                self.build_statuses.insert(target, RunStatus::Failed(None));
                self.build_console.push_line(true, e.clone());
                self.drawer_shows_build = true;
                self.show_terminal_drawer = true;
                self.set_toast(e, true, cx);
            }
        }
    }

    pub(super) fn start_live_log_stream(&mut self, cx: &mut Context<Self>) {
        let serial = self.selected_serial_opt();
        let file_kind = self.live_log_file_kind.clone();
        let spec = commands::phone_log_follow(&self.paths, serial.as_deref(), &file_kind, 400);
        let source_label = if file_kind == "dmesg" {
            "live · kernel dmesg".to_string()
        } else {
            format!("live · {file_kind}.log (auto session/logs)")
        };
        self.active_remote_log_path = None;
        self.spawn_live_log_spec(spec, source_label, format!("Following {file_kind}..."), cx);
    }

    pub(super) fn start_live_log_path(&mut self, remote_path: String, cx: &mut Context<Self>) {
        let serial = self.selected_serial_opt();
        let spec =
            commands::phone_log_follow_path(&self.paths, serial.as_deref(), &remote_path, 400);
        let short = remote_path
            .rsplit('/')
            .next()
            .unwrap_or(&remote_path)
            .to_string();
        self.active_remote_log_path = Some(remote_path.clone());
        self.spawn_live_log_spec(
            spec,
            format!("live · {remote_path}"),
            format!("Following live {short}..."),
            cx,
        );
    }

    fn spawn_live_log_spec(
        &mut self,
        spec: CommandSpec,
        source_label: String,
        toast_msg: String,
        cx: &mut Context<Self>,
    ) {
        self.stop_live_log_stream_silent();
        match spawn_streaming(spec) {
            Ok((handle, rx)) => {
                self.log_mode = LogMode::LiveStream;
                self.live_log_cancel = Some(handle);
                self.active_log_file = None;
                self.log_source_label = source_label;
                self.log_entries.clear();
                self.selected_log_lines.clear();
                self.last_clicked_log_line = None;
                self.set_toast(toast_msg, false, cx);
                cx.notify();

                cx.spawn(async move |this, cx| {
                    while let Ok(first_ev) = rx.recv().await {
                        // Drain all queued events into a single UI update batch.
                        let mut batch = vec![first_ev];
                        while batch.len() < 512 {
                            match rx.try_recv() {
                                Ok(ev) => batch.push(ev),
                                Err(_) => break,
                            }
                        }

                        let keep_going = this
                            .update(cx, |this, cx| {
                                const MAX_LOG_LINES: usize = 30_000;
                                let mut added_any = false;
                                for ev in batch {
                                    match ev {
                                        StreamEvent::Line { text, .. } => {
                                            if this.log_entries.len() >= MAX_LOG_LINES {
                                                this.log_entries.drain(0..2000);
                                            }
                                            let next_no = this
                                                .log_entries
                                                .last()
                                                .map(|e| e.line_no + 1)
                                                .unwrap_or(1);
                                            this.log_entries.push(LogEntry::parse(next_no, text));
                                            added_any = true;
                                        }
                                        StreamEvent::Exited { code, cancelled } => {
                                            this.live_log_cancel = None;
                                            if !cancelled {
                                                this.set_toast(
                                                    format!(
                                                        "Live log stream ended (exit {code:?})"
                                                    ),
                                                    code != Some(0),
                                                    cx,
                                                );
                                            }
                                        }
                                        StreamEvent::Error(err) => {
                                            this.live_log_cancel = None;
                                            this.set_toast(err, true, cx);
                                        }
                                    }
                                }
                                if added_any && this.log_auto_scroll {
                                    this.log_scroll_handle.scroll_to_bottom();
                                }
                                cx.notify();
                            })
                            .is_ok();
                        if !keep_going {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(e) => self.set_toast(e, true, cx),
        }
    }

    fn stop_live_log_stream_silent(&mut self) {
        if let Some(handle) = self.live_log_cancel.take() {
            handle.cancel();
        }
    }

    pub(super) fn stop_live_log_stream(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.live_log_cancel.take() {
            handle.cancel();
            self.set_toast("Stopped live log stream", false, cx);
        }
    }

    pub(super) fn pull_remote_phone_log(&mut self, remote_path: String, cx: &mut Context<Self>) {
        if self.pulling_phone_log {
            return;
        }
        self.pulling_phone_log = true;
        let root = self.paths.root.clone();
        let serial = self.selected_serial_opt();
        let short = remote_path
            .rsplit('/')
            .next()
            .unwrap_or(&remote_path)
            .to_string();
        self.set_toast(format!("Pulling {short} from phone..."), false, cx);

        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let res = pull_remote_log_to_session(&root, serial.as_deref(), &remote_path);
            let _ = tx.send_blocking(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.pulling_phone_log = false;
                    match res {
                        Ok(dest) => {
                            this.session_logs = discover_session_logs(&this.paths.root);
                            this.active_tab = WorkspaceTab::LogsExplorer;
                            this.open_log_file(dest, cx);
                        }
                        Err(e) => this.set_toast(e, true, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn save_live_snapshot(&mut self, cx: &mut Context<Self>) {
        let stem = self
            .active_remote_log_path
            .as_deref()
            .and_then(|p| p.rsplit('/').next())
            .map(|s| s.trim_end_matches(".log"))
            .unwrap_or(&self.live_log_file_kind);
        match save_entries_snapshot(&self.paths.root, &format!("live-{stem}"), &self.log_entries) {
            Ok(dest) => {
                self.session_logs = discover_session_logs(&self.paths.root);
                let rel = dest
                    .strip_prefix(&self.paths.root)
                    .unwrap_or(&dest)
                    .display()
                    .to_string();
                self.active_log_file = Some(dest);
                self.set_toast(
                    format!("Saved snapshot -> {rel} (analyzers ready)"),
                    false,
                    cx,
                );
            }
            Err(e) => self.set_toast(e, true, cx),
        }
    }

    pub(super) fn open_log_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.stop_live_log_stream_silent();
        let display = path
            .strip_prefix(&self.paths.root)
            .unwrap_or(&path)
            .display()
            .to_string();
        match fs::read_to_string(&path) {
            Ok(content) => {
                let all_lines: Vec<&str> = content.lines().collect();
                let total = all_lines.len();
                let start_idx = total.saturating_sub(30_000);
                self.log_entries = all_lines[start_idx..]
                    .iter()
                    .enumerate()
                    .map(|(i, line)| LogEntry::parse(start_idx + i + 1, *line))
                    .collect();
                self.selected_log_lines.clear();
                self.last_clicked_log_line = None;
                self.active_log_file = Some(path);
                self.active_remote_log_path = None;
                self.log_source_label = if start_idx > 0 {
                    format!("{display} (last 30,000 of {total} lines)")
                } else {
                    display.clone()
                };
                self.log_mode = LogMode::SessionBrowser;
                if self.log_auto_scroll {
                    self.log_scroll_handle.scroll_to_bottom();
                }
                self.set_toast(format!("Opened {display} ({total} lines)"), false, cx);
                cx.notify();
            }
            Err(e) => {
                self.set_toast(format!("Could not read {display}: {e}"), true, cx);
            }
        }
    }

    pub(super) fn run_log_analyzer(&mut self, spec: CommandSpec, cx: &mut Context<Self>) {
        if let Some(prev) = self.analyzer_console.cancel.take() {
            prev.cancel();
        }
        let preview = spec.preview_command();
        let label = spec.display_label.clone();
        match spawn_streaming(spec) {
            Ok((handle, rx)) => {
                self.show_analyzer_drawer = true;
                self.analyzer_console.start(label.clone(), preview, handle);
                self.set_toast(format!("Running {label}..."), false, cx);
                cx.notify();

                cx.spawn(async move |this, cx| {
                    while let Ok(first_ev) = rx.recv().await {
                        let mut batch = vec![first_ev];
                        while batch.len() < 512 {
                            match rx.try_recv() {
                                Ok(ev) => batch.push(ev),
                                Err(_) => break,
                            }
                        }
                        let keep_going = this
                            .update(cx, |this, cx| {
                                for ev in batch {
                                    match ev {
                                        StreamEvent::Line { is_stderr, text } => {
                                            this.analyzer_console.push_line(is_stderr, text);
                                        }
                                        StreamEvent::Exited { code, cancelled } => {
                                            this.analyzer_console.finish(code, cancelled);
                                            this.set_toast(
                                                format!(
                                                    "{}: {}",
                                                    this.analyzer_console.title,
                                                    this.analyzer_console.status.label()
                                                ),
                                                matches!(
                                                    this.analyzer_console.status,
                                                    RunStatus::Failed(_)
                                                ),
                                                cx,
                                            );
                                        }
                                        StreamEvent::Error(err) => {
                                            this.analyzer_console.push_line(true, err.clone());
                                            this.analyzer_console.finish(None, false);
                                        }
                                    }
                                }
                                cx.notify();
                            })
                            .is_ok();
                        if !keep_going {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(e) => self.set_toast(e, true, cx),
        }
    }

    pub(super) fn toggle_theme(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.dark_mode = !self.dark_mode;
        apply_opencode_theme(self.dark_mode, cx);
        self.set_toast(
            if self.dark_mode {
                "OpenCode Dark theme active"
            } else {
                "OpenCode Light theme active"
            },
            false,
            cx,
        );
    }

    fn all_palette_entries() -> Vec<PaletteEntry> {
        vec![
            PaletteEntry {
                category: "LIVE LOGS",
                title: "Follow Live xnuhost.log",
                subtitle: "Stream live xnuhost.log from logs/ or session/",
                shortcut: None,
                action: PaletteAction::FollowLive("xnuhost".to_string()),
            },
            PaletteEntry {
                category: "LIVE LOGS",
                title: "Follow Live treble-init.log",
                subtitle: "Stream Treble GSI boot init log in real time",
                shortcut: None,
                action: PaletteAction::FollowLive("treble-init".to_string()),
            },
            PaletteEntry {
                category: "LIVE LOGS",
                title: "Follow Live display.log",
                subtitle: "Stream KMS / display helper log",
                shortcut: None,
                action: PaletteAction::FollowLive("display".to_string()),
            },
            PaletteEntry {
                category: "LIVE LOGS",
                title: "Follow Kernel dmesg",
                subtitle: "Stream Linux kernel dmesg live over ADB",
                shortcut: None,
                action: PaletteAction::FollowLive("dmesg".to_string()),
            },
            PaletteEntry {
                category: "LIVE LOGS",
                title: "Pull Live xnuhost.log",
                subtitle: "Pull root-owned xnuhost.log to out/session-logs/ & open",
                shortcut: None,
                action: PaletteAction::PullLiveXnuhost,
            },
            PaletteEntry {
                category: "NAVIGATE",
                title: "Dashboard",
                subtitle: "Device telemetry, quick actions, and recent logs",
                shortcut: Some("1"),
                action: PaletteAction::SwitchTab(WorkspaceTab::Dashboard),
            },
            PaletteEntry {
                category: "NAVIGATE",
                title: "Samsung / OneOS",
                subtitle: "Session switching, staging, OneOS app, and xnuhost.conf",
                shortcut: Some("2"),
                action: PaletteAction::SwitchTab(WorkspaceTab::SamsungOneOs),
            },
            PaletteEntry {
                category: "NAVIGATE",
                title: "Treble / Android One",
                subtitle: "HW probe, non-PAC table, standalone launcher, slot _b GSI",
                shortcut: Some("3"),
                action: PaletteAction::SwitchTab(WorkspaceTab::TrebleAndroidOne),
            },
            PaletteEntry {
                category: "NAVIGATE",
                title: "Build Studio",
                subtitle: "Build targets and fast host tests (no QEMU)",
                shortcut: Some("4"),
                action: PaletteAction::SwitchTab(WorkspaceTab::BuildStudio),
            },
            PaletteEntry {
                category: "NAVIGATE",
                title: "Logs & Diagnostics",
                subtitle: "Split log workbench, live phone files, analyzers, and copy",
                shortcut: Some("5"),
                action: PaletteAction::SwitchTab(WorkspaceTab::LogsExplorer),
            },
            PaletteEntry {
                category: "DEVICE",
                title: "Scan ADB & Fastboot Devices",
                subtitle: "Refresh connected devices, live PIDs, and phone logs",
                shortcut: Some("^R"),
                action: PaletteAction::ScanDevices,
            },
            PaletteEntry {
                category: "DEVICE",
                title: "Treble Boot Live Telemetry",
                subtitle: "Inspect slot, standalone prop, xnuhost PID, and milestones",
                shortcut: None,
                action: PaletteAction::TrebleTelemetry,
            },
            PaletteEntry {
                category: "DEVICE",
                title: "Run Phone Status",
                subtitle: "oneios-tool phone status on active device",
                shortcut: None,
                action: PaletteAction::PhoneStatus,
            },
            PaletteEntry {
                category: "DEVICE",
                title: "Switch to iOS (Samsung / OneOS)",
                subtitle: "oneios-tool phone switch",
                shortcut: None,
                action: PaletteAction::SwitchToIos,
            },
            PaletteEntry {
                category: "DEVICE",
                title: "Return to One UI",
                subtitle: "oneios-tool phone return",
                shortcut: None,
                action: PaletteAction::ReturnToOneUi,
            },
            PaletteEntry {
                category: "BUILD",
                title: "Build oneios-tool (Release)",
                subtitle: "Compile release CLI binary into tools/oneios-tool/target/release",
                shortcut: None,
                action: PaletteAction::BuildOneiosTool,
            },
            PaletteEntry {
                category: "BUILD",
                title: "Run Runtime Fast Host Tests",
                subtitle: "runtime/host-tests.sh (no QEMU)",
                shortcut: None,
                action: PaletteAction::RunRuntimeTests,
            },
            PaletteEntry {
                category: "BUILD",
                title: "Run Kernel Fast Host Tests",
                subtitle: "kernel/tests/host.sh",
                shortcut: None,
                action: PaletteAction::RunKernelTests,
            },
            PaletteEntry {
                category: "VIEW",
                title: "Toggle Bottom Console Drawer",
                subtitle: "Show or hide global command output console",
                shortcut: Some("^J"),
                action: PaletteAction::ToggleConsole,
            },
            PaletteEntry {
                category: "VIEW",
                title: "Toggle Sidebar Rail",
                subtitle: "Expand or collapse left navigation rail",
                shortcut: Some("^B"),
                action: PaletteAction::ToggleSidebar,
            },
            PaletteEntry {
                category: "VIEW",
                title: "Toggle Dark / Light Theme",
                subtitle: "Switch between OpenCode Dark and Light palettes",
                shortcut: Some("^⇧T"),
                action: PaletteAction::ToggleTheme,
            },
        ]
    }

    fn fuzzy_matches(query: &str, hay: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let q = query.to_ascii_lowercase();
        let h = hay.to_ascii_lowercase();
        if h.contains(&q) {
            return true;
        }
        let mut h_chars = h.chars();
        q.chars()
            .filter(|c| !c.is_whitespace())
            .all(|qc| h_chars.any(|hc| hc == qc))
    }

    fn filtered_palette_entries(query: &str) -> Vec<PaletteEntry> {
        let q = query.trim();
        Self::all_palette_entries()
            .into_iter()
            .filter(|e| {
                Self::fuzzy_matches(q, e.title)
                    || Self::fuzzy_matches(q, e.subtitle)
                    || Self::fuzzy_matches(q, e.category)
            })
            .collect()
    }

    fn execute_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_command_palette(window, cx);
        match action {
            PaletteAction::SwitchTab(tab) => {
                self.active_tab = tab;
                cx.notify();
            }
            PaletteAction::FollowLive(kind) => {
                self.active_tab = WorkspaceTab::LogsExplorer;
                self.live_log_file_kind = kind;
                self.start_live_log_stream(cx);
            }
            PaletteAction::PullLiveXnuhost => {
                let remote = self
                    .active_device()
                    .and_then(|d| d.preferred_xnuhost_log())
                    .map(|f| f.remote_path.clone())
                    .unwrap_or_else(|| "/data/local/tmp/oneios/logs/xnuhost.log".to_string());
                self.pull_remote_phone_log(remote, cx);
            }
            PaletteAction::ScanDevices => self.refresh_devices(cx),
            PaletteAction::TrebleTelemetry => {
                let serial = self.selected_serial_opt();
                let spec = commands::treble_live_telemetry(&self.paths, serial.as_deref());
                self.run_hub_command(spec, cx);
            }
            PaletteAction::PhoneStatus => {
                let serial = self.selected_serial_opt();
                let spec = commands::phone_status(&self.paths, serial.as_deref());
                self.run_hub_command(spec, cx);
            }
            PaletteAction::SwitchToIos => {
                let serial = self.selected_serial_opt();
                let spec = commands::phone_switch(&self.paths, serial.as_deref(), None);
                self.run_hub_command(spec, cx);
            }
            PaletteAction::ReturnToOneUi => {
                let serial = self.selected_serial_opt();
                let spec = commands::phone_return(&self.paths, serial.as_deref());
                self.run_hub_command(spec, cx);
            }
            PaletteAction::BuildOneiosTool => {
                let spec = commands::build_oneios_tool(&self.paths);
                self.run_build_target(BuildTargetId::OneiosTool, spec, cx);
            }
            PaletteAction::RunRuntimeTests => {
                let spec = commands::test_runtime_host(&self.paths);
                self.run_build_target(BuildTargetId::RuntimeHostTests, spec, cx);
            }
            PaletteAction::RunKernelTests => {
                let spec = commands::test_kernel_host(&self.paths);
                self.run_build_target(BuildTargetId::KernelHostTests, spec, cx);
            }
            PaletteAction::ToggleConsole => {
                self.show_terminal_drawer = !self.show_terminal_drawer;
                cx.notify();
            }
            PaletteAction::ToggleSidebar => {
                self.sidebar_collapsed = !self.sidebar_collapsed;
                cx.notify();
            }
            PaletteAction::ToggleTheme => {
                self.toggle_theme(window, cx);
            }
        }
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let active_dev = self.active_device();

        let (pill_dot, pill_text) = match active_dev {
            Some(dev) => {
                let dot = self.platform_accent(dev.platform);
                let live_suffix = if dev.xnuhost_running {
                    " · iOS Live"
                } else {
                    ""
                };
                let slot_part = if dev.active_slot.is_empty() || dev.active_slot == "non-A/B" {
                    String::new()
                } else {
                    format!(" · {}", dev.active_slot)
                };
                (
                    dot,
                    format!(
                        "{} · {}{}{}",
                        dev.display_name(),
                        dev.platform.short_badge(),
                        slot_part,
                        live_suffix
                    ),
                )
            }
            None => (p.ink_muted, "No device".to_string()),
        };

        TitleBar::new().child(
            h_flex()
                .w_full()
                .h_full()
                .pr_2()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .size(px(20.0))
                                .rounded(px(4.0))
                                .bg(p.primary_bg)
                                .text_color(p.primary_fg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .font_family("monospace")
                                .font_weight(FontWeight::BOLD)
                                .text_xs()
                                .child("1i"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .child("OneiOS"),
                        )
                        .child(div().w(px(1.0)).h(px(14.0)).bg(p.border))
                        .child(
                            h_flex()
                                .id("titlebar-device-pill")
                                .gap(px(6.0))
                                .px_2()
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(p.border_subtle)
                                .bg(p.surface)
                                .items_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(p.surface_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_tab = WorkspaceTab::Dashboard;
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .size(px(7.0))
                                        .rounded(px(999.0))
                                        .bg(pill_dot),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.ink_secondary)
                                        .child(pill_text),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            h_flex()
                                .id("titlebar-cmd-palette")
                                .gap_2()
                                .px_2()
                                .py(px(3.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.surface)
                                .items_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(p.surface_hover))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_command_palette(window, cx);
                                }))
                                .child(
                                    Icon::new(IconName::Search)
                                        .size(px(12.0))
                                        .text_color(p.ink_muted),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.ink_muted)
                                        .child("Commands"),
                                )
                                .child(Kbd::label(if cfg!(target_os = "macos") {
                                    "⌘K"
                                } else {
                                    "Ctrl+K"
                                })),
                        )
                        .child(
                            Button::new("titlebar-scan")
                                .ghost()
                                .xsmall()
                                .icon(IconName::RefreshCw)
                                .loading(self.scanning_devices)
                                .label("Scan")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_devices(cx);
                                })),
                        ),
                ),
        )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let active_serial = self.selected_serial_opt();
        let width = if self.sidebar_collapsed {
            px(52.0)
        } else {
            px(220.0)
        };

        v_flex()
            .w(width)
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(p.border)
            .bg(p.rail)
            .justify_between()
            .overflow_hidden()
            .child(
                v_flex()
                    .w_full()
                    .p_2()
                    .gap_3()
                    // Workspace section header + collapse toggle
                    .child(
                        h_flex()
                            .w_full()
                            .px_1()
                            .justify_between()
                            .items_center()
                            .when(!self.sidebar_collapsed, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.ink_muted)
                                        .child("WORKSPACE"),
                                )
                            })
                            .child(
                                Button::new("toggle-sidebar-rail")
                                    .ghost()
                                    .xsmall()
                                    .icon(if self.sidebar_collapsed {
                                        IconName::PanelLeftOpen
                                    } else {
                                        IconName::PanelLeftClose
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sidebar_collapsed = !this.sidebar_collapsed;
                                        cx.notify();
                                    })),
                            ),
                    )
                    // Navigation items
                    .child(
                        v_flex().w_full().gap(px(2.0)).children(
                            WorkspaceTab::ALL.iter().map(|&tab| {
                                let active = self.active_tab == tab;
                                let row_bg = if active {
                                    p.surface
                                } else {
                                    gpui_kit::transparent_black()
                                };
                                let fg = if active { p.ink } else { p.ink_secondary };
                                let live_dot = tab == WorkspaceTab::LogsExplorer
                                    && self.live_log_cancel.is_some();

                                h_flex()
                                    .id(("nav-tab", tab as usize))
                                    .w_full()
                                    .h(px(30.0))
                                    .rounded(px(4.0))
                                    .bg(row_bg)
                                    .text_color(fg)
                                    .cursor_pointer()
                                    .items_center()
                                    .justify_between()
                                    .overflow_hidden()
                                    .hover(|s| s.bg(p.surface_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.active_tab = tab;
                                        cx.notify();
                                    }))
                                    .child(
                                        h_flex()
                                            .h_full()
                                            .items_center()
                                            .gap_2()
                                            // Crisp 2px OpenCode left accent bar
                                            .child(div().w(px(2.0)).h(px(16.0)).rounded(px(1.0)).bg(
                                                if active {
                                                    p.accent_blue
                                                } else {
                                                    gpui_kit::transparent_black()
                                                },
                                            ))
                                            .child(
                                                Icon::new(tab.icon())
                                                    .size(px(14.0))
                                                    .text_color(if active {
                                                        p.ink
                                                    } else {
                                                        p.ink_muted
                                                    }),
                                            )
                                            .when(!self.sidebar_collapsed, |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(if active {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .truncate()
                                                        .child(tab.title()),
                                                )
                                            }),
                                    )
                                    .when(!self.sidebar_collapsed, |el| {
                                        el.child(
                                            h_flex()
                                                .pr(px(6.0))
                                                .gap_1()
                                                .items_center()
                                                .when(live_dot, |row| {
                                                    row.child(
                                                        div()
                                                            .size(px(6.0))
                                                            .rounded(px(999.0))
                                                            .bg(p.accent_green),
                                                    )
                                                })
                                                .child(Kbd::label(tab.shortcut_hint())),
                                        )
                                    })
                            }),
                        ),
                    )
                    // Hairline divider + clickable Devices section
                    .when(!self.sidebar_collapsed, |el| {
                        el.child(div().w_full().h(px(1.0)).bg(p.border_subtle))
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .px_1()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.ink_muted)
                                                    .child(format!(
                                                        "DEVICES ({})",
                                                        self.scan_report.devices.len()
                                                    )),
                                            )
                                            .child(
                                                Button::new("rail-rescan")
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::RefreshCw)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.refresh_devices(cx);
                                                    })),
                                            ),
                                    )
                                    .child(if self.scan_report.devices.is_empty() {
                                        div()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .text_color(p.ink_muted)
                                            .child("No USB device detected")
                                            .into_any_element()
                                    } else {
                                        v_flex()
                                            .w_full()
                                            .gap(px(2.0))
                                            .children(self.scan_report.devices.iter().enumerate().map(
                                                |(i, dev)| {
                                                    let is_sel = active_serial.as_deref()
                                                        == Some(dev.serial.as_str());
                                                    let dot = self.platform_accent(dev.platform);
                                                    let serial = dev.serial.clone();
                                                    v_flex()
                                                        .id(("rail-dev", i))
                                                        .w_full()
                                                        .px_2()
                                                        .py(px(5.0))
                                                        .rounded(px(4.0))
                                                        .border_1()
                                                        .border_color(if is_sel {
                                                            p.border
                                                        } else {
                                                            gpui_kit::transparent_black()
                                                        })
                                                        .bg(if is_sel {
                                                            p.surface
                                                        } else {
                                                            gpui_kit::transparent_black()
                                                        })
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(p.surface_hover))
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.selected_serial =
                                                                    Some(serial.clone());
                                                                this.set_toast(
                                                                    format!(
                                                                        "Active device: {serial}"
                                                                    ),
                                                                    false,
                                                                    cx,
                                                                );
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(
                                                            h_flex()
                                                                .gap(px(6.0))
                                                                .items_center()
                                                                .child(
                                                                    div()
                                                                        .size(px(7.0))
                                                                        .flex_shrink_0()
                                                                        .rounded(px(999.0))
                                                                        .bg(dot),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(if is_sel {
                                                                            FontWeight::SEMIBOLD
                                                                        } else {
                                                                            FontWeight::NORMAL
                                                                        })
                                                                        .text_color(p.ink)
                                                                        .truncate()
                                                                        .child(dev.display_name()),
                                                                ),
                                                        )
                                                        .child(
                                                            h_flex()
                                                                .pl(px(13.0))
                                                                .gap_1()
                                                                .items_center()
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(p.ink_muted)
                                                                        .truncate()
                                                                        .child(format!(
                                                                            "{} · {}",
                                                                            dev.platform
                                                                                .short_badge(),
                                                                            dev.active_slot
                                                                        )),
                                                                )
                                                                .when(dev.xnuhost_running, |row| {
                                                                    row.child(
                                                                        div()
                                                                            .text_xs()
                                                                            .text_color(
                                                                                p.accent_green,
                                                                            )
                                                                            .child("●"),
                                                                    )
                                                                }),
                                                        )
                                                },
                                            ))
                                            .into_any_element()
                                    }),
                            )
                    }),
            )
            // Compact repo path footer
            .when(!self.sidebar_collapsed, |el| {
                el.child(
                    div()
                        .w_full()
                        .px_3()
                        .py_2()
                        .border_t_1()
                        .border_color(p.border_subtle)
                        .font_family("monospace")
                        .text_xs()
                        .text_color(p.ink_muted)
                        .truncate()
                        .child(self.paths.root.display().to_string()),
                )
            })
    }

    fn render_global_terminal_drawer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let console = if self.drawer_shows_build {
            &self.build_console
        } else {
            &self.hub_console
        };
        let status_color = match console.status {
            RunStatus::Idle => p.ink_muted,
            RunStatus::Running => p.accent_blue,
            RunStatus::Passed => p.accent_green,
            RunStatus::Failed(_) => p.accent_red,
            RunStatus::Cancelled => p.accent_amber,
        };
        let is_running = console.status == RunStatus::Running;
        let line_count = console.lines.len();
        let hub_running = self.hub_console.status == RunStatus::Running;
        let build_running = self.build_console.status == RunStatus::Running;

        v_flex()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(p.border)
            .bg(p.rail)
            // Drawer header bar
            .child(
                h_flex()
                    .w_full()
                    .h(px(32.0))
                    .px_3()
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .overflow_hidden()
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .child(
                                        Button::new("drawer-tab-hub")
                                            .xsmall()
                                            .with_variant(if !self.drawer_shows_build {
                                                gpui_kit::component::button::ButtonVariant::Secondary
                                            } else {
                                                gpui_kit::component::button::ButtonVariant::Ghost
                                            })
                                            .label(if hub_running {
                                                "Workspace ●"
                                            } else {
                                                "Workspace"
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.drawer_shows_build = false;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("drawer-tab-build")
                                            .xsmall()
                                            .with_variant(if self.drawer_shows_build {
                                                gpui_kit::component::button::ButtonVariant::Secondary
                                            } else {
                                                gpui_kit::component::button::ButtonVariant::Ghost
                                            })
                                            .label(if build_running {
                                                "Build ●"
                                            } else {
                                                "Build"
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.drawer_shows_build = true;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(div().w(px(1.0)).h(px(12.0)).bg(p.border))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .truncate()
                                    .child(console.title.clone()),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(status_color.opacity(0.15))
                                    .text_xs()
                                    .text_color(status_color)
                                    .child(console.status.label()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family("monospace")
                                    .text_color(p.ink_muted)
                                    .child(format!("{line_count}L")),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .flex_shrink_0()
                            .when(is_running, |el| {
                                el.child(
                                    Button::new("drawer-cancel")
                                        .danger()
                                        .xsmall()
                                        .icon(IconName::Square)
                                        .label("Stop")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if this.drawer_shows_build {
                                                if let Some(h) = this.build_console.cancel.take() {
                                                    h.cancel();
                                                    if let Some(t) = this.active_build_target {
                                                        this.build_statuses
                                                            .insert(t, RunStatus::Cancelled);
                                                    }
                                                    this.set_toast("Cancelling build...", false, cx);
                                                }
                                            } else if let Some(h) = this.hub_console.cancel.take() {
                                                h.cancel();
                                                this.set_toast("Cancelling command...", false, cx);
                                            }
                                        })),
                                )
                            })
                            .child(
                                Button::new("drawer-copy")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Copy)
                                    .label("Copy")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let text = if this.drawer_shows_build {
                                            this.build_console.full_text()
                                        } else {
                                            this.hub_console.full_text()
                                        };
                                        this.copy_text(text, "console output", cx);
                                    })),
                            )
                            .child(
                                Button::new("drawer-clear")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Delete)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.drawer_shows_build {
                                            this.build_console.lines.clear();
                                        } else {
                                            this.hub_console.lines.clear();
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("drawer-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Close)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_terminal_drawer = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            // Command preview line
            .when(!console.command_preview.is_empty(), |el| {
                el.child(
                    div()
                        .w_full()
                        .px_3()
                        .py(px(3.0))
                        .border_b_1()
                        .border_color(p.border_subtle)
                        .bg(p.canvas)
                        .font_family("monospace")
                        .text_xs()
                        .text_color(p.ink_muted)
                        .truncate()
                        .child(format!("$ {}", console.command_preview)),
                )
            })
            // Output body
            .child(
                div()
                    .id("global-terminal-scroll")
                    .w_full()
                    .h(px(210.0))
                    .px_3()
                    .py_2()
                    .bg(p.terminal_bg)
                    .font_family("monospace")
                    .text_xs()
                    .overflow_y_scrollbar()
                    .child(if console.lines.is_empty() {
                        div()
                            .text_color(p.ink_muted)
                            .child("Idle. Run any device, Treble, Samsung, or Build command to stream live output here.")
                            .into_any_element()
                    } else {
                        let start = console.lines.len().saturating_sub(1500);
                        v_flex()
                            .w_full()
                            .gap(px(1.0))
                            .children(console.lines[start..].iter().enumerate().map(
                                |(i, (is_err, line))| {
                                    let line_no = start + i + 1;
                                    h_flex()
                                        .w_full()
                                        .gap_2()
                                        .items_start()
                                        .child(
                                            div()
                                                .w(px(36.0))
                                                .flex_shrink_0()
                                                .text_color(p.ink_muted.opacity(0.5))
                                                .child(format!("{line_no:>4}")),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .text_color(if *is_err {
                                                    p.accent_red
                                                } else {
                                                    p.ink
                                                })
                                                .child(line.clone()),
                                        )
                                },
                            ))
                            .into_any_element()
                    }),
            )
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let active_dev = self.active_device();
        let tool_ready = self.paths.oneios_tool.is_compiled();
        let any_running = self.hub_console.status == RunStatus::Running
            || self.build_console.status == RunStatus::Running;
        let streaming_logs = self.live_log_cancel.is_some();

        let (conn_dot, conn_text, xnu_live) = match active_dev {
            Some(dev) => (
                self.platform_accent(dev.platform),
                format!(
                    "{} · {} · {}",
                    dev.platform.short_badge(),
                    dev.active_slot,
                    dev.connection.label()
                ),
                if dev.xnuhost_running {
                    Some(format!("xnuhost PID {}", dev.xnuhost_pids))
                } else {
                    None
                },
            ),
            None => (p.ink_muted, "Disconnected".to_string(), None),
        };

        StatusBar::new()
            .left(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        h_flex()
                            .gap(px(5.0))
                            .items_center()
                            .child(div().size(px(7.0)).rounded(px(999.0)).bg(conn_dot))
                            .child(div().text_color(p.ink_secondary).child(conn_text)),
                    )
                    .when_some(xnu_live, |row, pid_text| {
                        row.child(div().w(px(1.0)).h(px(10.0)).bg(p.border)).child(
                            h_flex()
                                .gap(px(4.0))
                                .items_center()
                                .child(div().size(px(6.0)).rounded(px(999.0)).bg(p.accent_green))
                                .child(
                                    div()
                                        .font_family("monospace")
                                        .text_color(p.accent_green)
                                        .child(pid_text),
                                ),
                        )
                    })
                    .when(streaming_logs, |row| {
                        row.child(div().w(px(1.0)).h(px(10.0)).bg(p.border)).child(
                            h_flex()
                                .id("sb-live-log-badge")
                                .gap(px(4.0))
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(3.0))
                                .bg(p.accent_green.opacity(0.14))
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_tab = WorkspaceTab::LogsExplorer;
                                    cx.notify();
                                }))
                                .child(div().size(px(6.0)).rounded(px(999.0)).bg(p.accent_green))
                                .child(
                                    div()
                                        .text_color(p.accent_green)
                                        .child(format!("LIVE ({})", self.log_entries.len())),
                                ),
                        )
                    }),
            )
            .right(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        h_flex()
                            .gap(px(4.0))
                            .items_center()
                            .child(div().size(px(6.0)).rounded(px(999.0)).bg(if tool_ready {
                                p.accent_green
                            } else {
                                p.accent_amber
                            }))
                            .child(div().text_color(p.ink_muted).child(if tool_ready {
                                "oneios-tool"
                            } else {
                                "oneios-tool (cargo)"
                            })),
                    )
                    .child(div().w(px(1.0)).h(px(10.0)).bg(p.border))
                    .child(
                        Button::new("sb-console-toggle")
                            .ghost()
                            .xsmall()
                            .icon(if self.show_terminal_drawer {
                                IconName::PanelBottom
                            } else {
                                IconName::PanelBottomOpen
                            })
                            .label(if any_running {
                                "Console ●"
                            } else {
                                "Console"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_terminal_drawer = !this.show_terminal_drawer;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("sb-theme-toggle")
                            .ghost()
                            .xsmall()
                            .icon(if self.dark_mode {
                                IconName::Sun
                            } else {
                                IconName::Moon
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_theme(window, cx);
                            })),
                    )
                    .child(
                        Button::new("sb-cmd-palette")
                            .ghost()
                            .xsmall()
                            .label("^K Commands")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_command_palette(window, cx);
                            })),
                    ),
            )
    }

    fn render_command_palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let query = self.palette_input.read(cx).value().to_string();
        let entries = Self::filtered_palette_entries(&query);

        div()
            .id("cmd-palette-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui_kit::black().opacity(if self.dark_mode { 0.55 } else { 0.25 }))
            .flex()
            .justify_center()
            .items_start()
            .pt(px(72.0))
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_command_palette(window, cx);
            }))
            .child(
                v_flex()
                    .id("cmd-palette-modal")
                    .w(px(540.0))
                    .max_h(px(460.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.rail)
                    .overflow_hidden()
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(IconName::Search)
                                    .size(px(14.0))
                                    .text_color(p.ink_muted),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.palette_input).small().appearance(false)),
                            )
                            .child(Kbd::label("Esc")),
                    )
                    .child(
                        div()
                            .id("cmd-palette-list")
                            .w_full()
                            .max_h(px(390.0))
                            .p_2()
                            .overflow_y_scrollbar()
                            .child(if entries.is_empty() {
                                div()
                                    .p_4()
                                    .text_xs()
                                    .text_color(p.ink_muted)
                                    .child("No matching commands.")
                                    .into_any_element()
                            } else {
                                v_flex()
                                    .w_full()
                                    .gap(px(2.0))
                                    .children(entries.into_iter().enumerate().map(|(i, item)| {
                                        let action = item.action.clone();
                                        h_flex()
                                            .id(("palette-row", i))
                                            .w_full()
                                            .px_2()
                                            .py(px(6.0))
                                            .rounded(px(4.0))
                                            .justify_between()
                                            .items_center()
                                            .gap_2()
                                            .cursor_pointer()
                                            .bg(if i == 0 {
                                                p.surface
                                            } else {
                                                gpui_kit::transparent_black()
                                            })
                                            .hover(|s| s.bg(p.surface_hover))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.execute_palette_action(
                                                    action.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                h_flex()
                                                    .gap_2()
                                                    .items_center()
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .w(px(72.0))
                                                            .flex_shrink_0()
                                                            .font_family("monospace")
                                                            .text_xs()
                                                            .text_color(p.ink_muted)
                                                            .child(item.category),
                                                    )
                                                    .child(
                                                        v_flex()
                                                            .overflow_hidden()
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(p.ink)
                                                                    .truncate()
                                                                    .child(item.title),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(p.ink_muted)
                                                                    .truncate()
                                                                    .child(item.subtitle),
                                                            ),
                                                    ),
                                            )
                                            .when_some(item.shortcut, |row, sc| {
                                                row.child(Kbd::label(sc))
                                            })
                                    }))
                                    .into_any_element()
                            }),
                    ),
            )
    }

    pub(super) fn render_compact_console_drawer(
        &self,
        id_prefix: &'static str,
        console: &ConsoleState,
        on_cancel: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        on_close: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        on_copy: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let status_color = match console.status {
            RunStatus::Idle => p.ink_muted,
            RunStatus::Running => p.accent_blue,
            RunStatus::Passed => p.accent_green,
            RunStatus::Failed(_) => p.accent_red,
            RunStatus::Cancelled => p.accent_amber,
        };
        let is_running = console.status == RunStatus::Running;
        let line_count = console.lines.len();

        v_flex()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(p.border)
            .bg(p.rail)
            .child(
                h_flex()
                    .w_full()
                    .h(px(30.0))
                    .px_3()
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(IconName::SquareTerminal)
                                    .size(px(13.0))
                                    .text_color(p.ink_muted),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .child(console.title.clone()),
                            )
                            .child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(3.0))
                                    .bg(status_color.opacity(0.15))
                                    .text_xs()
                                    .text_color(status_color)
                                    .child(console.status.label()),
                            )
                            .child(
                                div()
                                    .font_family("monospace")
                                    .text_xs()
                                    .text_color(p.ink_muted)
                                    .child(format!("{line_count}L")),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .when(is_running, |el| {
                                el.child(
                                    Button::new((id_prefix, 1usize))
                                        .danger()
                                        .xsmall()
                                        .icon(IconName::Square)
                                        .label("Stop")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_cancel(this, window, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new((id_prefix, 2usize))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Copy)
                                    .label("Copy")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_copy(this, window, cx);
                                    })),
                            )
                            .child(
                                Button::new((id_prefix, 3usize))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Close)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_close(this, window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id((id_prefix, 99usize))
                    .w_full()
                    .h(px(190.0))
                    .px_3()
                    .py_2()
                    .bg(p.terminal_bg)
                    .font_family("monospace")
                    .text_xs()
                    .overflow_y_scrollbar()
                    .child(if console.lines.is_empty() {
                        div()
                            .text_color(p.ink_muted)
                            .child("Running analyzer...")
                            .into_any_element()
                    } else {
                        v_flex()
                            .w_full()
                            .gap(px(1.0))
                            .children(console.lines.iter().map(|(is_err, line)| {
                                div()
                                    .text_color(if *is_err { p.accent_red } else { p.ink })
                                    .child(line.clone())
                            }))
                            .into_any_element()
                    }),
            )
    }
}

impl Render for OneiOSApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();

        v_flex()
            .id("oneios-root")
            .relative()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &SelectTab1, _, cx| {
                this.active_tab = WorkspaceTab::Dashboard;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab2, _, cx| {
                this.active_tab = WorkspaceTab::SamsungOneOs;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab3, _, cx| {
                this.active_tab = WorkspaceTab::TrebleAndroidOne;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab4, _, cx| {
                this.active_tab = WorkspaceTab::BuildStudio;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectTab5, _, cx| {
                this.active_tab = WorkspaceTab::LogsExplorer;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleCommandPalette, window, cx| {
                if this.show_command_palette {
                    this.close_command_palette(window, cx);
                } else {
                    this.open_command_palette(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CloseCommandPalette, window, cx| {
                this.close_command_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.sidebar_collapsed = !this.sidebar_collapsed;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleTerminalDrawer, _, cx| {
                this.show_terminal_drawer = !this.show_terminal_drawer;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &RefreshAll, _, cx| {
                this.refresh_devices(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTheme, window, cx| {
                this.toggle_theme(window, cx);
            }))
            .size_full()
            .bg(p.canvas)
            .text_color(p.ink)
            // 1. Sleek integrated OpenCode TitleBar
            .child(self.render_title_bar(cx))
            // 2. Main workspace body (Rail + Content + Global collapsible bottom Terminal Drawer)
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .child(self.render_sidebar(cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .when_some(self.toast.clone(), |el, (msg, is_err)| {
                                let tint = if is_err { p.accent_red } else { p.accent_green };
                                el.child(
                                    h_flex()
                                        .w_full()
                                        .h(px(28.0))
                                        .px_3()
                                        .bg(tint.opacity(0.10))
                                        .border_b_1()
                                        .border_color(tint.opacity(0.28))
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .items_center()
                                                .overflow_hidden()
                                                .child(
                                                    Icon::new(if is_err {
                                                        IconName::CircleAlert
                                                    } else {
                                                        IconName::CircleCheck
                                                    })
                                                    .size(px(13.0))
                                                    .text_color(tint),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(p.ink)
                                                        .truncate()
                                                        .child(SharedString::from(msg)),
                                                ),
                                        )
                                        .child(
                                            Button::new("dismiss-toast")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Close)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toast = None;
                                                    cx.notify();
                                                })),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .w_full()
                                    .overflow_hidden()
                                    .child(match self.active_tab {
                                        WorkspaceTab::Dashboard => {
                                            self.render_dashboard(window, cx).into_any_element()
                                        }
                                        WorkspaceTab::SamsungOneOs => {
                                            self.render_samsung_hub(window, cx).into_any_element()
                                        }
                                        WorkspaceTab::TrebleAndroidOne => {
                                            self.render_treble_hub(window, cx).into_any_element()
                                        }
                                        WorkspaceTab::BuildStudio => {
                                            self.render_build_studio(window, cx).into_any_element()
                                        }
                                        WorkspaceTab::LogsExplorer => {
                                            self.render_logs_explorer(window, cx).into_any_element()
                                        }
                                    }),
                            )
                            .when(self.show_terminal_drawer, |el| {
                                el.child(self.render_global_terminal_drawer(cx))
                            }),
                    ),
            )
            // 3. Bottom StatusBar
            .child(self.render_status_bar(cx))
            // 4. OpenCode Command Palette overlay (Ctrl+K / Cmd+K)
            .when(self.show_command_palette, |el| {
                el.child(self.render_command_palette(cx))
            })
    }
}
