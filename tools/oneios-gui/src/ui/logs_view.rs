use crate::commands;
use crate::logs::{BugReportContext, LogFilter, LogSeverity, format_bug_report};
use crate::ui::{LogMode, OneiOSApp};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::scroll::{ScrollableElement, Scrollbar};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder, px, uniform_list,
};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

impl OneiOSApp {
    pub(super) fn render_logs_explorer(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let search_raw = self.log_search_input.read(cx).value().to_string();
        let search_lower = search_raw.to_ascii_lowercase();

        // Precompute per-chip counts and filtered indices once per render.
        let mut counts = [0usize; 7];
        let mut filtered = Vec::with_capacity(self.log_entries.len());
        for (i, e) in self.log_entries.iter().enumerate() {
            counts[0] += 1;
            if e.flags.error_fault {
                counts[1] += 1;
            }
            if e.flags.gpu_metal {
                counts[2] += 1;
            }
            if e.flags.display_kms {
                counts[3] += 1;
            }
            if e.flags.cpu_perf {
                counts[4] += 1;
            }
            if e.flags.non_pac {
                counts[5] += 1;
            }
            if e.flags.touch_input {
                counts[6] += 1;
            }
            if e.matches(self.log_filter, &search_lower) {
                filtered.push(i);
            }
        }

        let total_filtered = filtered.len();
        let filtered_rc = Rc::new(filtered);
        let is_streaming = self.live_log_cancel.is_some();

        h_resizable("logs-workbench")
            .child(
                resizable_panel()
                    .size(px(260.0))
                    .size_range(px(210.0)..px(400.0))
                    .fixed()
                    .child(self.render_logs_sidebar(cx)),
            )
            .child(
                resizable_panel().child(
                    v_flex()
                        .size_full()
                        .overflow_hidden()
                        .bg(p.canvas)
                        // 1. Single-row source + copy/snapshot top bar
                        .child(
                            h_flex()
                                .w_full()
                                .h(px(36.0))
                                .px_3()
                                .border_b_1()
                                .border_color(p.border)
                                .bg(p.rail)
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .gap_2()
                                        .items_center()
                                        .overflow_hidden()
                                        .child(div().size(px(7.0)).flex_shrink_0().rounded(px(999.0)).bg(
                                            if is_streaming {
                                                p.accent_green
                                            } else if self.active_log_file.is_some() {
                                                p.accent_blue
                                            } else {
                                                p.ink_muted.opacity(0.45)
                                            },
                                        ))
                                        .child(
                                            div()
                                                .font_family("monospace")
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.ink)
                                                .truncate()
                                                .child(self.log_source_label.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(3.0))
                                                .bg(p.surface)
                                                .font_family("monospace")
                                                .text_xs()
                                                .text_color(p.ink_muted)
                                                .child(format!(
                                                    "{total_filtered}/{}",
                                                    self.log_entries.len()
                                                )),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .when(is_streaming || (self.active_log_file.is_none() && !self.log_entries.is_empty()), |el| {
                                            el.child(
                                                Button::new("save-live-snapshot")
                                                    .secondary()
                                                    .xsmall()
                                                    .icon(IconName::ArrowDown)
                                                    .label("Save Snapshot")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.save_live_snapshot(cx);
                                                    })),
                                            )
                                        })
                                        .child(
                                            Button::new("copy-selected-logs")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Copy)
                                                .disabled(self.selected_log_lines.is_empty())
                                                .label(format!(
                                                    "Sel ({})",
                                                    self.selected_log_lines.len()
                                                ))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    let selected_text = this
                                                        .log_entries
                                                        .iter()
                                                        .filter(|e| {
                                                            this.selected_log_lines
                                                                .contains(&e.line_no)
                                                        })
                                                        .map(|e| e.text.as_str())
                                                        .collect::<Vec<_>>()
                                                        .join("\n");
                                                    this.copy_text(
                                                        selected_text,
                                                        "selected lines",
                                                        cx,
                                                    );
                                                })),
                                        )
                                        .child(
                                            Button::new("copy-filtered-logs")
                                                .ghost()
                                                .xsmall()
                                                .label("Filtered")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    let q = this
                                                        .log_search_input
                                                        .read(cx)
                                                        .value()
                                                        .to_string()
                                                        .to_ascii_lowercase();
                                                    let text = this
                                                        .log_entries
                                                        .iter()
                                                        .filter(|e| e.matches(this.log_filter, &q))
                                                        .map(|e| e.text.as_str())
                                                        .collect::<Vec<_>>()
                                                        .join("\n");
                                                    this.copy_text(text, "filtered logs", cx);
                                                })),
                                        )
                                        .child(
                                            Button::new("copy-full-log")
                                                .ghost()
                                                .xsmall()
                                                .label("Full")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    let text = this
                                                        .log_entries
                                                        .iter()
                                                        .map(|e| e.text.as_str())
                                                        .collect::<Vec<_>>()
                                                        .join("\n");
                                                    this.copy_text(text, "full log", cx);
                                                })),
                                        )
                                        .child(
                                            Button::new("copy-bug-report")
                                                .primary()
                                                .xsmall()
                                                .icon(IconName::FileText)
                                                .label("Bug Report")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    let q = this
                                                        .log_search_input
                                                        .read(cx)
                                                        .value()
                                                        .to_string();
                                                    let analyzer_text =
                                                        this.analyzer_console.full_text();
                                                    let md =
                                                        format_bug_report(&BugReportContext {
                                                            device: this.active_device(),
                                                            log_source: &this.log_source_label,
                                                            active_filter: this.log_filter,
                                                            search_query: &q,
                                                            entries: &this.log_entries,
                                                            analyzer_summary: if analyzer_text
                                                                .is_empty()
                                                            {
                                                                None
                                                            } else {
                                                                Some(analyzer_text.as_str())
                                                            },
                                                        });
                                                    this.copy_text(md, "Markdown bug report", cx);
                                                })),
                                        ),
                                ),
                        )
                        // 2. Compact search + filter chips + auto-tail bar
                        .child(
                            v_flex()
                                .w_full()
                                .px_3()
                                .py(px(6.0))
                                .gap(px(6.0))
                                .border_b_1()
                                .border_color(p.border_subtle)
                                .bg(p.canvas)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div().flex_1().child(
                                                Input::new(&self.log_search_input)
                                                    .small()
                                                    .cleanable(true)
                                                    .prefix(
                                                        Icon::new(IconName::Search)
                                                            .size(px(13.0))
                                                            .text_color(p.ink_muted),
                                                    ),
                                            ),
                                        )
                                        .child(
                                            Switch::new("log-autoscroll")
                                                .checked(self.log_auto_scroll)
                                                .label("Auto-tail")
                                                .on_click(cx.listener(
                                                    |this, checked: &bool, _, cx| {
                                                        this.log_auto_scroll = *checked;
                                                        if *checked {
                                                            this.log_scroll_handle
                                                                .scroll_to_bottom();
                                                        }
                                                        cx.notify();
                                                    },
                                                )),
                                        )
                                        .when(!self.selected_log_lines.is_empty(), |el| {
                                            el.child(
                                                Button::new("log-clear-selection")
                                                    .ghost()
                                                    .xsmall()
                                                    .label("Clear Sel")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.selected_log_lines.clear();
                                                        this.last_clicked_log_line = None;
                                                        cx.notify();
                                                    })),
                                            )
                                        })
                                        .child(
                                            Button::new("log-clear-buf")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Delete)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.log_entries.clear();
                                                    this.selected_log_lines.clear();
                                                    this.last_clicked_log_line = None;
                                                    cx.notify();
                                                })),
                                        ),
                                )
                                .child(
                                    h_flex().w_full().flex_wrap().gap_1().children(
                                        LogFilter::ALL_CHIPS.iter().enumerate().map(
                                            |(i, &chip)| {
                                                let active = self.log_filter == chip;
                                                let cnt = counts[i];
                                                Button::new(("log-chip", i))
                                                    .xsmall()
                                                    .with_variant(if active {
                                                        if chip == LogFilter::ErrorsFaults {
                                                            ButtonVariant::Danger
                                                        } else {
                                                            ButtonVariant::Primary
                                                        }
                                                    } else {
                                                        ButtonVariant::Ghost
                                                    })
                                                    .label(format!("{} {cnt}", chip.label()))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.log_filter = chip;
                                                        if this.log_auto_scroll {
                                                            this.log_scroll_handle
                                                                .scroll_to_bottom();
                                                        }
                                                        cx.notify();
                                                    }))
                                            },
                                        ),
                                    ),
                                ),
                        )
                        // 3. Compact 1-row Analyzer Strip (+ expandable iOS Unified Log row)
                        .child(self.render_log_analyzers_bar(cx))
                        // 4. Virtualized 120 FPS Log Viewport (`uniform_list` + `Scrollbar::vertical`)
                        .child(self.render_virtualized_log_viewport(filtered_rc, cx))
                        // 5. Collapsible Bottom Analyzer Output Panel
                        .when(self.show_analyzer_drawer, |el| {
                            el.child(self.render_compact_console_drawer(
                                "analyzer-console",
                                &self.analyzer_console,
                                |this, _, cx| {
                                    if let Some(h) = this.analyzer_console.cancel.take() {
                                        h.cancel();
                                        this.set_toast("Cancelled analyzer", false, cx);
                                    }
                                },
                                |this, _, cx| {
                                    this.show_analyzer_drawer = false;
                                    cx.notify();
                                },
                                |this, _, cx| {
                                    let text = this.analyzer_console.full_text();
                                    this.copy_text(text, "analyzer report", cx);
                                },
                                cx,
                            ))
                        }),
                ),
            )
    }

    fn render_virtualized_log_viewport(
        &self,
        filtered_indices: Rc<Vec<usize>>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let total = filtered_indices.len();

        div()
            .relative()
            .flex_1()
            .w_full()
            .overflow_hidden()
            .bg(p.terminal_bg)
            .child(if total == 0 {
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink_secondary)
                            .child(if self.log_entries.is_empty() {
                                "Click any live phone log or saved session log on the left."
                            } else {
                                "No log lines match the active filter and search query."
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink_muted)
                            .child("Click lines to select · Shift+click to select a range · Ctrl+K for quick live streams"),
                    )
                    .into_any_element()
            } else {
                let filtered_for_rows = filtered_indices.clone();
                let scroll_handle = self.log_scroll_handle.clone();

                div()
                    .relative()
                    .size_full()
                    .child(
                        uniform_list(
                            "logs-virtual-list",
                            total,
                            cx.processor(
                                move |this, range: Range<usize>, _window, cx| {
                                    let p = this.palette();
                                    let mut rows = Vec::with_capacity(
                                        range.end.saturating_sub(range.start),
                                    );
                                    for vis_idx in range {
                                        let Some(&entry_idx) = filtered_for_rows.get(vis_idx)
                                        else {
                                            continue;
                                        };
                                        let Some(entry) = this.log_entries.get(entry_idx) else {
                                            continue;
                                        };
                                        let line_no = entry.line_no;
                                        let is_selected =
                                            this.selected_log_lines.contains(&line_no);
                                        let line_color = match entry.severity {
                                            LogSeverity::Error => p.accent_red,
                                            LogSeverity::Warning => p.accent_amber,
                                            LogSeverity::Info => {
                                                if entry.flags.gpu_metal {
                                                    p.accent_cyan
                                                } else if entry.flags.non_pac {
                                                    p.accent_purple
                                                } else if entry.flags.display_kms {
                                                    p.accent_green
                                                } else {
                                                    p.ink
                                                }
                                            }
                                        };
                                        let row_bg = if is_selected {
                                            p.accent_blue.opacity(0.22)
                                        } else {
                                            match entry.severity {
                                                LogSeverity::Error => p.accent_red.opacity(0.08),
                                                LogSeverity::Warning => {
                                                    p.accent_amber.opacity(0.06)
                                                }
                                                LogSeverity::Info => gpui_kit::transparent_black(),
                                            }
                                        };
                                        let filtered_click = filtered_for_rows.clone();

                                        rows.push(
                                            h_flex()
                                                .id(("vlog-row", line_no))
                                                .w_full()
                                                .h(px(20.0))
                                                .px_3()
                                                .gap_2()
                                                .items_center()
                                                .bg(row_bg)
                                                .cursor_pointer()
                                                .font_family("monospace")
                                                .text_xs()
                                                .overflow_hidden()
                                                .hover(move |s| {
                                                    s.bg(if is_selected {
                                                        p.accent_blue.opacity(0.28)
                                                    } else {
                                                        p.surface_hover.opacity(0.55)
                                                    })
                                                })
                                                .on_click(cx.listener(
                                                    move |this, ev: &gpui_kit::ClickEvent, _, cx| {
                                                    if ev.modifiers().shift
                                                        && let Some(anchor) =
                                                            this.last_clicked_log_line
                                                    {
                                                        let (lo, hi) = if anchor <= line_no {
                                                            (anchor, line_no)
                                                        } else {
                                                            (line_no, anchor)
                                                        };
                                                        for &idx in filtered_click.iter() {
                                                            if let Some(e) =
                                                                this.log_entries.get(idx)
                                                                && e.line_no >= lo
                                                                && e.line_no <= hi
                                                            {
                                                                this.selected_log_lines
                                                                    .insert(e.line_no);
                                                            }
                                                        }
                                                    } else if !this
                                                        .selected_log_lines
                                                        .remove(&line_no)
                                                    {
                                                        this.selected_log_lines.insert(line_no);
                                                    }
                                                    this.last_clicked_log_line = Some(line_no);
                                                    cx.notify();
                                                }))
                                                .child(
                                                    div()
                                                        .w(px(46.0))
                                                        .flex_shrink_0()
                                                        .text_color(if is_selected {
                                                            p.accent_blue
                                                        } else {
                                                            p.ink_muted.opacity(0.55)
                                                        })
                                                        .child(format!("{line_no:>6}")),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .text_color(line_color)
                                                        .whitespace_nowrap()
                                                        .truncate()
                                                        .child(entry.text.clone()),
                                                ),
                                        );
                                    }
                                    rows
                                },
                            ),
                        )
                        .track_scroll(&scroll_handle)
                        .size_full(),
                    )
                    .child(Scrollbar::vertical(&self.log_scroll_handle))
                    .into_any_element()
            })
    }

    fn render_logs_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let is_following = self.live_log_cancel.is_some();
        let phone_logs = self
            .active_device()
            .map(|d| d.phone_logs.clone())
            .unwrap_or_default();

        v_flex()
            .size_full()
            .bg(p.rail)
            .overflow_hidden()
            // Section 1: ON PHONE (LIVE)
            .child(
                v_flex()
                    .w_full()
                    .p_2()
                    .gap(px(6.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .px_1()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap(px(5.0))
                                    .items_center()
                                    .child(div().size(px(6.0)).rounded(px(999.0)).bg(
                                        if is_following {
                                            p.accent_green
                                        } else if !phone_logs.is_empty() {
                                            p.accent_blue
                                        } else {
                                            p.ink_muted.opacity(0.45)
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.ink_muted)
                                            .child(format!(
                                                "ON PHONE (LIVE · {})",
                                                phone_logs.len()
                                            )),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .when(is_following, |el| {
                                        el.child(
                                            Button::new("live-stop-btn")
                                                .danger()
                                                .xsmall()
                                                .icon(IconName::Square)
                                                .label("Stop")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.stop_live_log_stream(cx);
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new("live-phone-rescan")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::RefreshCw)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.refresh_devices(cx);
                                            })),
                                    ),
                            ),
                    )
                    // Discovered remote phone logs list
                    .child(if phone_logs.is_empty() {
                        div()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .text_color(p.ink_muted)
                            .child("No /data/local/tmp/oneios/{logs,session}/*.log found on device.")
                            .into_any_element()
                    } else {
                        v_flex()
                            .w_full()
                            .max_h(px(195.0))
                            .gap(px(2.0))
                            .children(phone_logs.into_iter().enumerate().map(|(i, pf)| {
                                let is_active = self.log_mode == LogMode::LiveStream
                                    && self.active_remote_log_path.as_deref()
                                        == Some(pf.remote_path.as_str());
                                let follow_path = pf.remote_path.clone();
                                let pull_path = pf.remote_path.clone();
                                let dir_tag = format!("{}/", pf.source_dir);
                                let size_str = pf.human_size();

                                h_flex()
                                    .id(("phone-log-row", i))
                                    .w_full()
                                    .px_2()
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .justify_between()
                                    .items_center()
                                    .gap_1()
                                    .cursor_pointer()
                                    .bg(if is_active {
                                        p.surface
                                    } else {
                                        gpui_kit::transparent_black()
                                    })
                                    .border_1()
                                    .border_color(if is_active {
                                        p.accent_green.opacity(0.5)
                                    } else {
                                        gpui_kit::transparent_black()
                                    })
                                    .hover(|s| s.bg(p.surface_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.start_live_log_path(follow_path.clone(), cx);
                                    }))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .font_family("monospace")
                                                    .text_xs()
                                                    .font_weight(if is_active {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(if is_active {
                                                        p.accent_green
                                                    } else {
                                                        p.ink
                                                    })
                                                    .truncate()
                                                    .child(pf.name),
                                            )
                                            .child(
                                                h_flex()
                                                    .gap_2()
                                                    .font_family("monospace")
                                                    .text_xs()
                                                    .text_color(p.ink_muted)
                                                    .child(dir_tag)
                                                    .child(size_str),
                                            ),
                                    )
                                    .child(
                                        Button::new(("pull-phone-log", i))
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::ArrowDown)
                                            .disabled(self.pulling_phone_log)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.pull_remote_phone_log(pull_path.clone(), cx);
                                            })),
                                    )
                            }))
                            .into_any_element()
                    })
                    // Quick auto-follow buttons
                    .child(
                        h_flex()
                            .w_full()
                            .gap_1()
                            .child(
                                Button::new("quick-follow-xnuhost")
                                    .secondary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("xnuhost")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.live_log_file_kind = "xnuhost".to_string();
                                        this.start_live_log_stream(cx);
                                    })),
                            )
                            .child(
                                Button::new("quick-follow-dmesg")
                                    .secondary()
                                    .xsmall()
                                    .icon(IconName::SquareTerminal)
                                    .label("dmesg")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.live_log_file_kind = "dmesg".to_string();
                                        this.start_live_log_stream(cx);
                                    })),
                            ),
                    ),
            )
            // Section 2: SAVED LOCALLY
            .child(
                v_flex()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .px_3()
                            .pt_2()
                            .pb_1()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink_muted)
                                    .child(format!("SAVED LOCALLY ({})", self.session_logs.len())),
                            )
                            .child(
                                Button::new("local-logs-refresh")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::RefreshCw)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.session_logs =
                                            crate::logs::discover_session_logs(&this.paths.root);
                                        this.set_toast(
                                            format!(
                                                "Indexed {} local log file(s)",
                                                this.session_logs.len()
                                            ),
                                            false,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .px_2()
                            .pb_2()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.log_custom_path_input).small()),
                            )
                            .child(
                                Button::new("open-custom-log")
                                    .secondary()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let raw = this
                                            .log_custom_path_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        let trimmed = raw.trim();
                                        if trimmed.is_empty() {
                                            this.set_toast("Enter a log file path to open.", true, cx);
                                            return;
                                        }
                                        let path = PathBuf::from(trimmed);
                                        let full = if path.is_absolute() {
                                            path
                                        } else {
                                            this.paths.root.join(path)
                                        };
                                        this.open_log_file(full, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("session-logs-list")
                            .flex_1()
                            .w_full()
                            .px_2()
                            .pb_2()
                            .overflow_y_scrollbar()
                            .child(if self.session_logs.is_empty() {
                                div()
                                    .p_2()
                                    .text_xs()
                                    .text_color(p.ink_muted)
                                    .child("No saved .log/.txt files in out/session-logs/ or out/logs/. Pull a phone log above to analyze it locally.")
                                    .into_any_element()
                            } else {
                                v_flex()
                                    .w_full()
                                    .gap(px(2.0))
                                    .children(self.session_logs.iter().enumerate().map(|(i, f)| {
                                        let is_open = self.log_mode == LogMode::SessionBrowser
                                            && self.active_log_file.as_ref() == Some(&f.full_path);
                                        let full = f.full_path.clone();
                                        v_flex()
                                            .id(("sess-log-item", i))
                                            .w_full()
                                            .px_2()
                                            .py(px(5.0))
                                            .rounded(px(4.0))
                                            .cursor_pointer()
                                            .bg(if is_open {
                                                p.surface
                                            } else {
                                                gpui_kit::transparent_black()
                                            })
                                            .border_1()
                                            .border_color(if is_open {
                                                p.border
                                            } else {
                                                gpui_kit::transparent_black()
                                            })
                                            .hover(|s| s.bg(p.surface_hover))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_log_file(full.clone(), cx);
                                            }))
                                            .child(
                                                div()
                                                    .font_family("monospace")
                                                    .text_xs()
                                                    .font_weight(if is_open {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(p.ink)
                                                    .truncate()
                                                    .child(f.name.clone()),
                                            )
                                            .child(
                                                h_flex()
                                                    .justify_between()
                                                    .text_xs()
                                                    .text_color(p.ink_muted)
                                                    .child(div().truncate().child(f.group.clone()))
                                                    .child(
                                                        div()
                                                            .font_family("monospace")
                                                            .child(f.human_size()),
                                                    ),
                                            )
                                    }))
                                    .into_any_element()
                            }),
                    ),
            )
    }

    fn render_log_analyzers_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let has_file = self.active_log_file.is_some();

        v_flex()
            .w_full()
            .border_b_1()
            .border_color(p.border)
            .bg(p.rail)
            .child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py(px(5.0))
                    .flex_wrap()
                    .gap_1()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink_muted)
                                    .pr_1()
                                    .child("ANALYZE"),
                            )
                            .children(
                                [
                                    ("summary", "Summary"),
                                    ("timeline", "Timeline"),
                                    ("gpu", "GPU"),
                                    ("cpu", "CPU"),
                                    ("display", "Display"),
                                    ("perf", "Perf"),
                                    ("stacks", "Stacks"),
                                    ("panic", "Panic"),
                                ]
                                .iter()
                                .enumerate()
                                .map(|(i, &(sub, label))| {
                                    Button::new(("an-log", i))
                                        .secondary()
                                        .xsmall()
                                        .disabled(!has_file)
                                        .label(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let Some(path) = this.active_log_file.clone() else {
                                                this.set_toast(
                                                    "Pull a phone log or click Save Snapshot first to run analyzers.",
                                                    true,
                                                    cx,
                                                );
                                                return;
                                            };
                                            match commands::log_analyze(
                                                &this.paths,
                                                sub,
                                                &path.display().to_string(),
                                            ) {
                                                Ok(spec) => this.run_log_analyzer(spec, cx),
                                                Err(e) => this.set_toast(e, true, cx),
                                            }
                                        }))
                                }),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                Button::new("toggle-ioslog-strip")
                                    .ghost()
                                    .xsmall()
                                    .icon(if self.show_ioslog_bar {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .label("iOS Log")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_ioslog_bar = !this.show_ioslog_bar;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("toggle-analyzer-drawer")
                                    .ghost()
                                    .xsmall()
                                    .label(if self.show_analyzer_drawer {
                                        "Hide Output"
                                    } else {
                                        "Output"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_analyzer_drawer = !this.show_analyzer_drawer;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            // Compact expandable iOS Unified Log row (`phone pull-log` + `ioslog`)
            .when(self.show_ioslog_bar, |el| {
                el.child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py(px(5.0))
                        .gap_2()
                        .items_center()
                        .border_t_1()
                        .border_color(p.border_subtle)
                        .bg(p.canvas)
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink_muted)
                                .child("IOSLOG"),
                        )
                        .child(
                            div()
                                .w(px(210.0))
                                .child(Input::new(&self.ioslog_target_input).small()),
                        )
                        .child(
                            Button::new("ioslog-pull")
                                .secondary()
                                .xsmall()
                                .label("pull-log")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let serial = this.selected_serial_opt();
                                    let out = this.ioslog_target_input.read(cx).value().to_string();
                                    match commands::phone_pull_log(
                                        &this.paths,
                                        serial.as_deref(),
                                        &out,
                                    ) {
                                        Ok(spec) => this.run_log_analyzer(spec, cx),
                                        Err(e) => this.set_toast(e, true, cx),
                                    }
                                })),
                        )
                        .children(
                            [
                                ("health", "health"),
                                ("keyboard", "keyboard"),
                                ("haptics", "haptics"),
                            ]
                            .iter()
                            .enumerate()
                            .map(|(i, &(sub, label))| {
                                Button::new(("ioslog-btn", i))
                                    .secondary()
                                    .xsmall()
                                    .label(label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let target =
                                            this.ioslog_target_input.read(cx).value().to_string();
                                        match commands::ioslog_analyze(&this.paths, sub, &target) {
                                            Ok(spec) => this.run_log_analyzer(spec, cx),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    }))
                            }),
                        ),
                )
            })
    }
}
