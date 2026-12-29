#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Eksplorator — lekki, szybki eksplorator plików.

mod a11y;
mod actions;
mod anim;
mod assets;
mod archive_ui;
mod batch_rename;
mod update_ui;
mod search_ui;
mod dual;
mod results;
mod tags;
mod cli;
mod commandbar;
mod diskmap;
mod tools;
mod titlebar;
mod dnd;
mod file_list;
mod folder;
mod icons;
mod jobs_panel;
mod marquee;
mod modal;
mod pane;
mod pathbar;
mod platform;
mod settings_view;
mod sidebar;
mod text_input;
mod theme;
mod views;
#[cfg(test)]
mod window_tests;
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

/// Open a main window showing `start`.
pub(crate) fn open_main_window(cx: &mut App, start: cli::StartTarget) -> gpui::Task<anyhow::Result<gpui::WindowHandle<workspace::Workspace>>> {
    let mut ws_state = workspace::Startup::load();
    ws_state.start = start;
    let dark = theme::is_dark(cx.window_appearance());
    cx.set_global(theme::resolve(&ws_state.settings, &ws_state.themes, dark));
    let a = &ws_state.settings.appearance;
    let custom = a.title_bar == TitleBar::Custom;
    let window_background = theme::backdrop(a.backdrop);
    let bounds = Bounds::centered(None, size(px(1200.0), px(760.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(520.0), px(320.0))),
            titlebar: Some(TitlebarOptions {
                title: Some(ek_core::DISPLAY_NAME.into()),
                appears_transparent: custom,
                traffic_light_position: Some(point(px(12.), px(12.))),
            }),
            window_background,
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| workspace::Workspace::new(ws_state, window, cx)),
    )
}

/// Where Win+E requests go (the main loop below).
struct WinETx(futures::channel::mpsc::UnboundedSender<cli::StartTarget>);
impl gpui::Global for WinETx {}

/// Take Win+E (keyboard hook) and stay running after the last window closes, or stop both.
/// Called at startup and whenever the Win+E setting changes.
pub fn apply_win_e(on: bool, cx: &mut App) {
    cx.set_quit_mode(if on { QuitMode::Explicit } else { QuitMode::LastWindowClosed });
    if !on {
        ek_shell::win_e_hook::set_active(false);
        return;
    }
    let Some(tx) = cx.try_global::<WinETx>().map(|g| g.0.clone()) else { return };
    if let Err(e) = ek_shell::win_e_hook::start(move || {
        let _ = tx.unbounded_send(cli::StartTarget::Default);
    }) {
        ek_core::log::write(&format!("Win+E: {e}"));
    }
}

/// `--background`: started at login only to answer Win+E and folder opens.
fn is_background(req: &Request) -> bool {
    req.args.iter().any(|a| a == ek_shell::default_app::BACKGROUND_FLAG)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if cli::is_uninstall(&args) {
        // Uninstaller: give folders and Win+E back to Windows, drop autostart.
        if let Ok(exe) = std::env::current_exe() {
            let _ = ek_shell::default_app::set_open_folders(false, &exe);
            let _ = ek_shell::default_app::set_win_e(false, &exe);
        }
        return;
    }
    // Single instance: a second launch (Win+E, double-clicked folder) hands its
    // arguments to the running Eksplorator, which opens them in a new tab.
    let req = Request::from_env();
    let listener = match instance::claim(&instance::channel_name(), &req) {
        Claim::Forwarded => return,
        Claim::Primary(l) => Some(l),
        Claim::Standalone(_) => None,
    };
    ek_core::log::init(&platform::settings_dir());
    let background = is_background(&req);
    // With Win+E taken over, Eksplorator stays running after its last window closes:
    // newer Windows only lets a running program catch the key (see `win_e_hook`).
    let resident = background || ek_shell::integration_status().win_e;
    let start = target_of(&req);
    application()
        .with_assets(assets::Assets)
        .with_quit_mode(if resident { QuitMode::Explicit } else { QuitMode::LastWindowClosed })
        .run(move |cx: &mut App| {
            cx.background_spawn(async { archive_ui::clean_old_temp() }).detach();
            let startup = workspace::Startup::load();
            actions::bind(&startup.settings.keymap, cx);
            // Instant search: load the saved name index and refresh it in the background.
            if startup.settings.search_index {
                search_ui::ensure_fresh(startup.dir.clone());
            }
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<cli::StartTarget>();
            if let Some(l) = listener {
                let tx = tx.clone();
                // Parsing probes the disk, so it stays on the listener thread.
                l.spawn(move |r| {
                    if !is_background(&r) {
                        let _ = tx.unbounded_send(target_of(&r));
                    }
                });
            }
            cx.set_global(WinETx(tx.clone()));
            if startup.settings.dialog_bridge {
                let tx = tx.clone();
                if let Err(e) = ek_shell::dialog_bridge::start(move |t| {
                    let _ = tx.unbounded_send(cli::StartTarget::Pick { hwnd: t.hwnd, title: t.title });
                }) {
                    ek_core::log::write(&format!("Ctrl+Alt+O: {e}"));
                }
            }
            if resident {
                apply_win_e(true, cx);
            }
            let first = (!background).then(|| open_main_window(cx, start));
            cx.spawn(async move |cx| {
                let mut handle = match first {
                    Some(task) => match task.await {
                        Ok(h) => Some(h),
                        Err(e) => {
                            ek_core::log::write(&format!("window: {e:#}"));
                            None
                        }
                    },
                    None => None,
                };
                while let Some(target) = rx.next().await {
                    let shown = handle.as_ref().is_some_and(|h| {
                        h.update(cx, |ws, window, cx| {
                            ws.open_target(&target, cx);
                            window.activate_window();
                        })
                        .is_ok()
                    });
                    if shown {
                        continue;
                    }
                    // No window (background start, or the last one was closed): open one.
                    let target_again = target.clone();
                    let task = cx.update(|cx| open_main_window(cx, target));
                    match task.await {
                        Ok(h) => {
                            let again = target_again.clone();
                            let _ = h.update(cx, |ws, window, cx| {
                                if matches!(again, cli::StartTarget::Pick { .. }) {
                                    ws.open_target(&again, cx);
                                }
                                window.activate_window()
                            });
                            handle = Some(h);
                        }
                        Err(e) => ek_core::log::write(&format!("window: {e:#}")),
                    }
                }
            })
            .detach();
            cx.activate(true);
        });
}
