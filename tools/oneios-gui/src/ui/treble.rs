use crate::commands;
use crate::device::DevicePlatform;
use crate::ui::{OneiOSApp, WorkspaceTab};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px,
};

impl OneiOSApp {
    pub(super) fn render_treble_hub(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("treble-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(1160.0))
                    .p_5()
                    .gap_4()
                    // 1. Live Treble Boot Telemetry Bar
                    .child(self.render_treble_live_bar(cx))
                    // 2. Compact 1-line Safety Contract note (not a screaming alert box)
                    .child(self.render_treble_safety_note())
                    // 3. Clean 2x2 structured pipeline
                    .child(
                        h_flex()
                            .w_full()
                            .gap_3()
                            .items_stretch()
                            .child(self.render_treble_hw_panel(cx))
                            .child(self.render_treble_a64_panel(cx)),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_3()
                            .items_stretch()
                            .child(self.render_treble_standalone_panel(cx))
                            .child(self.render_treble_gsi_panel(cx)),
                    ),
            )
    }

    fn render_treble_live_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let dev = self.active_device().cloned();
        let is_treble_boot = dev
            .as_ref()
            .map(|d| d.platform == DevicePlatform::TrebleBoot)
            .unwrap_or(false);
        let xnu_live = dev.as_ref().map(|d| d.xnuhost_running).unwrap_or(false);
        let status_dot = if is_treble_boot && xnu_live {
            p.accent_green
        } else if is_treble_boot {
            p.accent_amber
        } else {
            p.ink_muted
        };
        let summary_line = match &dev {
            Some(d) if d.platform == DevicePlatform::TrebleBoot => format!(
                "{} · Slot {} · {} · {} phone log(s)",
                d.display_name(),
                d.active_slot,
                if d.xnuhost_running {
                    format!("xnuhost PID {}", d.xnuhost_pids)
                } else {
                    "xnuhost idle".to_string()
                },
                d.phone_logs.len()
            ),
            Some(d) => format!(
                "{} ({}) · Slot {} · {}",
                d.display_name(),
                d.platform.short_badge(),
                d.active_slot,
                d.root_status
            ),
            None => "No Treble device connected · offline a64 / export tools remain available"
                .to_string(),
        };
        let xnu_remote = dev
            .as_ref()
            .and_then(|d| d.preferred_xnuhost_log())
            .map(|f| f.remote_path.clone())
            .unwrap_or_else(|| "/data/local/tmp/oneios/logs/xnuhost.log".to_string());
        let xnu_remote_pull = xnu_remote.clone();

