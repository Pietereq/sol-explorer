#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Eksplorator — lekki, szybki eksplorator plików.

mod actions;
mod anim;
mod assets;
mod commandbar;
mod titlebar;
mod dnd;
mod file_list;
mod folder;
mod icons;
mod jobs_panel;
mod pathbar;
mod platform;
mod settings_view;
mod sidebar;
mod text_input;
mod theme;
mod workspace;

use ek_core::settings::TitleBar;
use gpui::{
    App, AppContext, Bounds, QuitMode, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, point, px, size,
};
use gpui_platform::application;

fn main() {
    application()
        .with_assets(assets::Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let ws_state = workspace::Startup::load();
            let dark = theme::is_dark(cx.window_appearance());
            cx.set_global(theme::resolve(&ws_state.settings, &ws_state.themes, dark));
            let a = &ws_state.settings.appearance;
            let custom = a.title_bar == TitleBar::Custom;
            let window_background = theme::backdrop(a.backdrop);
            actions::bind(&ws_state.settings.keymap, cx);
            let bounds = Bounds::centered(None, size(px(1200.0), px(760.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(520.0), px(320.0))),
                    titlebar: Some(TitlebarOptions {
                        title: Some(ek_core::APP_NAME.into()),
                        appears_transparent: custom,
                        traffic_light_position: Some(point(px(12.), px(12.))),
                    }),
                    window_background,
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| workspace::Workspace::new(ws_state, window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
