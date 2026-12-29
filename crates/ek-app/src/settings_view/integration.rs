//! Integracja z Windows: open folders / Win+E in Eksplorator, desktop and Start shortcuts.
//! Registry and COM work runs on its own short-lived thread; errors go to the warnings banner.
use super::{SettingsPage, button, checkbox, disabled, heading, note, row};
use crate::theme::Tokens;
use ek_shell::{IntegrationStatus, ShortcutPlace};
use gpui::{AnyElement, Context, div, prelude::*};
use std::path::PathBuf;

/// The section's state, kept in [`SettingsPage`].
#[derive(Default)]
pub struct State {
    /// Last read status; None until the first read finishes.
    status: Option<IntegrationStatus>,
    /// A read or change is running (controls are disabled).
    busy: bool,
    /// The first read was started.
    requested: bool,
    /// Last success message (errors go to the warnings banner).
    msg: Option<String>,
}

/// The one-line summary under the heading.
pub fn status_line(status: Option<IntegrationStatus>, supported: bool) -> String {
    if !supported {
        return ek_core::tr("Dostępne tylko w systemie Windows.", "Only available on Windows.").into();
    }
    let Some(s) = status else { return ek_core::tr("Sprawdzanie…", "Checking…").into() };
    let on = |b: bool| if b { ek_core::tr("włączone", "on") } else { ek_core::tr("wyłączone", "off") };
    ek_core::trf!("Otwieranie folderów: {} · Win+E: {}", "Opening folders: {} · Win+E: {}", on(s.folders), on(s.win_e))
}

/// What a background job does.
enum Job {
    Read,
    Folders(bool),
    WinE(bool),
    Shortcut(ShortcutPlace),
}

fn exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| ek_core::trf!("Nie można ustalić ścieżki programu: {e}", "Cannot find the program's path: {e}"))
}

/// Runs `job`, then reads the status again. Returns (status, success message or error).
fn run(job: Job) -> (IntegrationStatus, Result<Option<String>, String>) {
    let result = match job {
        Job::Read => Ok(None),
        Job::Folders(on) => exe().and_then(|e| ek_shell::set_open_folders(on, &e)).map(|_| None),
        Job::WinE(on) => exe().and_then(|e| ek_shell::set_win_e(on, &e)).map(|_| None),
        Job::Shortcut(place) => exe()
            .and_then(|e| ek_shell::create_shortcut(place, &e))
            .map(|p| Some(ek_core::trf!("Utworzono skrót: {}", "Shortcut created: {}", p.display()))),
    };
    (ek_shell::integration_status(), result)
}