        h_flex()
            .w_full()
            .px_4()
            .py_3()
            .rounded(px(4.0))
            .border_1()
            .border_color(if is_treble_boot && xnu_live {
                p.accent_green.opacity(0.45)
            } else {
                p.border
            })
            .bg(p.rail)
            .justify_between()
            .items_center()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .overflow_hidden()
                    .child(div().size(px(8.0)).flex_shrink_0().rounded(px(999.0)).bg(status_dot))
                    .child(
                        v_flex()
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(if is_treble_boot {
                                        "TREBLE BOOT LIVE"
                                    } else {
                                        "TREBLE HOST STATUS"
                                    }),
                            )
                            .child(
                                div()
                                    .font_family("monospace")
                                    .text_xs()
                                    .text_color(p.ink_secondary)
                                    .truncate()
                                    .child(summary_line),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_shrink_0()
                    .child(
                        Button::new("tr-live-telemetry")
                            .secondary()
                            .xsmall()
                            .icon(IconName::Inspector)
                            .label("Live Telemetry")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let spec =
                                    commands::treble_live_telemetry(&this.paths, serial.as_deref());
                                this.run_hub_command(spec, cx);
                            })),
                    )
                    .child(
                        Button::new("tr-follow-xnuhost")
                            .primary()
                            .xsmall()
                            .icon(IconName::Play)
                            .label("Follow Live xnuhost.log")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_tab = WorkspaceTab::LogsExplorer;
                                this.start_live_log_path(xnu_remote.clone(), cx);
                            })),
                    )
                    .child(
                        Button::new("tr-pull-xnuhost")
                            .ghost()
                            .xsmall()
                            .icon(IconName::ArrowDown)
                            .label("Pull Log")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pull_remote_phone_log(xnu_remote_pull.clone(), cx);
                            })),
                    ),
            )
    }

    fn render_treble_safety_note(&self) -> impl IntoElement {
        let p = self.palette();
        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .rounded(px(4.0))
            .border_1()
            .border_color(p.border_subtle)
            .border_l_2()
            .bg(p.surface)
            .gap_2()
            .items_center()
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size(px(13.0))
                    .text_color(p.accent_amber),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(p.ink_secondary)
                    .child("Safety contract: slot _a Android is never modified; install-slot-b checks ro.boot.slot_suffix == _a and vbmeta_a AVB disabled flags; --reboot stays off unless enabled."),
            )
    }

    fn render_treble_hw_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        v_flex()
            .flex_1()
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
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .font_family("monospace")
                            .text_xs()
                            .text_color(p.accent_green)
                            .child("01"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("HARDWARE PROBE"),
                    ),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .bg(p.canvas)
                    .flex_1()
                    .justify_between()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.ink_secondary)
                                    .child("Inspect device tree, CPU PAC/LSE features, /dev/dri/card0 DRM/KMS, backlight, and Treble vendor HALs."),
                            )
                            .child(Input::new(&self.treble_hw_out_input).small()),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1()
                            .child(
                                Button::new("treble-phone-hw")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Cpu)
                                    .label("phone hw")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let out =
                                            this.treble_hw_out_input.read(cx).value().to_string();
                                        match commands::phone_hw_probe(
                                            &this.paths,
                                            serial.as_deref(),
                                            &out,
                                        ) {
                                            Ok(spec) => this.run_hub_command(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    })),
                            )
                            .child(
                                Button::new("treble-bridgectl")
                                    .secondary()
                                    .xsmall()
                                    .label("bridgectl treble")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let spec = commands::bridgectl_treble_probe(
                                            &this.paths,
                                            serial.as_deref(),
                                        );
                                        this.run_hub_command(spec, cx);
                                    })),
                            )
                            .child(
                                Button::new("treble-a64-selftest")
                                    .secondary()
                                    .xsmall()
                                    .label("a64 selftest")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let spec = commands::a64_selftest(&this.paths);
                                        this.run_hub_command(spec, cx);
                                    })),
                            ),
                    ),
            )
    }

    fn render_treble_a64_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        v_flex()
            .flex_1()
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
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .font_family("monospace")
                            .text_xs()
                            .text_color(p.accent_purple)
                            .child("02"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("NON-PAC A64 TABLE"),
                    ),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .bg(p.canvas)
                    .flex_1()
                    .justify_between()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.ink_secondary)
                                    .child("Generate A64T v1 sidecar table for ARMv8.0–8.2 CPUs (e.g. Mi A3) without mutating inputs, then push to config/."),
                            )
                            .child(Input::new(&self.treble_cache_input).small())
                            .child(Input::new(&self.treble_table_out_input).small()),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1()
                            .child(
                                Button::new("treble-gen-a64")
                                    .primary()
                                    .xsmall()
                                    .label("Generate Table")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let cache =
                                            this.treble_cache_input.read(cx).value().to_string();
                                        let out = this
                                            .treble_table_out_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        match commands::a64_lower_runtime_table(
                                            &this.paths,
                                            &cache,
                                            &out,
                                        ) {
                                            Ok(spec) => this.run_hub_command(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    })),
                            )
                            .child(
                                Button::new("treble-push-a64")
                                    .secondary()
                                    .xsmall()
                                    .label("Stage to Phone")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let out = this
                                            .treble_table_out_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        match commands::stage_a64_table(
                                            &this.paths,
                                            serial.as_deref(),
                                            &out,
                                        ) {
                                            Ok(spec) => this.run_hub_command(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    })),
                            ),
                    ),
            )
    }

    fn render_treble_standalone_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        v_flex()
            .flex_1()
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
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .font_family("monospace")
                            .text_xs()
                            .text_color(p.accent_blue)
                            .child("03"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("STANDALONE LAUNCHER"),
                    ),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .bg(p.canvas)
                    .flex_1()
                    .justify_between()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.ink_secondary)
                                    .child("Stops Android & HWC so iOS scans out directly to /dev/dri/card0 via treble-standalone.sh. Stop restores Android."),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .child(Input::new(&self.treble_cpus_input).small()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .child(Input::new(&self.treble_ram_input).small()),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1()
                            .child(
                                Button::new("treble-standalone-status")
                                    .secondary()
                                    .xsmall()
                                    .label("status")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        match commands::treble_standalone(
                                            &this.paths,
                                            serial.as_deref(),
                                            "status",
                                            None,
                                            None,
                                            None,
                                        ) {
                                            Ok(spec) => this.run_hub_command(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    })),
                            )
                            .child(
                                Button::new("treble-standalone-start")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("start")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let cpus =
                                            this.treble_cpus_input.read(cx).value().to_string();
                                        let ram =
                                            this.treble_ram_input.read(cx).value().to_string();
                                        match commands::treble_standalone(
                                            &this.paths,
                                            serial.as_deref(),
                                            "start",
                                            Some(&cpus),
                                            Some(&ram),
                                            None,
                                        ) {
                                            Ok(spec) => this.run_hub_command(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    })),
                            )
                            .child(
                                Button::new("treble-standalone-stop")
                                    .warning()
                                    .xsmall()
                                    .icon(IconName::Square)
                                    .label("stop & restore")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        match commands::treble_standalone(
                                            &this.paths,
                                            serial.as_deref(),
                                            "stop",
                                            None,
                                            None,
                                            None,
                                        ) {
                                            Ok(spec) => this.run_hub_command(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    })),
                            ),
                    ),
            )
    }

    fn render_treble_gsi_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let armed = self.treble_gsi_armed;

        v_flex()
            .flex_1()
            .rounded(px(4.0))
            .border_1()
            .border_color(if armed { p.accent_amber } else { p.border })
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
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .font_family("monospace")
                                    .text_xs()
                                    .text_color(p.accent_amber)
                                    .child("04"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child("SLOT _b GSI MANAGER (build-gsi.sh)"),
                            ),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(3.0))
                            .bg(if armed {
                                p.accent_amber.opacity(0.18)
                            } else {
                                p.surface
                            })
                            .text_xs()
                            .text_color(if armed { p.accent_amber } else { p.ink_muted })
                            .child(if armed { "Armed" } else { "Locked" }),
                    ),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .bg(p.canvas)
                    .flex_1()
                    .justify_between()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                h_flex()
                                    .w_full()
                                    .justify_between()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Switch::new("gsi-arm-switch")
                                            .checked(self.treble_gsi_armed)
                                            .label("Arm slot _b writes")
                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                this.treble_gsi_armed = *checked;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Switch::new("gsi-reboot-switch")
                                            .checked(self.treble_gsi_reboot)
                                            .label("--reboot")
                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                this.treble_gsi_reboot = *checked;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_1()
                                    .child(
                                        Button::new("gsi-install-b")
                                            .warning()
                                            .xsmall()
                                            .disabled(!armed)
                                            .label("install-slot-b")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let serial = this.selected_serial_opt();
                                                match commands::treble_gsi(
                                                    &this.paths,
                                                    serial.as_deref(),
                                                    "install-slot-b",
                                                    this.treble_gsi_reboot,
                                                    None,
                                                ) {
                                                    Ok(spec) => this.run_hub_command(spec, cx),
                                                    Err(e) => this.set_toast(e, true, cx),
                                                }
                                            })),
                                    )
                                    .child(
                                        Button::new("gsi-switch-ios")
                                            .primary()
                                            .xsmall()
                                            .disabled(!armed)
                                            .label("switch-ios")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let serial = this.selected_serial_opt();
                                                match commands::treble_gsi(
                                                    &this.paths,
                                                    serial.as_deref(),
                                                    "switch-ios",
                                                    this.treble_gsi_reboot,
                                                    None,
                                                ) {
                                                    Ok(spec) => this.run_hub_command(spec, cx),
                                                    Err(e) => this.set_toast(e, true, cx),
                                                }
                                            })),
                                    )
                                    .child(
                                        Button::new("gsi-switch-android")
                                            .secondary()
                                            .xsmall()
                                            .disabled(!armed)
                                            .label("switch-android")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let serial = this.selected_serial_opt();
                                                match commands::treble_gsi(
                                                    &this.paths,
                                                    serial.as_deref(),
                                                    "switch-android",
                                                    this.treble_gsi_reboot,
                                                    None,
                                                ) {
                                                    Ok(spec) => this.run_hub_command(spec, cx),
                                                    Err(e) => this.set_toast(e, true, cx),
                                                }
                                            })),
                                    )
                                    .child(
                                        Button::new("gsi-mark-good")
                                            .success()
                                            .xsmall()
                                            .disabled(!armed)
                                            .label("mark-good")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let serial = this.selected_serial_opt();
                                                match commands::treble_gsi(
                                                    &this.paths,
                                                    serial.as_deref(),
                                                    "mark-good",
                                                    false,
                                                    None,
                                                ) {
                                                    Ok(spec) => this.run_hub_command(spec, cx),
                                                    Err(e) => this.set_toast(e, true, cx),
                                                }
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.treble_export_img_input).small()),
                            )
                            .child(
                                Button::new("gsi-export-img")
                                    .secondary()
                                    .xsmall()
                                    .label("export-img")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let out = this
                                            .treble_export_img_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        match commands::treble_gsi(
                                            &this.paths,
                                            serial.as_deref(),
                                            "export-img",
                                            false,
                                            Some(&out),
                                        ) {
                                            Ok(spec) => this.run_hub_command(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    })),
                            ),
                    ),
            )
    }
}
