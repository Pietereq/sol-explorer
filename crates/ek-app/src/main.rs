#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Eksplorator — lekki, szybki eksplorator plików.

mod actions;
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

use gpui::{App, AppContext, Bounds, QuitMode, TaskExt, WindowBounds, WindowOptions, px, size};
use gpui_platform::application;

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let ws_state = workspace::Startup::load();
            cx.set_global(theme::Tokens::from_theme(
                ws_state.active_theme(),
                ws_state.settings.layout.density,
            ));
            actions::bind(&ws_state.settings.keymap, cx);
            let bounds = Bounds::centered(None, size(px(1200.0), px(760.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(520.0), px(320.0))),
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| workspace::Workspace::new(ws_state, window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
