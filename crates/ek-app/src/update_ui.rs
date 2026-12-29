//! Updates: look for a newer release on GitHub (at start, then once a day, or on
//! demand), show a bar with "Zainstaluj", download the installer and hand over to it.
use crate::a11y::Accessible;
use crate::assets::icon;
use crate::theme::tokens;
use crate::workspace::Workspace;
use ek_core::update::{Release, REPO, latest_release_url, newer_than, parse_latest};
use ek_core::{tr, trf};
use gpui::{AnyElement, App, Context, div, prelude::*, px};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const EVERY: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading(Release),
    Failed(String),
}

struct Shared {
    state: UpdateState,
    last_check: Option<Instant>,
    /// "Później" hides the bar for this version until the next start.
    dismissed: Option<String>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { state: UpdateState::Idle, last_check: None, dismissed: None });

pub fn state() -> UpdateState {
    SHARED.lock().unwrap().state.clone()
}

/// Test address for the release info (a local file:// works too); never in releases,
/// where it would let another program choose what gets installed.
fn test_url() -> Option<String> {
    if cfg!(debug_assertions) { std::env::var("EK_UPDATE_URL").ok() } else { None }
}

/// Is any window working on files? The installer ends the program at once.
/// Call it outside of window updates.
fn files_busy(cx: &App) -> bool {
    cx.windows().into_iter().filter_map(|w| w.downcast::<Workspace>()).any(|w| w.read(cx).is_ok_and(Workspace::busy))
}

fn set(s: UpdateState) {
    SHARED.lock().unwrap().state = s;
}

/// Short status line for the settings page.
pub fn status_text(s: &UpdateState) -> String {
    match s {
        UpdateState::Idle => ek_core::tr("Jeszcze nie sprawdzano.", "Not checked yet.").into(),
        UpdateState::Checking => ek_core::tr("Sprawdzam…", "Checking…").into(),
        UpdateState::UpToDate => ek_core::tr("Masz najnowszą wersję.", "You have the latest version.").into(),
        UpdateState::Available(r) => ek_core::trf!("Dostępna wersja {}.", "Version {} is available.", r.version),
        UpdateState::Downloading(r) => ek_core::trf!("Pobieram wersję {}…", "Downloading version {}…", r.version),
        UpdateState::Failed(e) => ek_core::trf!("Nie udało się sprawdzić: {e}", "Could not check: {e}"),
    }
}

impl Workspace {
    /// At start and once a day (when turned on in settings).
    pub fn auto_check_updates(&mut self, cx: &mut Context<Self>) {
        if !self.settings.check_updates || !(ek_core::update::has_repo() || test_url().is_some()) {
            return;
        }
        let due = SHARED.lock().unwrap().last_check.is_none_or(|t| t.elapsed() >= EVERY);
        if due {
            self.check_updates(cx);
        }
    }

    pub fn check_updates(&mut self, cx: &mut Context<Self>) {
        let test_url = test_url();
        if !ek_core::update::has_repo() && test_url.is_none() {
            set(UpdateState::Failed(ek_core::tr("ta kopia jest zbudowana lokalnie; aktualizacje mają wersje z instalatora", "this copy was built locally; versions from the installer get updates").into()));
            cx.notify();
            return;
        }
        {
            let mut s = SHARED.lock().unwrap();
            if matches!(s.state, UpdateState::Checking | UpdateState::Downloading(_)) {
                return;
            }
            s.state = UpdateState::Checking;
            s.last_check = Some(Instant::now());
        }
        cx.notify();
        let url = test_url.unwrap_or_else(|| latest_release_url(REPO));
        let task = cx.background_spawn(async move {
            let body = ek_shell::update::http_get(&url)?;
            Ok::<_, String>(newer_than(CURRENT, parse_latest(&body)))
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            let res = task.await;
            set(match res {
                Ok(Some(r)) => UpdateState::Available(r),
                Ok(None) => UpdateState::UpToDate,
                Err(e) => UpdateState::Failed(e),
            });
            let _ = this.update(cx, |ws, cx| {
                // The settings page shows the result too.
                if let Some(p) = ws.settings_page.clone() {
                    p.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            });
        }));
    }