impl SettingsPage {
    fn integration_job(&mut self, job: Job, cx: &mut Context<Self>) {
        if self.integration.busy {
            return;
        }
        self.integration.busy = true;
        self.integration.requested = true;
        let (tx, rx) = futures::channel::oneshot::channel();
        // Own thread: COM (shortcuts) must not change the apartment of a pool thread.
        let spawned = std::thread::Builder::new().name("ek-integration".into()).spawn(move || {
            let _ = tx.send(run(job));
        });
        if let Err(e) = spawned {
            self.integration.busy = false;
            self.warn(ek_core::trf!("Nie można uruchomić zadania: {e}", "Cannot start the task: {e}"), cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let out = rx.await;
            let _ = this.update(cx, |p, cx| {
                p.integration.busy = false;
                match out {
                    Ok((status, result)) => {
                        crate::apply_win_e(status.win_e, cx);
                        p.integration.status = Some(status);
                        match result {
                            Ok(msg) => p.integration.msg = msg,
                            Err(e) => {
                                p.integration.msg = None;
                                p.warn(e, cx);
                            }
                        }
                    }
                    Err(_) => p.warn(ek_core::tr("Zadanie integracji z Windows przerwane.", "The Windows integration task was interrupted.").into(), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn warn(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |ws, cx| {
                ws.warnings.push(text);
                cx.notify();
            });
        }
    }

    pub(super) fn render_integration(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let supported = cfg!(windows);
        if supported && !self.integration.requested {
            self.integration_job(Job::Read, cx);
        }
        let st = &self.integration;
        let status = st.status.unwrap_or_default();
        let ready = supported && st.status.is_some() && !st.busy;
        let mut out: Vec<AnyElement> = Vec::new();
        out.push(heading(ek_core::tr("Integracja z Windows", "Windows integration"), t));
        out.push(note(status_line(st.status, supported), t));

        let folders = checkbox("set-int-folders", ek_core::tr("Otwieraj foldery w Sol Explorer zamiast w Eksploratorze Windows", "Open folders in Sol Explorer instead of Windows Explorer"), status.folders, t);
        out.push(if ready {
            let on = !status.folders;
            folders.on_click(cx.listener(move |p, _, _, cx| p.integration_job(Job::Folders(on), cx))).into_any_element()
        } else {
            disabled(folders).into_any_element()
        });
        let win_e = checkbox("set-int-win-e", ek_core::tr("Win+E otwiera Sol Explorer", "Win+E opens Sol Explorer"), status.win_e, t);
        out.push(if ready {
            let on = !status.win_e;
            win_e.on_click(cx.listener(move |p, _, _, cx| p.integration_job(Job::WinE(on), cx))).into_any_element()
        } else {
            disabled(win_e).into_any_element()
        });
        out.push(note(
            ek_core::tr("Zmiany dotyczą tylko Twojego konta (bez uprawnień administratora) i w każdej chwili można je cofnąć — \
             po wyłączeniu wracają poprzednie ustawienia. Ten komputer, Kosz i Panel sterowania dalej otwierają się w Eksploratorze Windows. \
             Nowsze Windows 11 przekazuje Win+E prosto do swojego Eksploratora, dlatego przy włączonym Win+E Sol Explorer działa w tle \
             (także po zamknięciu okna) i uruchamia się w tle przy logowaniu.", "These changes affect only your account (no administrator rights) and can be undone at any time: turning them off brings the previous settings back. This PC, the Recycle Bin and Control Panel still open in Windows Explorer. Newer Windows 11 sends Win+E straight to its own Explorer, so with Win+E turned on Sol Explorer runs in the background (also after you close the window) and starts in the background when you sign in."),
            t,
        ));

        out.push(heading(ek_core::tr("Aktualizacje", "Updates"), t));
        let upd = crate::update_ui::state();
        out.push(note(ek_core::trf!("Wersja {} · {}", "Version {} · {}", crate::update_ui::CURRENT, crate::update_ui::status_text(&upd)), t));
        let auto = self.ws.upgrade().is_some_and(|ws| ws.read(cx).settings.check_updates);
        out.push(
            checkbox("set-upd-auto", ek_core::tr("Sprawdzaj aktualizacje automatycznie (przy starcie i raz dziennie)", "Check for updates automatically (at startup and once a day)"), auto, t)
                .on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.check_updates = !s.check_updates)))
                .into_any_element(),
        );
        let checking = matches!(upd, crate::update_ui::UpdateState::Checking | crate::update_ui::UpdateState::Downloading(_));
        let mut buttons = div().flex().gap(t.spacing);
        let check = button("set-upd-check", ek_core::tr("Sprawdź teraz", "Check now"), t);
        buttons = buttons.child(if checking {
            disabled(check).into_any_element()
        } else {
            check
                .on_click(cx.listener(|p, _, _, cx| {
                    if let Some(ws) = p.ws.upgrade() {
                        ws.update(cx, |ws, cx| ws.check_updates(cx));
                    }
                    cx.notify();
                }))
                .into_any_element()
        });
        if let crate::update_ui::UpdateState::Available(r) = &upd {
            buttons = buttons.child(
                button("set-upd-install", ek_core::trf!("Zainstaluj {}", "Install {}", r.version), t)
                    .on_click(cx.listener(|p, _, _, cx| {
                        if let Some(ws) = p.ws.upgrade() {
                            ws.update(cx, |ws, cx| ws.install_update(cx));
                        }
                    }))
                    .into_any_element(),
            );
        }
        out.push(buttons.into_any_element());

        out.push(heading(ek_core::tr("Wyszukiwanie", "Search"), t));
        let on = self.ws.upgrade().is_some_and(|ws| ws.read(cx).settings.search_index);
        out.push(
            checkbox("set-search-index", ek_core::tr("Indeks nazw plików dla błyskawicznego wyszukiwania (Ctrl+Shift+F)", "File name index for instant search (Ctrl+Shift+F)"), on, t)
                .on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.search_index = !s.search_index)))
                .into_any_element(),
        );
        out.push(note(
            ek_core::tr("Sol Explorer zapamiętuje nazwy wszystkich plików na dyskach lokalnych (budowane w tle, zapis w index.bin obok ustawień), \
             więc wyniki pojawiają się w trakcie pisania. Zmiany na dyskach trafiają do indeksu na bieżąco, dopóki program działa; pełne odświeżenie jest przy starcie. \
             Na milion plików zajmuje około 50 MB pamięci.", "Sol Explorer remembers the names of all files on local drives (built in the background, saved in index.bin next to the settings), so results appear as you type. Changes on the drives reach the index right away while the program runs; a full refresh happens at startup. It takes about 50 MB of memory per million files."),
            t,
        ));

