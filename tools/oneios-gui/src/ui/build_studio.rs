use crate::commands;
use crate::ui::{BuildTargetId, OneiOSApp, RunStatus};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled,
    Window, div, px,
};

impl OneiOSApp {
    pub(super) fn render_build_studio(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();

        div()
            .id("build-studio-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(1160.0))
                    .p_5()
                    .gap_4()
                    // 1. Dense OpenCode-style Build Targets Table
                    .child(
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
                                                Icon::new(IconName::HardDrive)
                                                    .size(px(13.0))
                                                    .text_color(p.ink_muted),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.ink)
                                                    .child("BUILD TARGETS"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.ink_muted)
                                            .child("Output streams into the global Console drawer (^J)"),
                                    ),
                            )
                            // Table column headers
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_4()
                                    .py(px(5.0))
                                    .border_b_1()
                                    .border_color(p.border_subtle)
                                    .bg(p.canvas)
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink_muted)
                                    .gap_3()
                                    .child(div().w(px(260.0)).flex_shrink_0().child("TARGET"))
                                    .child(div().flex_1().child("CONFIGURATION / PATHS"))
                                    .child(div().w(px(86.0)).flex_shrink_0().child("STATUS"))
                                    .child(div().w(px(82.0)).flex_shrink_0().child("ACTION")),
                            )
                            .child(self.build_row(
                                "oneios-tool (Release)",
                                "Compiles tools/oneios-tool/target/release/oneios-tool",
                                BuildTargetId::OneiosTool,
                                div()
                                    .font_family("monospace")
                                    .text_xs()
                                    .text_color(p.ink_muted)
                                    .child("cargo build --release --manifest-path tools/oneios-tool/Cargo.toml")
                                    .into_any_element(),
                                Button::new("bld-oneios-tool")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("Build")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let spec = commands::build_oneios_tool(&this.paths);
                                        this.run_build_target(BuildTargetId::OneiosTool, spec, cx);
                                    }))
                                    .into_any_element(),
                                cx,
                            ))
                            .child(self.build_row(
                                "Runtime (runtime/build.sh)",
                                "Builds xnuhost, bridges, display helper, phone tools",
                                BuildTargetId::Runtime,
                                Input::new(&self.build_stage_input).small().into_any_element(),
                                Button::new("bld-runtime")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("Build")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let stage =
                                            this.build_stage_input.read(cx).value().to_string();
                                        match commands::build_runtime(&this.paths, &stage) {
                                            Ok(spec) => {
                                                this.run_build_target(BuildTargetId::Runtime, spec, cx)
                                            }
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    }))
                                    .into_any_element(),
                                cx,
                            ))
                            .child(self.build_row(
                                "Hosted XNU Kernel",
                                "Requires dedicated HOSTED_OUT (never default tree)",
                                BuildTargetId::HostedKernel,
                                Input::new(&self.build_hosted_out_input)
                                    .small()
                                    .into_any_element(),
                                Button::new("bld-kernel")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("Build")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let name = this
                                            .build_hosted_out_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        match commands::build_hosted_kernel(&this.paths, &name) {
                                            Ok(spec) => this.run_build_target(
                                                BuildTargetId::HostedKernel,
                                                spec,
                                                cx,
                                            ),
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    }))
                                    .into_any_element(),
                                cx,
                            ))
                            .child(self.build_row(
                                "Prelink (kernel.kc)",
                                "Runs kernel/prelink/build.sh with KERNEL=xnu.macho",
                                BuildTargetId::Prelink,
                                Input::new(&self.build_prelink_kernel_input)
                                    .small()
                                    .into_any_element(),
                                Button::new("bld-prelink")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("Build")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let kernel = this
                                            .build_prelink_kernel_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        match commands::build_prelink(&this.paths, &kernel) {
                                            Ok(spec) => {
                                                this.run_build_target(BuildTargetId::Prelink, spec, cx)
                                            }
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    }))
                                    .into_any_element(),
                                cx,
                            ))
                            .child(self.build_row(
                                "iOS Image Set",
                                "Builds image set via scripts/image/build.sh",
                                BuildTargetId::ImageSet,
                                h_flex()
                                    .w_full()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .child(Input::new(&self.build_image_profile_input).small()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .child(Input::new(&self.build_image_kc_input).small()),
                                    )
                                    .into_any_element(),
                                Button::new("bld-image")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("Build")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let prof = this
                                            .build_image_profile_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        let kc =
                                            this.build_image_kc_input.read(cx).value().to_string();
                                        match commands::build_image(&this.paths, &prof, &kc) {
                                            Ok(spec) => {
                                                this.run_build_target(BuildTargetId::ImageSet, spec, cx)
                                            }
                                            Err(e) => this.set_toast(e, true, cx),
                                        }
                                    }))
                                    .into_any_element(),
                                cx,
                            ))
                            .child(self.build_row(
                                "OneOS Android APK",
                                "gradlew test assembleFullDebug via oneios-tool app build",
                                BuildTargetId::OneosApk,
                                div()
                                    .font_family("monospace")
                                    .text_xs()
                                    .text_color(p.ink_muted)
                                    .child("oneios-tool app build")
                                    .into_any_element(),
                                Button::new("bld-apk")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("Build")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let serial = this.selected_serial_opt();
                                        let spec = commands::app_cmd(
                                            &this.paths,
                                            serial.as_deref(),
                                            "build",
                                            None,
                                        );
                                        this.run_build_target(BuildTargetId::OneosApk, spec, cx);
                                    }))
                                    .into_any_element(),
                                cx,
                            )),
                    )
                    // 2. Fast Host Tests strip (never QEMU)
                    .child(self.render_fast_host_tests_strip(cx)),
            )
    }

    fn status_tag(&self, target: BuildTargetId) -> impl IntoElement {
        let p = self.palette();
        let status = self
            .build_statuses
            .get(&target)
            .copied()
            .unwrap_or(RunStatus::Idle);
        let color = match status {
            RunStatus::Idle => p.ink_muted,
            RunStatus::Running => p.accent_blue,
            RunStatus::Passed => p.accent_green,
            RunStatus::Failed(_) => p.accent_red,
            RunStatus::Cancelled => p.accent_amber,
        };
        div()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(3.0))
            .bg(color.opacity(0.14))
            .font_family("monospace")
            .text_xs()
            .text_color(color)
            .child(status.label())
    }

    fn build_row(
        &self,
        name: &'static str,
        desc: &'static str,
        target: BuildTargetId,
        config_el: AnyElement,
        action_el: AnyElement,
        _cx: &Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        h_flex()
            .w_full()
            .px_4()
            .py(px(9.0))
            .border_b_1()
            .border_color(p.border_subtle)
            .bg(p.canvas)
            .items_center()
            .gap_3()
            .child(
                v_flex()
                    .w(px(260.0))
                    .flex_shrink_0()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child(name),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink_muted)
                            .child(desc),
                    ),
            )
            .child(div().flex_1().overflow_hidden().child(config_el))
            .child(
                div()
                    .w(px(86.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .child(self.status_tag(target)),
            )
            .child(
                div()
                    .w(px(82.0))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .child(action_el),
            )
    }

    fn render_fast_host_tests_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
                                Icon::new(IconName::CircleCheck)
                                    .size(px(13.0))
                                    .text_color(p.accent_green),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child("FAST HOST TESTS (NO QEMU)"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink_muted)
                            .child("Verify quickly on host, then test on the phone"),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .bg(p.canvas)
                    .flex_wrap()
                    .gap_4()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Button::new("tst-runtime")
                                    .secondary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("runtime/host-tests.sh")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let spec = commands::test_runtime_host(&this.paths);
                                        this.run_build_target(
                                            BuildTargetId::RuntimeHostTests,
                                            spec,
                                            cx,
                                        );
                                    })),
                            )
                            .child(self.status_tag(BuildTargetId::RuntimeHostTests)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Button::new("tst-kernel")
                                    .secondary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("kernel/tests/host.sh")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let spec = commands::test_kernel_host(&this.paths);
                                        this.run_build_target(
                                            BuildTargetId::KernelHostTests,
                                            spec,
                                            cx,
                                        );
                                    })),
                            )
                            .child(self.status_tag(BuildTargetId::KernelHostTests)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Button::new("tst-oneios-tool")
                                    .secondary()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("cargo test oneios-tool")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let spec = commands::test_oneios_tool(&this.paths);
                                        this.run_build_target(
                                            BuildTargetId::OneiosToolTests,
                                            spec,
                                            cx,
                                        );
                                    })),
                            )
                            .child(self.status_tag(BuildTargetId::OneiosToolTests)),
                    ),
            )
    }
}