    /// Download the installer, check it, start it and quit (it restarts the new
    /// version). Never while files are being copied: the installer ends the program.
    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        let UpdateState::Available(r) = state() else { return };
        if self.busy() {
            return self.warn(tr("Poczekaj, aż skończą się operacje na plikach, i wtedy zainstaluj.", "Wait for the file operations to finish, then install."), cx);
        }
        if test_url().is_none() && !r.installer_url.starts_with(&format!("https://github.com/{REPO}/")) {
            return self.warn(tr("Aktualizacja wskazuje na nieznany adres i nie została pobrana.", "The update points to an unknown address and was not downloaded."), cx);
        }
        set(UpdateState::Downloading(r.clone()));
        cx.notify();
        let rel = r.clone();
        let fetch = cx.background_spawn(async move {
            let dir = std::env::temp_dir().join("SolExplorer-aktualizacja");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let file = dir.join(&rel.installer_name);
            ek_shell::update::download(&rel.installer_url, &file)?;
            Ok::<_, String>((file, rel.sha256))
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            let result = match fetch.await {
                Ok((file, sha256)) => {
                    // Something may have been started during the download, in any window.
                    while cx.update(|cx| files_busy(cx)) {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                    }
                    // Checked right before it runs, not when it was downloaded.
                    cx.background_spawn(async move {
                        ek_core::update::verify_file(&file, &sha256)?;
                        ek_shell::update::run_installer(&file)
                    })
                    .await
                }
                Err(e) => Err(e),
            };
            match result {
                Ok(()) => {
                    let _ = cx.update(|cx: &mut App| cx.quit());
                }
                Err(e) => {
                    ek_core::log::write(&format!("update: {e}"));
                    set(UpdateState::Available(r));
                    let _ = this.update(cx, |ws, cx| ws.warn(trf!("Aktualizacja się nie udała: {e}", "The update failed: {e}"), cx));
                }
            }
        }));
    }

    /// Bar above the status bar while a new version waits.
    pub fn render_update_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let st = state();
        let (r, busy) = match &st {
            UpdateState::Available(r) => (r.clone(), false),
            UpdateState::Downloading(r) => (r.clone(), true),
            _ => return None,
        };
        let v = r.version.to_string();
        if SHARED.lock().unwrap().dismissed.as_deref() == Some(v.as_str()) && !busy {
            return None;
        }
        let t = tokens(cx).clone();
        let btn = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .control(gpui::Role::Button, label, &t)
                .px(t.spacing)
                .h(px(24.))
                .flex()
                .items_center()
                .rounded(t.radius)
                .cursor_pointer()
                .when(primary, |d| d.bg(t.accent).text_color(t.accent_text))
                .when(!primary, |d| d.hover(|s| s.bg(t.hover)))
                .child(label)
        };
        let page = r.page_url.clone();
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(t.spacing)
                .mx(t.sp_half())
                .mb(t.sp_half())
                .px(t.spacing)
                .py(px(6.))
                .rounded(t.radius)
                .bg(t.bg_elevated)
                .border_1()
                .border_color(t.accent)
                .child(icon("refresh-cw", px(15.), t.accent))
                .child(div().flex_1().child(if busy {
                    ek_core::trf!("Pobieram Sol Explorer {v}… program uruchomi się ponownie sam.", "Downloading Sol Explorer {v}… the program will restart by itself.")
                } else {
                    ek_core::trf!("Dostępna nowa wersja Sol Explorer: {v} (masz {CURRENT}).", "A new version of Sol Explorer is available: {v} (you have {CURRENT}).")
                }))
                .when(!busy, |d| {
                    d.when(!page.is_empty(), |d| {
                        d.child(btn("upd-notes", ek_core::tr("Co nowego", "What's new"), false).on_click(move |_, _, cx| cx.open_url(&page)))
                    })
                    .child(btn("upd-later", ek_core::tr("Później", "Later"), false).on_click(cx.listener(move |_, _, _, cx| {
                        SHARED.lock().unwrap().dismissed = Some(v.clone());
                        cx.notify();
                    })))
                    .child(btn("upd-install", ek_core::tr("Zainstaluj", "Install"), true).on_click(cx.listener(|ws, _, _, cx| ws.install_update(cx))))
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_version_parses_and_status_reads_well() {
        assert!(ek_core::update::Version::parse(CURRENT).is_some());
        assert_eq!(status_text(&UpdateState::UpToDate), "Masz najnowszą wersję.");
    }
}
