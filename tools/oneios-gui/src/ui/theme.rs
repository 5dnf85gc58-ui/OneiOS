//! OpenCode-inspired terminal-native design system for GPUI Kit.
//!
//! Warm near-black ink canvas (`#141212`), stepped hairline surfaces (`#1a1818`, `#201d1d`),
//! crisp `4px` geometry, subtle `1px` borders, warm off-white typography (`#f5f2f0`),
//! and HIG semantic signal colors (`#30d158` green, `#3b9eff` blue, `#ff9f0a` amber, `#ff453a` red).

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, px, rgb};

/// Surface and accent tokens tuned for OpenCode's crisp, uncluttered aesthetic.
#[derive(Clone, Copy)]
pub struct OpenCodePalette {
    pub canvas: Hsla,
    pub rail: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub terminal_bg: Hsla,
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub ink: Hsla,
    pub ink_secondary: Hsla,
    pub ink_muted: Hsla,
    pub primary_bg: Hsla,
    pub primary_fg: Hsla,
    pub accent_blue: Hsla,
    pub accent_green: Hsla,
    pub accent_amber: Hsla,
    pub accent_red: Hsla,
    pub accent_cyan: Hsla,
    pub accent_purple: Hsla,
}

impl OpenCodePalette {
    pub fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                canvas: rgb(0x131111).into(),
                rail: rgb(0x181616).into(),
                surface: rgb(0x201d1d).into(),
                surface_hover: rgb(0x292525).into(),
                terminal_bg: rgb(0x0f0d0d).into(),
                border: rgb(0x2f2b2b).into(),
                border_subtle: rgb(0x252222).into(),
                ink: rgb(0xf5f2f0).into(),
                ink_secondary: rgb(0xb4aeaa).into(),
                ink_muted: rgb(0x7c7774).into(),
                primary_bg: rgb(0xf5f2f0).into(),
                primary_fg: rgb(0x131111).into(),
                accent_blue: rgb(0x3b9eff).into(),
                accent_green: rgb(0x30d158).into(),
                accent_amber: rgb(0xff9f0a).into(),
                accent_red: rgb(0xff453a).into(),
                accent_cyan: rgb(0x64d2ff).into(),
                accent_purple: rgb(0xbf5af2).into(),
            }
        } else {
            Self {
                canvas: rgb(0xfbfaf9).into(),
                rail: rgb(0xf4f1ef).into(),
                surface: rgb(0xffffff).into(),
                surface_hover: rgb(0xedeae7).into(),
                terminal_bg: rgb(0xf7f5f3).into(),
                border: rgb(0xdfdad6).into(),
                border_subtle: rgb(0xeae6e3).into(),
                ink: rgb(0x1d1b1b).into(),
                ink_secondary: rgb(0x524e4c).into(),
                ink_muted: rgb(0x7a7572).into(),
                primary_bg: rgb(0x1d1b1b).into(),
                primary_fg: rgb(0xfdfcfc).into(),
                accent_blue: rgb(0x007aff).into(),
                accent_green: rgb(0x248a3d).into(),
                accent_amber: rgb(0xb25000).into(),
                accent_red: rgb(0xd70015).into(),
                accent_cyan: rgb(0x0071a4).into(),
                accent_purple: rgb(0x8944ab).into(),
            }
        }
    }
}

/// Apply the OpenCode dark or light palette directly into `gpui-component`'s global [`Theme`].
///
/// Switching mode first, then overriding palette tokens in a second `Theme::update`, ensures
/// `gpui-component` widgets (`Button`, `Input`, `Switch`, `TitleBar`, `StatusBar`, `Scrollbar`,
/// `ResizableHandle`, `Kbd`, `Tag`) automatically adopt the exact OpenCode surface hierarchy.
pub fn apply_opencode_theme(dark: bool, cx: &mut App) {
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);

    let p = OpenCodePalette::for_mode(dark);

    Theme::update(cx, |theme| {
        theme.radius = px(4.0);
        theme.radius_lg = px(6.0);
        theme.shadow = false;
        theme.focus_ring = false;
        theme.font_size = px(13.5);
        theme.mono_font_size = px(12.0);

        let c = &mut theme.colors;
        c.background = p.canvas;
        c.foreground = p.ink;
        c.border = p.border;
        c.input = p.border;
        c.ring = p.accent_blue;

        c.title_bar = p.rail;
        c.title_bar_border = p.border;
        c.status_bar = p.rail;
        c.status_bar_border = p.border;

        c.sidebar = p.rail;
        c.sidebar_foreground = p.ink_secondary;
        c.sidebar_border = p.border;
        c.sidebar_accent = p.surface_hover;
        c.sidebar_accent_foreground = p.ink;
        c.sidebar_primary = p.primary_bg;
        c.sidebar_primary_foreground = p.primary_fg;

        c.muted = p.surface;
        c.muted_foreground = p.ink_muted;

        c.secondary = p.surface;
        c.secondary_foreground = p.ink;
        c.secondary_hover = p.surface_hover;
        c.secondary_active = p.surface_hover;

        c.accent = p.surface_hover;
        c.accent_foreground = p.ink;

        c.popover = p.surface;
        c.popover_foreground = p.ink;

        c.primary = p.primary_bg;
        c.primary_foreground = p.primary_fg;
        c.primary_hover = p.primary_bg.opacity(0.88);
        c.primary_active = p.primary_bg.opacity(0.78);

        c.button = p.surface;
        c.button_foreground = p.ink;
        c.button_hover = p.surface_hover;
        c.button_active = p.surface_hover;

        c.button_primary = p.primary_bg;
        c.button_primary_foreground = p.primary_fg;
        c.button_primary_hover = p.primary_bg.opacity(0.88);
        c.button_primary_active = p.primary_bg.opacity(0.78);

        c.button_secondary = p.surface;
        c.button_secondary_foreground = p.ink;
        c.button_secondary_hover = p.surface_hover;
        c.button_secondary_active = p.surface_hover;

        c.info = p.accent_blue;
        c.info_hover = p.accent_blue.opacity(0.85);
        c.info_active = p.accent_blue.opacity(0.75);
        c.success = p.accent_green;
        c.success_hover = p.accent_green.opacity(0.85);
        c.success_active = p.accent_green.opacity(0.75);
        c.warning = p.accent_amber;
        c.warning_hover = p.accent_amber.opacity(0.85);
        c.warning_active = p.accent_amber.opacity(0.75);
        c.danger = p.accent_red;
        c.danger_hover = p.accent_red.opacity(0.85);
        c.danger_active = p.accent_red.opacity(0.75);

        c.blue = p.accent_blue;
        c.green = p.accent_green;
        c.yellow = p.accent_amber;
        c.red = p.accent_red;
        c.cyan = p.accent_cyan;
        c.magenta = p.accent_purple;

        c.list = p.canvas;
        c.list_hover = p.surface_hover;
        c.list_active = p.surface_hover;
        c.list_active_border = p.accent_blue;

        c.tab_bar = p.rail;
        c.tab = p.rail;
        c.tab_active = p.surface;
        c.tab_foreground = p.ink_muted;
        c.tab_active_foreground = p.ink;

        c.scrollbar = p.canvas.opacity(0.0);
        c.scrollbar_thumb = p.ink_muted.opacity(0.35);
        c.scrollbar_thumb_hover = p.ink_muted.opacity(0.6);
    });
}
