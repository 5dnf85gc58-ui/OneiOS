use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext, Bounds, KeyBinding, WindowBounds, WindowOptions, px, size};
use oneios_gui::ui::{
    CloseCommandPalette, OneiOSApp, RefreshAll, SelectTab1, SelectTab2, SelectTab3, SelectTab4,
    SelectTab5, ToggleCommandPalette, ToggleSidebar, ToggleTerminalDrawer, ToggleTheme,
    apply_opencode_theme,
};

fn app_keybindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("ctrl-1", SelectTab1, None),
        KeyBinding::new("ctrl-2", SelectTab2, None),
        KeyBinding::new("ctrl-3", SelectTab3, None),
        KeyBinding::new("ctrl-4", SelectTab4, None),
        KeyBinding::new("ctrl-5", SelectTab5, None),
        KeyBinding::new("cmd-1", SelectTab1, None),
        KeyBinding::new("cmd-2", SelectTab2, None),
        KeyBinding::new("cmd-3", SelectTab3, None),
        KeyBinding::new("cmd-4", SelectTab4, None),
        KeyBinding::new("cmd-5", SelectTab5, None),
        KeyBinding::new("ctrl-k", ToggleCommandPalette, None),
        KeyBinding::new("cmd-k", ToggleCommandPalette, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("ctrl-j", ToggleTerminalDrawer, None),
        KeyBinding::new("cmd-j", ToggleTerminalDrawer, None),
        KeyBinding::new("ctrl-r", RefreshAll, None),
        KeyBinding::new("cmd-r", RefreshAll, None),
        KeyBinding::new("ctrl-shift-t", ToggleTheme, None),
        KeyBinding::new("cmd-shift-t", ToggleTheme, None),
        KeyBinding::new("escape", CloseCommandPalette, None),
    ]
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            apply_opencode_theme(true, cx);

            cx.bind_keys(app_keybindings());

            let bounds = Bounds::centered(None, size(px(1420.0), px(880.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(980.0), px(640.0))),
                ..TitleBar::window_options()
            };

            if let Err(err) = gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| OneiOSApp::new(window, cx))
            }) {
                eprintln!("oneios-gui: failed to open window: {err:#}");
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_keybindings_parse_cleanly() {
        let bindings = app_keybindings();
        assert_eq!(bindings.len(), 21);
    }
}
