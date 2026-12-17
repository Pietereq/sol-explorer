#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Eksplorator — lekki, szybki eksplorator plików.

mod actions;
mod anim;
mod assets;
mod cli;
mod commandbar;
mod titlebar;
mod dnd;
mod file_list;
mod folder;
mod icons;
mod jobs_panel;
mod marquee;
mod pane;
mod pathbar;
mod platform;
mod settings_view;
mod sidebar;
mod text_input;
mod theme;
mod views;
mod workspace;

use ek_core::settings::TitleBar;
use ek_shell::instance::{self, Claim, Request};
use futures::StreamExt;
use gpui::{App, AppContext, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowOptions, point, px, size};
use gpui_platform::application;
use std::path::Path;

/// What a request (our own command line or a forwarded one) asks to show.
fn target_of(req: &Request) -> cli::StartTarget {
    cli::parse(&req.args, Path::new(&req.cwd), cli::probe)
}

fn main() {
    // Single instance: a second launch (Win+E, double-clicked folder) hands its
    // arguments to the running Eksplorator, which opens them in a new tab.
    let req = Request::from_env();
    let listener = match instance::claim(&instance::channel_name(), &req) {
        Claim::Forwarded => return,
        Claim::Primary(l) => Some(l),
        Claim::Standalone(_) => None,
    };
    let start = target_of(&req);
    application()
        .with_assets(assets::Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let mut ws_state = workspace::Startup::load();
            ws_state.start = start;
            let dark = theme::is_dark(cx.window_appearance());
            cx.set_global(theme::resolve(&ws_state.settings, &ws_state.themes, dark));
            let a = &ws_state.settings.appearance;
            let custom = a.title_bar == TitleBar::Custom;
            let window_background = theme::backdrop(a.backdrop);
            actions::bind(&ws_state.settings.keymap, cx);
            let bounds = Bounds::centered(None, size(px(1200.0), px(760.0)), cx);
            let window = cx.open_window(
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
            );
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<cli::StartTarget>();
            if let Some(l) = listener {
                // Parsing probes the disk, so it stays on the listener thread.
                l.spawn(move |r| {
                    let _ = tx.unbounded_send(target_of(&r));
                });
            }
            cx.spawn(async move |cx| {
                let handle = match window.await {
                    Ok(h) => h,
                    Err(e) => {
                        eprintln!("Eksplorator: nie można otworzyć okna: {e:#}");
                        return;
                    }
                };
                while let Some(target) = rx.next().await {
                    let shown = handle.update(cx, |ws, window, cx| {
                        ws.open_target(&target, cx);
                        window.activate_window();
                    });
                    if shown.is_err() {
                        break;
                    }
                }
            })
            .detach();
            cx.activate(true);
        });
}
