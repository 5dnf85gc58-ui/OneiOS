use crate::commands;
use crate::ui::OneiOSApp;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};

impl OneiOSApp {
    pub(super) fn render_samsung_hub(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("samsung-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(1160.0))
                    .p_5()
                    .gap_4()
                    .child(self.render_samsung_session_section(cx))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_3()
                            .items_stretch()
                            .child(self.render_samsung_app_section(cx))
                            .child(self.render_samsung_staging_section(cx)),
                    )
                    .child(self.render_samsung_conf_table(cx)),
            )
    }

    fn render_samsung_session_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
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
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(IconName::Play)
                                    .size(px(13.0))
                                    .text_color(p.accent_blue),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child("SESSION CONTROL"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink_muted)
                            .child("Safe side-by-side One UI switching via oneios-tool phone"),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .bg(p.canvas)
                    .child(
                        div()
                            .w(px(230.0))
                            .child(Input::new(&self.samsung_version_code_input).small()),
                    )
                    .child(
                        Button::new("sam-switch")
                            .primary()
                            .xsmall()
                            .icon(IconName::Play)
                            .label("Switch to iOS")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let vc =
                                    this.samsung_version_code_input.read(cx).value().to_string();
                                let vc_opt = if vc.trim().is_empty() {
                                    None
                                } else {
                                    Some(vc.as_str())
                                };
                                let spec =
                                    commands::phone_switch(&this.paths, serial.as_deref(), vc_opt);
                                this.run_hub_command(spec, cx);
                            })),
                    )
                    .child(
                        Button::new("sam-return")
                            .warning()
                            .xsmall()
                            .icon(IconName::ArrowLeft)
                            .label("Return to One UI")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let spec = commands::phone_return(&this.paths, serial.as_deref());
                                this.run_hub_command(spec, cx);
                            })),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("sam-status")
                            .secondary()
                            .xsmall()
                            .icon(IconName::Info)
                            .label("Status")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let spec = commands::phone_status(&this.paths, serial.as_deref());
                                this.run_hub_command(spec, cx);
                            })),
                    )
                    .child(
                        Button::new("sam-sums")
                            .secondary()
                            .xsmall()
                            .icon(IconName::Check)
                            .label("Checksums (sums)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let spec = commands::phone_sums(&this.paths, serial.as_deref());
                                this.run_hub_command(spec, cx);
                            })),
                    )
                    .child(
                        Button::new("sam-img-check")
                            .secondary()
                            .xsmall()
                            .icon(IconName::CircleCheck)
                            .label("Verify Image")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let spec =
                                    commands::phone_image_check(&this.paths, serial.as_deref());
                                this.run_hub_command(spec, cx);
                            })),
                    )
                    .child(
                        Button::new("sam-disp-restart")
                            .secondary()
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .label("Display Restart")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let spec =
                                    commands::phone_display_restart(&this.paths, serial.as_deref());
                                this.run_hub_command(spec, cx);
                            })),
                    )
                    .child(
                        Button::new("sam-pull-log")
                            .secondary()
                            .xsmall()
                            .icon(IconName::ArrowDown)
                            .label("Pull iOS Unified Log")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                match commands::phone_pull_log(
                                    &this.paths,
                                    serial.as_deref(),
                                    "out/pulled-ioslog",
                                ) {
                                    Ok(spec) => this.run_hub_command(spec, cx),
                                    Err(e) => this.set_toast(e, true, cx),
                                }
                            })),
                    ),
            )
    }

    fn render_samsung_app_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
                        Icon::new(IconName::Frame)
                            .size(px(13.0))
                            .text_color(p.ink_muted),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("ONEOS APP (oneios-tool app)"),
                    ),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .bg(p.canvas)
                    .flex_1()
                    .child(Input::new(&self.samsung_app_apk_input).small())
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1()
                            .child(
                                Button::new("app-install")
                                    .primary()
                                    .xsmall()
                                    .label("Install / Update APK")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let apk =
                                            this.samsung_app_apk_input.read(cx).value().to_string();
                                        let extra = if apk.trim().is_empty() {
                                            None
                                        } else {
                                            Some(apk.as_str())
                                        };
                                        let spec = commands::app_cmd(
                                            &this.paths,
                                            serial.as_deref(),
                                            "install",
                                            extra,
                                        );
                                        this.run_hub_command(spec, cx);
                                    })),
                            )
                            .child(
                                Button::new("app-stage-scripts")
                                    .secondary()
                                    .xsmall()
                                    .label("stage-scripts")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let spec = commands::app_cmd(
                                            &this.paths,
                                            serial.as_deref(),
                                            "stage-scripts",
                                            None,
                                        );
                                        this.run_hub_command(spec, cx);
                                    })),
                            )
                            .child(
                                Button::new("app-version")
                                    .secondary()
                                    .xsmall()
                                    .label("version")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let spec = commands::app_cmd(
                                            &this.paths,
                                            serial.as_deref(),
                                            "version",
                                            None,
                                        );
                                        this.run_hub_command(spec, cx);
                                    })),
                            )
                            .child(
                                Button::new("app-doctor")
                                    .secondary()
                                    .xsmall()
                                    .label("doctor")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let spec = commands::app_cmd(
                                            &this.paths,
                                            serial.as_deref(),
                                            "doctor",
                                            None,
                                        );
                                        this.run_hub_command(spec, cx);
                                    })),
                            ),
                    ),
            )
    }

    fn render_samsung_staging_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
                        Icon::new(IconName::HardDrive)
                            .size(px(13.0))
                            .text_color(p.ink_muted),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("RUNTIME & IMAGE STAGING"),
                    ),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .bg(p.canvas)
                    .flex_1()
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.samsung_stage_runtime_input).small()),
                            )
                            .child(
                                Button::new("stage-runtime")
                                    .secondary()
                                    .xsmall()
                                    .label("runtime")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let dir = this
                                            .samsung_stage_runtime_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        match commands::phone_stage(
                                            &this.paths,
                                            serial.as_deref(),
                                            "runtime",
                                            &dir,
                                        ) {
                                            Ok(spec) => this.run_hub_command(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    })),
                            )
                            .child(
                                Button::new("stage-runtime-asis")
                                    .primary()
                                    .xsmall()
                                    .label("runtime-asis")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let dir = this
                                            .samsung_stage_runtime_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        match commands::phone_stage(
                                            &this.paths,
                                            serial.as_deref(),
                                            "runtime-asis",
                                            &dir,
                                        ) {
                                            Ok(spec) => this.run_hub_command(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.samsung_stage_manifest_input).small()),
                            )
                            .child(
                                Button::new("stage-manifest")
                                    .primary()
                                    .xsmall()
                                    .label("manifest --stage")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let dir = this
                                            .samsung_stage_manifest_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        match commands::phone_manifest_stage(
                                            &this.paths,
                                            serial.as_deref(),
                                            &dir,
                                        ) {
                                            Ok(spec) => this.run_hub_command(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    })),
                            ),
                    ),
            )
    }

    fn render_samsung_conf_table(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let filter_q = self
            .conf_filter_input
            .read(cx)
            .value()
            .to_string()
            .trim()
            .to_ascii_lowercase();

        let curated_order = [
            "session-mode",
            "wifi",
            "bluetooth",
            "haptics",
            "pen",
            "non-pac-emu",
            "ram-fit-terms",
            "timer-coalesce",
        ];

        let mut visible_switches: Vec<_> = if filter_q.is_empty() {
            curated_order
                .iter()
                .filter_map(|name| self.switch_catalog.iter().find(|s| s.name == *name))
                .cloned()
                .collect()
        } else {
            self.switch_catalog
                .iter()
                .filter(|s| {
                    s.name.to_ascii_lowercase().contains(&filter_q)
                        || s.help.to_ascii_lowercase().contains(&filter_q)
                })
                .take(24)
                .cloned()
                .collect()
        };
        if visible_switches.is_empty() && filter_q.is_empty() {
            visible_switches = self.switch_catalog.iter().take(12).cloned().collect();
        }

        v_flex()
            .w_full()
            .rounded(px(4.0))
            .border_1()
            .border_color(p.border)
            .bg(p.rail)
            .overflow_hidden()
            // Section Header
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(IconName::Settings2)
                                    .size(px(13.0))
                                    .text_color(p.ink_muted),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child("MUTABLE XNUHOST.CONF SWITCHES"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family("monospace")
                                    .text_color(p.ink_muted)
                                    .child("/data/local/tmp/oneios/config/xnuhost.conf"),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("conf-reload")
                                    .secondary()
                                    .xsmall()
                                    .icon(IconName::RefreshCw)
                                    .label("Read Phone")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_phone_conf(cx);
                                    })),
                            )
                            .child(
                                Button::new("conf-clear")
                                    .danger()
                                    .xsmall()
                                    .icon(IconName::Delete)
                                    .label("Reset All")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let spec = commands::phone_conf_clear(
                                            &this.paths,
                                            serial.as_deref(),
                                        );
                                        this.run_hub_command(spec, cx);
                                        this.conf_entries.clear();
                                    })),
                            ),
                    ),
            )
            // Filter + Custom key=value bar
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .bg(p.canvas)
                    .child(
                        div().w(px(240.0)).child(
                            Input::new(&self.conf_filter_input)
                                .small()
                                .cleanable(true)
                                .prefix(
                                    Icon::new(IconName::Search)
                                        .size(px(12.0))
                                        .text_color(p.ink_muted),
                                ),
                        ),
                    )
                    .child(div().w(px(1.0)).h(px(16.0)).bg(p.border))
                    .child(
                        div()
                            .w(px(160.0))
                            .child(Input::new(&self.conf_key_input).small()),
                    )
                    .child(
                        div()
                            .w(px(160.0))
                            .child(Input::new(&self.conf_val_input).small()),
                    )
                    .child(
                        Button::new("conf-set-custom")
                            .primary()
                            .xsmall()
                            .icon(IconName::Plus)
                            .label("Set")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let k = this.conf_key_input.read(cx).value().to_string();
                                let v = this.conf_val_input.read(cx).value().to_string();
                                match commands::phone_conf_set(
                                    &this.paths,
                                    serial.as_deref(),
                                    &k,
                                    &v,
                                ) {
                                    Ok(spec) => {
                                        this.run_hub_command(spec, cx);
                                        this.upsert_local_conf(k.trim(), v.trim());
                                    }
                                    Err(e) => this.set_toast(e, true, cx),
                                }
                            })),
                    )
                    .child(
                        Button::new("conf-unset-custom")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Minus)
                            .label("Unset")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let serial = this.selected_serial_opt();
                                let k = this.conf_key_input.read(cx).value().to_string();
                                match commands::phone_conf_unset(
                                    &this.paths,
                                    serial.as_deref(),
                                    &k,
                                ) {
                                    Ok(spec) => {
                                        this.run_hub_command(spec, cx);
                                        this.conf_entries.retain(|e| e.key != k.trim());
                                    }
                                    Err(e) => this.set_toast(e, true, cx),
                                }
                            })),
                    ),
            )
            // Active overrides strip
            .when(!self.conf_entries.is_empty(), |el| {
                el.child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .py_2()
                        .flex_wrap()
                        .gap_1()
                        .items_center()
                        .border_b_1()
                        .border_color(p.border_subtle)
                        .bg(p.rail)
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink_muted)
                                .pr_1()
                                .child("Active:"),
                        )
                        .children(self.conf_entries.iter().enumerate().map(|(i, entry)| {
                            let key = entry.key.clone();
                            h_flex()
                                .gap_1()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.surface)
                                .items_center()
                                .child(
                                    div()
                                        .font_family("monospace")
                                        .text_xs()
                                        .text_color(p.accent_blue)
                                        .child(format!("{}={}", entry.key, entry.value)),
                                )
                                .child(
                                    Button::new(("unset-active-conf", i))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Close)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let serial = this.selected_serial_opt();
                                            if let Ok(spec) = commands::phone_conf_unset(
                                                &this.paths,
                                                serial.as_deref(),
                                                &key,
                                            ) {
                                                this.run_hub_command(spec, cx);
                                                this.conf_entries.retain(|e| e.key != key);
                                            }
                                        })),
                                )
                        })),
                )
            })
            // Dense hairline-separated switch table
            .child(v_flex().w_full().bg(p.canvas).children(
                visible_switches.into_iter().enumerate().map(|(si, sw)| {
                    let current_val = self
                        .conf_entries
                        .iter()
                        .find(|e| e.key == sw.name)
                        .map(|e| e.value.clone());
                    let options: Vec<String> = if let Some(vals) = sw.values.clone() {
                        vals
                    } else if sw.kind == "bool" {
                        vec!["1".to_string(), "0".to_string()]
                    } else {
                        Vec::new()
                    };
                    let sw_name_unset = sw.name.clone();

                    h_flex()
                        .w_full()
                        .px_4()
                        .py(px(7.0))
                        .border_b_1()
                        .border_color(p.border_subtle)
                        .justify_between()
                        .items_center()
                        .gap_3()
                        .child(
                            h_flex()
                                .flex_1()
                                .gap_3()
                                .items_center()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .w(px(140.0))
                                        .flex_shrink_0()
                                        .font_family("monospace")
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.ink)
                                        .child(sw.name.clone()),
                                )
                                .child(
                                    div()
                                        .w(px(70.0))
                                        .flex_shrink_0()
                                        .font_family("monospace")
                                        .text_xs()
                                        .text_color(p.ink_muted)
                                        .child(sw.default.as_deref().unwrap_or("-").to_string()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .text_xs()
                                        .text_color(p.ink_secondary)
                                        .truncate()
                                        .child(sw.help.clone()),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .flex_shrink_0()
                                .children(options.into_iter().enumerate().map(|(oi, opt)| {
                                    let is_active = current_val.as_deref() == Some(opt.as_str());
                                    let key = sw.name.clone();
                                    let val = opt.clone();
                                    Button::new(("sw-opt", si * 16 + oi))
                                        .xsmall()
                                        .with_variant(if is_active {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .label(opt)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let serial = this.selected_serial_opt();
                                            if let Ok(spec) = commands::phone_conf_set(
                                                &this.paths,
                                                serial.as_deref(),
                                                &key,
                                                &val,
                                            ) {
                                                this.run_hub_command(spec, cx);
                                                this.upsert_local_conf(&key, &val);
                                            }
                                        }))
                                }))
                                .child(
                                    Button::new(("sw-unset", si))
                                        .ghost()
                                        .xsmall()
                                        .label("unset")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let serial = this.selected_serial_opt();
                                            if let Ok(spec) = commands::phone_conf_unset(
                                                &this.paths,
                                                serial.as_deref(),
                                                &sw_name_unset,
                                            ) {
                                                this.run_hub_command(spec, cx);
                                                this.conf_entries
                                                    .retain(|e| e.key != sw_name_unset);
                                            }
                                        })),
                                ),
                        )
                }),
            ))
    }

    fn upsert_local_conf(&mut self, key: &str, val: &str) {
        if let Some(existing) = self.conf_entries.iter_mut().find(|e| e.key == key) {
            existing.value = val.to_string();
        } else {
            self.conf_entries.push(crate::conf::ConfEntry {
                key: key.to_string(),
                value: val.to_string(),
            });
        }
    }
}
