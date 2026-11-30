use crate::commands;
use crate::device::DevicePlatform;
use crate::ui::{OneiOSApp, WorkspaceTab};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};

impl OneiOSApp {
    pub(super) fn render_dashboard(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();

        div()
            .id("dashboard-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(1160.0))
                    .p_5()
                    .gap_5()
                    // 1. Focused Hero Device Bar with accurate platform detection & context actions
                    .child(self.render_hero_device_bar(cx))
                    // 2. Clean 2-column Getting Started modes (Samsung/OneOS vs Treble/Android One)
                    .child(
                        v_flex()
                            .w_full()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink_muted)
                                    .child("WORKFLOW MODES"),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_3()
                                    .items_stretch()
                                    .child(self.render_samsung_mode_panel(cx))
                                    .child(self.render_treble_mode_panel(cx)),
                            ),
                    )
                    // 3. Compact Recent On-Phone & Local Logs strip
                    .child(self.render_recent_logs_strip(cx)),
            )
    }

    fn render_hero_device_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let active_dev = self.active_device().cloned();

        v_flex()
            .w_full()
            .rounded(px(4.0))
            .border_1()
            .border_color(p.border)
            .bg(p.rail)
            .overflow_hidden()
            .child(match active_dev {
                Some(dev) => {
                    let accent = self.platform_accent(dev.platform);
                    let xnu_remote = dev
                        .preferred_xnuhost_log()
                        .map(|f| f.remote_path.clone())
                        .unwrap_or_else(|| "/data/local/tmp/oneios/logs/xnuhost.log".to_string());
                    let xnu_remote_pull = xnu_remote.clone();
                    let log_count = dev.phone_logs.len();

                    v_flex()
                        .w_full()
                        .child(
                            h_flex()
                                .w_full()
                                .px_4()
                                .py_3()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .border_b_1()
                                .border_color(p.border_subtle)
                                .child(
                                    v_flex()
                                        .gap(px(4.0))
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .size(px(9.0))
                                                        .rounded(px(999.0))
                                                        .bg(accent),
                                                )
                                                .child(
                                                    div()
                                                        .text_base()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.ink)
                                                        .child(dev.display_name()),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(2.0))
                                                        .rounded(px(4.0))
                                                        .bg(accent.opacity(0.15))
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(accent)
                                                        .child(dev.platform.label()),
                                                )
                                                .when(dev.xnuhost_running, |row| {
                                                    row.child(
                                                        div()
                                                            .px(px(6.0))
                                                            .py(px(2.0))
                                                            .rounded(px(4.0))
                                                            .bg(p.accent_green.opacity(0.15))
                                                            .font_family("monospace")
                                                            .text_xs()
                                                            .text_color(p.accent_green)
                                                            .child(format!(
                                                                "xnuhost PID {}",
                                                                dev.xnuhost_pids
                                                            )),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.ink_secondary)
                                                .child(dev.runtime_summary()),
                                        ),
                                )
                                .child(
                                    Button::new("hero-rescan")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::RefreshCw)
                                        .loading(self.scanning_devices)
                                        .label("Rescan")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_devices(cx);
                                        })),
                                ),
                        )
                        // Metadata key-value inline bar
                        .child(
                            h_flex()
                                .w_full()
                                .px_4()
                                .py_2()
                                .gap_5()
                                .flex_wrap()
                                .border_b_1()
                                .border_color(p.border_subtle)
                                .bg(p.canvas)
                                .text_xs()
                                .child(self.meta_kv("SERIAL", &dev.serial, true))
                                .child(self.meta_kv(
                                    "SOC",
                                    if dev.soc.is_empty() { "unknown" } else { &dev.soc },
                                    true,
                                ))
                                .child(self.meta_kv("SLOT", &dev.active_slot, true))
                                .child(self.meta_kv("ROOT", &dev.root_status, false))
                                .child(self.meta_kv(
                                    "PHONE LOGS",
                                    &format!("{log_count} discovered"),
                                    false,
                                )),
                        )
                        // Context-aware primary actions row
                        .child(
                            h_flex()
                                .w_full()
                                .px_4()
                                .py(px(10.0))
                                .gap_2()
                                .flex_wrap()
                                .items_center()
                                .bg(p.rail)
                                .children(match dev.platform {
                                    DevicePlatform::TrebleBoot => vec![
                                        Button::new("hero-tb-follow")
                                            .primary()
                                            .xsmall()
                                            .icon(IconName::Play)
                                            .label("Follow Live xnuhost.log")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.active_tab = WorkspaceTab::LogsExplorer;
                                                this.start_live_log_path(xnu_remote.clone(), cx);
                                            }))
                                            .into_any_element(),
                                        Button::new("hero-tb-pull")
                                            .secondary()
                                            .xsmall()
                                            .icon(IconName::ArrowDown)
                                            .label("Pull & Analyze Live Log")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.pull_remote_phone_log(
                                                    xnu_remote_pull.clone(),
                                                    cx,
                                                );
                                            }))
                                            .into_any_element(),
                                        Button::new("hero-tb-telemetry")
                                            .secondary()
                                            .xsmall()
                                            .icon(IconName::Inspector)
                                            .label("Treble Telemetry")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let serial = this.selected_serial_opt();
                                                let spec = commands::treble_live_telemetry(
                                                    &this.paths,
                                                    serial.as_deref(),
                                                );
                                                this.run_hub_command(spec, cx);
                                            }))
                                            .into_any_element(),
                                        Button::new("hero-tb-hub")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Cpu)
                                            .label("Open Treble Hub")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_tab = WorkspaceTab::TrebleAndroidOne;
                                                cx.notify();
                                            }))
                                            .into_any_element(),
                                    ],
                                    DevicePlatform::SamsungOneOs => vec![
                                        Button::new("hero-sam-switch")
                                            .primary()
                                            .xsmall()
                                            .icon(IconName::Play)
                                            .label("Switch to iOS")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let serial = this.selected_serial_opt();
                                                let spec = commands::phone_switch(
                                                    &this.paths,
                                                    serial.as_deref(),
                                                    None,
                                                );
                                                this.run_hub_command(spec, cx);
                                            }))
                                            .into_any_element(),
                                        Button::new("hero-sam-return")
                                            .warning()
                                            .xsmall()
                                            .icon(IconName::ArrowLeft)
                                            .label("Return to One UI")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let serial = this.selected_serial_opt();
                                                let spec = commands::phone_return(
                                                    &this.paths,
                                                    serial.as_deref(),
                                                );
                                                this.run_hub_command(spec, cx);
                                            }))
                                            .into_any_element(),
                                        Button::new("hero-sam-follow")
                                            .secondary()
                                            .xsmall()
                                            .icon(IconName::SquareTerminal)
                                            .label("Follow Live xnuhost.log")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_tab = WorkspaceTab::LogsExplorer;
                                                this.live_log_file_kind = "xnuhost".to_string();
                                                this.start_live_log_stream(cx);
                                            }))
                                            .into_any_element(),
                                        Button::new("hero-sam-hub")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Frame)
                                            .label("Open Samsung Hub")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_tab = WorkspaceTab::SamsungOneOs;
                                                cx.notify();
                                            }))
                                            .into_any_element(),
                                    ],
                                    DevicePlatform::AndroidOneTreble
                                    | DevicePlatform::GenericAndroid => vec![
                                        Button::new("hero-tr-probe")
                                            .primary()
                                            .xsmall()
                                            .icon(IconName::Inspector)
                                            .label("Run Hardware Probe")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let serial = this.selected_serial_opt();
                                                let out = this
                                                    .treble_hw_out_input
                                                    .read(cx)
                                                    .value()
                                                    .to_string();
                                                match commands::phone_hw_probe(
                                                    &this.paths,
                                                    serial.as_deref(),
                                                    &out,
                                                ) {
                                                    Ok(spec) => this.run_hub_command(spec, cx),
                                                    Err(e) => this.set_toast(e, true, cx),
                                                }
                                            }))
                                            .into_any_element(),
                                        Button::new("hero-tr-follow")
                                            .secondary()
                                            .xsmall()
                                            .icon(IconName::SquareTerminal)
                                            .label("Follow Live xnuhost.log")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_tab = WorkspaceTab::LogsExplorer;
                                                this.live_log_file_kind = "xnuhost".to_string();
                                                this.start_live_log_stream(cx);
                                            }))
                                            .into_any_element(),
                                        Button::new("hero-tr-hub")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Cpu)
                                            .label("Open Treble Hub")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_tab = WorkspaceTab::TrebleAndroidOne;
                                                cx.notify();
                                            }))
                                            .into_any_element(),
                                    ],
                                    DevicePlatform::Fastboot => vec![
                                        Button::new("hero-fb-hub")
                                            .primary()
                                            .xsmall()
                                            .icon(IconName::Cpu)
                                            .label("Open Treble Hub")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_tab = WorkspaceTab::TrebleAndroidOne;
                                                cx.notify();
                                            }))
                                            .into_any_element(),
                                    ],
                                }),
                        )
                        .into_any_element()
                }
                None => h_flex()
                    .w_full()
                    .px_4()
                    .py_4()
                    .justify_between()
                    .items_center()
                    .gap_4()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child("No ADB or Fastboot device connected"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.ink_muted)
                                    .child("Plug in a Samsung Galaxy (OneOS) or Project Treble / Android One device over USB. Local builds and saved session logs remain available offline."),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                Button::new("hero-empty-logs")
                                    .secondary()
                                    .xsmall()
                                    .icon(IconName::SquareTerminal)
                                    .label("Browse Logs")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_tab = WorkspaceTab::LogsExplorer;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("hero-empty-scan")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::RefreshCw)
                                    .loading(self.scanning_devices)
                                    .label("Scan Devices")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_devices(cx);
                                    })),
                            ),
                    )
                    .into_any_element(),
            })
    }

    fn meta_kv(&self, key: &str, val: &str, mono: bool) -> impl IntoElement {
        let p = self.palette();
        h_flex()
            .gap(px(5.0))
            .items_center()
            .child(div().text_color(p.ink_muted).child(key.to_string()))
            .child(
                div()
                    .when(mono, |el| el.font_family("monospace"))
                    .text_color(p.ink)
                    .child(val.to_string()),
            )
    }

    fn render_samsung_mode_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        v_flex()
            .flex_1()
            .p_4()
            .gap_3()
            .rounded(px(4.0))
            .border_1()
            .border_color(p.border)
            .bg(p.rail)
            .justify_between()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        Icon::new(IconName::Frame)
                                            .size(px(14.0))
                                            .text_color(p.accent_blue),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.ink)
                                            .child("Samsung / OneOS"),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(3.0))
                                    .bg(p.accent_blue.opacity(0.14))
                                    .text_xs()
                                    .text_color(p.accent_blue)
                                    .child("S24 Ultra · One UI"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink_secondary)
                            .child("Side-by-side iOS 27 on rooted One UI via the OneOS app and KernelSU. Side keys and return to One UI stay untouched."),
                    )
                    .child(
                        v_flex()
                            .gap(px(3.0))
                            .pt_1()
                            .text_xs()
                            .text_color(p.ink_muted)
                            .child("1. Install/update OneOS APK & stage switch scripts")
                            .child("2. Stage runtime & kernel manifest, verify checksums")
                            .child("3. Edit mutable xnuhost.conf and switch to iOS"),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("qs-open-samsung")
                            .secondary()
                            .xsmall()
                            .label("Open Samsung Hub")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_tab = WorkspaceTab::SamsungOneOs;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("qs-samsung-status")
                            .ghost()
                            .xsmall()
                            .label("Phone Status")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let spec = commands::phone_status(&this.paths, serial.as_deref());
                                this.run_hub_command(spec, cx);
                            })),
                    ),
            )
    }

    fn render_treble_mode_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        v_flex()
            .flex_1()
            .p_4()
            .gap_3()
            .rounded(px(4.0))
            .border_1()
            .border_color(p.border)
            .bg(p.rail)
            .justify_between()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        Icon::new(IconName::Cpu)
                                            .size(px(14.0))
                                            .text_color(p.accent_green),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.ink)
                                            .child("Project Treble / Android One"),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(3.0))
                                    .bg(p.accent_green.opacity(0.14))
                                    .text_xs()
                                    .text_color(p.accent_green)
                                    .child("Mi A3 · Slot _b GSI"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink_secondary)
                            .child("Zero-Android slot _b GSI and standalone KMS launcher with non-PAC ARMv8.0–8.2 lowering. Slot _a Android stays untouched."),
                    )
                    .child(
                        v_flex()
                            .gap(px(3.0))
                            .pt_1()
                            .text_xs()
                            .text_color(p.ink_muted)
                            .child("1. Run hardware probe (phone hw + bridgectl treble)")
                            .child("2. Generate & stage a64-patch-table.bin")
                            .child("3. Launch standalone or manage slot _b GSI"),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("qs-open-treble")
                            .secondary()
                            .xsmall()
                            .label("Open Treble Hub")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_tab = WorkspaceTab::TrebleAndroidOne;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("qs-treble-telemetry")
                            .ghost()
                            .xsmall()
                            .label("Live Telemetry")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let spec =
                                    commands::treble_live_telemetry(&this.paths, serial.as_deref());
                                this.run_hub_command(spec, cx);
                            })),
                    ),
            )
    }

    fn render_recent_logs_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let phone_logs = self
            .active_device()
            .map(|d| d.phone_logs.clone())
            .unwrap_or_default();
        let local_logs: Vec<_> = self.session_logs.iter().take(6).cloned().collect();

        v_flex()
            .w_full()
            .rounded(px(4.0))
            .border_1()
            .border_color(p.border)
            .bg(p.rail)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink_muted)
                            .child(format!(
                                "LOGS · {} ON PHONE · {} SAVED LOCALLY",
                                phone_logs.len(),
                                self.session_logs.len()
                            )),
                    )
                    .child(
                        Button::new("dash-open-logs")
                            .ghost()
                            .xsmall()
                            .label("Open Logs Workbench ->")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_tab = WorkspaceTab::LogsExplorer;
                                cx.notify();
                            })),
                    ),
            )
            // On-phone live logs rows
            .when(!phone_logs.is_empty(), |el| {
                el.child(
                    v_flex()
                        .w_full()
                        .border_b_1()
                        .border_color(p.border_subtle)
                        .children(phone_logs.into_iter().take(4).enumerate().map(|(i, pf)| {
                            let follow_path = pf.remote_path.clone();
                            let pull_path = pf.remote_path.clone();
                            let size_str = pf.human_size();
                            h_flex()
                                .id(("dash-phone-log", i))
                                .w_full()
                                .px_4()
                                .py(px(6.0))
                                .justify_between()
                                .items_center()
                                .border_b_1()
                                .border_color(p.border_subtle.opacity(0.5))
                                .hover(|s| s.bg(p.surface_hover))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(3.0))
                                                .bg(p.accent_green.opacity(0.14))
                                                .font_family("monospace")
                                                .text_xs()
                                                .text_color(p.accent_green)
                                                .child(format!("phone:{}/", pf.source_dir)),
                                        )
                                        .child(
                                            div()
                                                .font_family("monospace")
                                                .text_xs()
                                                .text_color(p.ink)
                                                .child(pf.name),
                                        )
                                        .child(
                                            div()
                                                .font_family("monospace")
                                                .text_xs()
                                                .text_color(p.ink_muted)
                                                .child(size_str),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .child(
                                            Button::new(("dash-pl-follow", i))
                                                .secondary()
                                                .xsmall()
                                                .icon(IconName::Play)
                                                .label("Follow")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.active_tab = WorkspaceTab::LogsExplorer;
                                                    this.start_live_log_path(
                                                        follow_path.clone(),
                                                        cx,
                                                    );
                                                })),
                                        )
                                        .child(
                                            Button::new(("dash-pl-pull", i))
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::ArrowDown)
                                                .label("Pull")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.pull_remote_phone_log(
                                                        pull_path.clone(),
                                                        cx,
                                                    );
                                                })),
                                        ),
                                )
                        })),
                )
            })
            // Saved local logs strip
            .child(if local_logs.is_empty() {
                div()
                    .px_4()
                    .py_3()
                    .text_xs()
                    .text_color(p.ink_muted)
                    .child("No saved local logs in out/session-logs/ or out/logs/ yet.")
                    .into_any_element()
            } else {
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .flex_wrap()
                    .gap_2()
                    .bg(p.canvas)
                    .children(local_logs.into_iter().enumerate().map(|(i, log)| {
                        let full = log.full_path.clone();
                        Button::new(("dash-local-log", i))
                            .secondary()
                            .xsmall()
                            .icon(IconName::FileText)
                            .label(format!("{}/{} ({})", log.group, log.name, log.human_size()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_tab = WorkspaceTab::LogsExplorer;
                                this.open_log_file(full.clone(), cx);
                            }))
                    }))
                    .into_any_element()
            })
    }
}
