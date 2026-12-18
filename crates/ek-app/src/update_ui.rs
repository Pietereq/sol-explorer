//! Updates: look for a newer release on GitHub (at start, then once a day, or on
//! demand), show a bar with "Zainstaluj", download the installer and hand over to it.
use crate::assets::icon;
use crate::theme::tokens;
use crate::workspace::Workspace;
use ek_core::update::{Release, REPO, latest_release_url, newer_than, parse_latest};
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

fn set(s: UpdateState) {
    SHARED.lock().unwrap().state = s;
}

/// Short status line for the settings page.
pub fn status_text(s: &UpdateState) -> String {
    match s {
        UpdateState::Idle => "Jeszcze nie sprawdzano.".into(),
        UpdateState::Checking => "Sprawdzam…".into(),
        UpdateState::UpToDate => "Masz najnowszą wersję.".into(),
        UpdateState::Available(r) => format!("Dostępna wersja {}.", r.version),
        UpdateState::Downloading(r) => format!("Pobieram wersję {}…", r.version),
        UpdateState::Failed(e) => format!("Nie udało się sprawdzić: {e}"),
    }
}

impl Workspace {
    /// At start and once a day (when turned on in settings).
    pub fn auto_check_updates(&mut self, cx: &mut Context<Self>) {
        if !self.settings.check_updates || !(ek_core::update::has_repo() || std::env::var_os("EK_UPDATE_URL").is_some()) {
            return;
        }
        let due = SHARED.lock().unwrap().last_check.is_none_or(|t| t.elapsed() >= EVERY);
        if due {
            self.check_updates(cx);
        }
    }

    pub fn check_updates(&mut self, cx: &mut Context<Self>) {
        // EK_UPDATE_URL: test address for the release info (a local file:// works too).
        let test_url = std::env::var("EK_UPDATE_URL").ok();
        if !ek_core::update::has_repo() && test_url.is_none() {
            set(UpdateState::Failed("ta kopia jest zbudowana lokalnie; aktualizacje mają wersje z instalatora".into()));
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

    /// Download the installer, start it and quit (it restarts the new version).
    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        let UpdateState::Available(r) = state() else { return };
        set(UpdateState::Downloading(r.clone()));
        cx.notify();
        let rel = r.clone();
        let task = cx.background_spawn(async move {
            let dir = std::env::temp_dir().join("SolExplorer-aktualizacja");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let file = dir.join(&rel.installer_name);
            ek_shell::update::download(&rel.installer_url, &file)?;
            ek_shell::update::run_installer(&file)
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            match task.await {
                Ok(()) => {
                    let _ = cx.update(|cx: &mut App| cx.quit());
                }
                Err(e) => {
                    set(UpdateState::Available(r));
                    let _ = this.update(cx, |ws, cx| {
                        ws.warnings.push(format!("Aktualizacja się nie udała: {e}"));
                        cx.notify();
                    });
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
                    format!("Pobieram Sol Explorer {v}… program uruchomi się ponownie sam.")
                } else {
                    format!("Dostępna nowa wersja Sol Explorer: {v} (masz {CURRENT}).")
                }))
                .when(!busy, |d| {
                    d.when(!page.is_empty(), |d| {
                        d.child(btn("upd-notes", "Co nowego", false).on_click(move |_, _, cx| cx.open_url(&page)))
                    })
                    .child(btn("upd-later", "Później", false).on_click(cx.listener(move |_, _, _, cx| {
                        SHARED.lock().unwrap().dismissed = Some(v.clone());
                        cx.notify();
                    })))
                    .child(btn("upd-install", "Zainstaluj", true).on_click(cx.listener(|ws, _, _, cx| ws.install_update(cx))))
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