        out.push(heading(ek_core::tr("Okna „Otwórz” i „Zapisz” innych programów", "“Open” and “Save” dialogs of other programs"), t));
        let on = self.ws.upgrade().is_some_and(|ws| ws.read(cx).settings.dialog_bridge);
        out.push(
            checkbox("set-dialog-bridge", ek_core::tr("Wybieranie plików w Sol Explorer skrótem Ctrl+Alt+O", "Pick files in Sol Explorer with Ctrl+Alt+O"), on, t)
                .on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.dialog_bridge = !s.dialog_bridge)))
                .into_any_element(),
        );
        out.push(note(
            ek_core::tr("Gdy jakiś program pyta o plik lub folder (okno „Otwórz”, „Zapisz jako”, „Wybierz folder”), naciśnij Ctrl+Alt+O. \
             Sol Explorer wyskoczy w trybie wyboru, a po wskazaniu pliku sam wpisze ścieżkę do tamtego okna i je zatwierdzi. \
             Działa przez zwykłe komunikaty okien, bez wstrzykiwania kodu do innych programów, więc jest bezpieczne także przy grach \
             z zabezpieczeniem anty-cheat. Działa ze standardowymi oknami Windows (nie z oknami sklepowymi UWP). Zmiana skrótu wymaga ponownego uruchomienia.", "When a program asks for a file or folder (an “Open”, “Save as” or “Select folder” dialog), press Ctrl+Alt+O. Sol Explorer appears in picking mode, and once you pick a file it types the path into that dialog and confirms it. It uses ordinary window messages and injects no code into other programs, so it is also safe with games that use anti-cheat. It works with standard Windows dialogs (not with UWP store ones). Changing this shortcut needs a restart."),
            t,
        ));

        out.push(heading(ek_core::tr("Skróty", "Shortcuts"), t));
        let desktop = button("set-int-desktop", ek_core::tr("Utwórz skrót na pulpicie", "Create a desktop shortcut"), t);
        let start = button("set-int-start", ek_core::tr("Dodaj do menu Start", "Add to Start menu"), t);
        let can = supported && !st.busy;
        out.push(
            row("Sol Explorer.lnk", t)
                .child(if can {
                    desktop.on_click(cx.listener(|p, _, _, cx| p.integration_job(Job::Shortcut(ShortcutPlace::Desktop), cx))).into_any_element()
                } else {
                    disabled(desktop).into_any_element()
                })
                .child(if can {
                    start.on_click(cx.listener(|p, _, _, cx| p.integration_job(Job::Shortcut(ShortcutPlace::StartMenu), cx))).into_any_element()
                } else {
                    disabled(start).into_any_element()
                })
                .into_any_element(),
        );
        if let Some(msg) = &st.msg {
            out.push(note(msg.clone(), t));
        }
        div().flex().flex_col().gap(t.sp_half()).children(out).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_lines() {
        assert_eq!(status_line(None, false), "Dostępne tylko w systemie Windows.");
        assert_eq!(status_line(None, true), "Sprawdzanie…");
        assert_eq!(
            status_line(Some(IntegrationStatus { folders: true, win_e: false }), true),
            "Otwieranie folderów: włączone · Win+E: wyłączone"
        );
    }
}
