//! Overlays: job progress, warnings, confirmation dialog, context menu, status bar, tooltips.
use crate::a11y::{Accessible, toggled};
use crate::anim;
use crate::theme::{Elevation, Raised, tokens};
use crate::workspace::{Workspace, elements};
use ek_core::format_size;
use gpui::{
    AnyElement, AnyView, App, Context, SharedString, Window, anchored, deferred, div, prelude::*,
    px, relative,
};
use std::path::PathBuf;

struct Tip(SharedString);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .px_2()
            .py_1()
            .rounded(t.radius)
            .bg(t.bg_elevated)
            .border_1()
            .border_color(t.highlight)
            .text_color(t.text)
            .text_size(t.font_size * 0.9)
            .child(self.0.clone())
    }
}

pub fn tooltip(text: &'static str, cx: &mut App) -> AnyView {
    cx.new(|_| Tip(text.into())).into()
}

impl Workspace {
    pub fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let (count, loading) = self.active_view().map(|v| (v.visible.len(), v.loading)).unwrap_or((0, false));
        let sel = self.tabs.active_tab().selection.len();
        let mut text = format!("{count} {}", elements(count));
        if loading {
            text.push_str(ek_core::tr(" · wczytywanie…", " · loading…"));
        }
        if self.scanning > 0 {
            text.push_str(ek_core::tr(" · sprawdzanie nazw w folderze docelowym…", " · checking names at the destination…"));
        }
        if sel > 0 {
            text.push_str(&ek_core::trf!(" · zaznaczono {sel}", " · {sel} selected"));
        }
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.spacing)
            .h(t.row_height)
            .px(t.spacing * 1.5)
            .border_t_1()
            .border_color(t.border)
            .text_size(t.font_size * 0.88)
            .text_color(t.text_muted)
            .child(div().id("status-text").says(gpui::Role::Status, text.clone()).child(text))
            .when_some(self.rename_error.clone().filter(|_| self.renaming.is_some()), |d, e| {
                d.child(div().text_color(t.danger).child(e))
            })
    }

    pub fn render_jobs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.job_list.is_empty() {
            return None;
        }
        let t = tokens(cx).clone();
        let bottom = t.row_height + t.spacing;
        let panel = div()
                .absolute()
                .bottom(bottom)
                .right(t.spacing * 2.)
                .w(px(320.))
                .flex()
                .flex_col()
                .gap(t.sp_half())
                .children(self.job_list.iter().map(|j| {
                    let id = j.id;
                    let running = j.finished_at.is_none();
                    // Finished, but not everything made it.
                    let gaps = !running && !j.cancelled && j.issues.len() > j.skipped;
                    let report = !running && !j.issues.is_empty() && (j.error.is_none() || j.issues.len() > 1);
                    let failed = j.error.is_some() && !j.cancelled && !running;
                    let frac = match j.total {
                        Some(total) if total > 0 => (j.done as f32 / total as f32).min(1.0),
                        _ if j.finished_at.is_some() => 1.0,
                        _ => 0.0,
                    };
                    let detail = match (j.total, &j.error, j.finished_at) {
                        (_, Some(e), _) => e.clone(),
                        (_, None, Some(_)) if gaps => {
                            let n = j.issues.len();
                            ek_core::trf!("Gotowe, ale z pominięciami ({n})", "Done, but with gaps ({n})")
                        }
                        (_, None, Some(end)) => job_summary(j.done, end.duration_since(j.started_at)),
                        _ if j.paused => ek_core::trf!("Wstrzymano · {} · {}", "Paused · {} · {}", format_size(j.done), j.current),
                        (Some(total), _, _) => format!("{} z {} · {}", format_size(j.done), format_size(total), j.current),
                        (None, _, _) => j.current.clone(),
                    };
                    let head = div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(div().flex_1().truncate().child(j.label.clone()))
                        .when(running, |d| {
                            d.child(
                                crate::modal::link(SharedString::from(format!("job-pause-{id}")), if j.paused { ek_core::tr("Wznów", "Resume") } else { ek_core::tr("Pauza", "Pause") }, &t)
                                    .on_click(cx.listener(move |ws, _, _, cx| ws.toggle_pause(id, cx))),
                            )
                            .child(
                                crate::modal::link(SharedString::from(format!("job-cancel-{id}")), ek_core::tr("Anuluj", "Cancel"), &t)
                                    .on_click(cx.listener(move |ws, _, _, cx| {
                                        if let Some(run) = ws.job_list.iter().find(|j| j.id == id).and_then(|j| j.extract.as_ref()) {
                                            run.cancel.cancel();
                                        } else {
                                            ws.jobs.set_paused(id, false);
                                            ws.jobs.cancel(id);
                                        }
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(report, |d| {
                            d.child(
                                crate::modal::link(SharedString::from(format!("job-report-{id}")), ek_core::tr("Raport", "Report"), &t)
                                    .on_click(cx.listener(move |ws, _, _, cx| ws.open_report(id, cx))),
                            )
                        })
                        .when(gaps && !failed, |d| {
                            d.child(
                                crate::modal::link(SharedString::from(format!("job-ok-{id}")), "×", &t)
                                    .on_click(cx.listener(move |ws, _, _, cx| ws.dismiss_job(id, cx))),
                            )
                        })
                        .when(failed, |d| {
                            d.child(
                                crate::modal::link(SharedString::from(format!("job-retry-{id}")), ek_core::tr("Spróbuj ponownie", "Try again"), &t)
                                    .on_click(cx.listener(move |ws, _, _, cx| ws.retry_job(id, cx))),
                            )
                            .child(
                                crate::modal::link(SharedString::from(format!("job-dismiss-{id}")), "×", &t)
                                    .on_click(cx.listener(move |ws, _, _, cx| ws.dismiss_job(id, cx))),
                            )
                        });
                    // Programs holding the files: name them and offer to close them.
                    let lockers = failed.then(|| {
                        div().flex().flex_col().gap(px(4.)).children(j.lockers.iter().map(|l| {
                            let pid = l.pid;
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(t.font_size * 0.9)
                                .child(crate::assets::icon("lock", px(13.), t.danger))
                                .child(div().flex_1().truncate().child(ek_core::trf!("Używa: {}", "In use by: {}", l.name)))
                                .child(
                                    crate::modal::link(SharedString::from(format!("job-close-{id}-{pid}")), ek_core::tr("Zamknij", "Close"), &t)
                                        .on_click(cx.listener(move |ws, _, _, cx| ws.close_locker(id, pid, false, cx))),
                                )
                                .child(
                                    crate::modal::link(SharedString::from(format!("job-kill-{id}-{pid}")), ek_core::tr("Zakończ siłą", "End process"), &t)
                                        .on_click(cx.listener(move |ws, _, _, cx| ws.close_locker(id, pid, true, cx))),
                                )
                        }))
                    });
                    div()
                        .p(t.spacing)
                        .rounded(t.radius)
                        .bg(t.bg_elevated)
                        .border_1()
                        .raised(&t, Elevation::Mid)
                        .flex()
                        .flex_col()
                        .gap(t.sp_half())
                        .child(head)
                        .child(div().id(SharedString::from(format!("job-bar-{id}"))).says(gpui::Role::ProgressIndicator, format!("{}: {detail}", j.label)).aria_numeric_value((frac * 100.) as f64).aria_min_numeric_value(0.).aria_max_numeric_value(100.).h(px(4.)).w_full().rounded_full().bg(t.border).child(
                            div()
                                .h_full()
                                .w(relative(frac))
                                .rounded_full()
                                .bg(if failed || gaps { t.danger } else if j.paused { t.text_muted } else { t.accent }),
                        ))
                        .child(div().text_size(t.font_size * 0.85).text_color(t.text_muted).when(!failed, |d| d.truncate()).child(detail))
                        .children(lockers)
                }));
        // Slides up from the bottom edge when the first job appears.
        Some(anim::enter(panel, anim::id("jobs-panel", 0), &t, anim::PANEL, move |d, v| {
            d.bottom(bottom - px(anim::remaining(v, 24.))).opacity(anim::fade(v, 0.))
        }))
    }

    fn open_report(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(j) = self.job_list.iter().find(|j| j.id == id) {
            self.report = Some(crate::workspace::Report { label: j.label.clone(), issues: j.issues.clone() });
            cx.notify();
        }
    }

    /// What an operation left out, item by item.
    pub fn render_report(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::modal::{Btn, actions, button, modal, title};
        /// Rows drawn; "Copy" always takes the whole list.
        const SHOWN: usize = 300;
        let r = self.report.as_ref()?;
        let t = tokens(cx).clone();
        let n = r.issues.len();
        let rest = n.saturating_sub(SHOWN);
        let body = div()
            .flex()
            .flex_col()
            .gap(t.spacing)
            .child(title(ek_core::trf!("Pominięte elementy: {n}", "Items left out: {n}"), &t))
            .child(div().text_color(t.text_muted).child(r.label.clone()))
            .child(
                div()
                    .id("report-list")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(r.issues.iter().take(SHOWN).map(|i| {
                        div().px(t.spacing).py(px(4.)).rounded(t.radius).bg(t.hover).text_size(t.font_size * 0.92).child(i.clone())
                    }))
                    .when(rest > 0, |d| d.child(ek_core::trf!("…i jeszcze {rest}", "…and {rest} more"))),
            )
            .child(
                actions()
                    .child(button("report-copy", ek_core::tr("Kopiuj listę", "Copy list"), Btn::Plain, &t).on_click(cx.listener(|ws, _, _, cx| {
                        if let Some(r) = &ws.report {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(r.issues.join("\r\n")));
                        }
                    })))
                    .child(button("report-close", ek_core::tr("Zamknij", "Close"), Btn::Primary, &t).on_click(cx.listener(|ws, _, _, cx| {
                        ws.report = None;
                        cx.notify();
                    }))),
            );
        Some(modal("report", 1, px(600.), &t, ek_core::trf!("Pominięte elementy: {n}", "Items left out: {n}"), body))
    }

    pub fn render_warnings(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let w = self.warnings.last()?.clone();
        let t = tokens(cx).clone();
        let top = t.row_height * 2.;
        let toast_key = anim::key((self.warnings.len(), &w));
        let toast = div()
                .id("warn-toast")
                .says(gpui::Role::Alert, w.clone())
                .absolute()
                .top(top)
                .left(relative(0.3))
                .right(relative(0.3))
                .p(t.spacing)
                .rounded(t.radius)
                .bg(t.bg_elevated)
                .border_1()
                .border_color(if self.good_news.as_ref() == Some(&w) { t.accent } else { t.danger })
                .when(t.glass, |d| d.shadow(t.glass_shadows(Elevation::Mid)))
                .when(!t.glass, |d| d.shadow_lg())
                .flex()
                .gap(t.spacing)
                .child(div().flex_1().child(w))
                .child(
                    div()
                        .id("warn-close")
                        .control(gpui::Role::Button, ek_core::tr("Zamknij komunikat", "Close message"), &t)
                        .cursor_pointer()
                        .text_color(t.text_muted)
                        .hover(|s| s.text_color(t.text))
                        .child("×")
                        .on_click(cx.listener(|ws, _, _, cx| {
                            ws.warnings.pop();
                            cx.notify()
                        })),
                );
        // Each new warning slides down from above.
        Some(anim::enter(toast, anim::id("warn-toast", toast_key), &t, anim::TOAST, move |d, v| {
            d.top(top - px(anim::remaining(v, 16.))).opacity(anim::fade(v, 0.))
        }))
    }

    /// One clashing item: the incoming and the existing one side by side, with size
    /// and date, like the Windows dialog. Asked one at a time (or once for the rest).
    pub fn render_conflict(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::modal::{Btn, actions, button, modal, title};
        use crate::workspace::ConflictChoice as C;
        use ek_core::conflict::Age;
        let c = self.conflict.as_ref()?;
        let clash = c.plan.clashes.get(c.cursor)?;
        let t = tokens(cx).clone();
        let total = c.plan.clashes.len();
        let name = clash.target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = clash.target.parent().map(crate::platform::display_name).unwrap_or_default();
        let noun = if clash.target_info.is_dir { "Folder" } else { ek_core::tr("Plik", "File") };
        let heading = ek_core::trf!("{noun} „{name}” już istnieje w „{dir}”", "{noun} “{name}” already exists in “{dir}”");
        let age = clash.age();
        let line = |what: &'static str, info: &ek_core::conflict::Info, note: Option<&'static str>| {
            let when = info
                .modified
                .map(|m| chrono::DateTime::<chrono::Local>::from(m).format(ek_core::date_format()).to_string())
                .unwrap_or_default();
            let size = if info.is_dir { "folder".to_string() } else { ek_core::format_size(info.size) };
            div()
                .flex()
                .flex_col()
                .p(t.spacing)
                .rounded(t.radius)
                .bg(t.hover)
                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(what))
                .child(div().text_color(t.text_muted).child(format!("{size} · {when}")))
                .when_some(note, |d, n| d.child(div().text_color(t.accent).child(n)))
        };
        let (new_note, old_note) = match age {
            Age::Newer => (Some(ek_core::tr("nowszy", "newer")), Some(ek_core::tr("starszy", "older"))),
            Age::Older => (Some(ek_core::tr("starszy", "older")), Some(ek_core::tr("nowszy", "newer"))),
            Age::Same => (Some(ek_core::tr("ta sama data", "same date")), None),
            Age::Unknown => (None, None),
        };
        let pick = |id: &'static str, label: &'static str, kind: Btn, choice: C| {
            button(id, label, kind, &t).on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(choice, cx)))
        };
        let all = c.apply_all;
        let remaining = total - c.cursor;
        let body = div()
            .flex()
            .flex_col()
            .gap(t.spacing)
            .child(title(heading.clone(), &t))
            .child(line(ek_core::tr("Nowy (kopiowany / przenoszony)", "New (being copied or moved)"), &clash.src_info, new_note))
            .child(line(ek_core::tr("Istniejący", "Existing"), &clash.target_info, old_note))
            .child(
                div()
                    .text_size(t.font_size * 0.9)
                    .text_color(t.text_muted)
                    .child(ek_core::tr("„Zastąp” przenosi stary element do Kosza, więc można go odzyskać.", "“Replace” moves the old item to the Recycle Bin, so you can get it back.")),
            )
            .when(remaining > 1, |d| {
                d.child(
                    div()
                        .id("conf-all")
                        .control(gpui::Role::CheckBox, ek_core::trf!("Zastosuj do wszystkich pozostałych konfliktów ({remaining})", "Apply to all remaining conflicts ({remaining})"), &t)
                        .aria_toggled(toggled(all))
                        .flex()
                        .items_center()
                        .gap(t.spacing)
                        .cursor_pointer()
                        .on_click(cx.listener(|ws, _, _, cx| ws.toggle_conflict_all(cx)))
                        .child(
                            div()
                                .size(t.font_size * 1.2)
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .rounded(t.radius / 2.)
                                .border_1()
                                .border_color(if all { t.accent } else { t.border })
                                .when(all, |d| d.bg(t.accent).text_color(t.accent_text))
                                .child(if all { "✓" } else { "" }),
                        )
                        .child(ek_core::trf!("Zastosuj do wszystkich pozostałych konfliktów ({remaining})", "Apply to all remaining conflicts ({remaining})")),
                )
            })
            .child(
                actions()
                    .child(pick("conf-cancel", ek_core::tr("Anuluj", "Cancel"), Btn::Plain, C::Cancel))
                    .child(pick("conf-both", ek_core::tr("Zachowaj oba", "Keep both"), Btn::Plain, C::KeepBoth))
                    .child(pick("conf-skip", ek_core::tr("Pomiń", "Skip"), Btn::Plain, C::Skip))
                    .child(pick("conf-newer", ek_core::tr("Tylko nowsze", "Newer only"), Btn::Plain, C::IfNewer))
                    .child(pick("conf-replace", ek_core::tr("Zastąp", "Replace"), Btn::Primary, C::Replace)),
            );
        Some(modal("conflict", anim::key(c.cursor), px(520.), &t, heading, body))
    }

    /// Shown while another program's file dialog waits for our choice.
    pub fn render_pick_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let req = self.pick.as_ref()?;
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
        let title = if req.title.is_empty() { ek_core::tr("okna wyboru pliku", "the file dialog").to_string() } else { ek_core::trf!("„{}”", "“{}”", req.title) };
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
                .child(crate::assets::icon("folder-open", px(15.), t.accent))
                .child(div().flex_1().truncate().child(ek_core::trf!("Wybierz plik lub folder dla {title} — kliknij dwa razy plik albo użyj przycisków.", "Pick a file or folder for {title}: double-click a file or use the buttons.")))
                .child(btn("pick-cancel", ek_core::tr("Anuluj", "Cancel"), false).on_click(cx.listener(|ws, _, _, cx| ws.cancel_pick(cx))))
                .child(btn("pick-folder", ek_core::tr("Ten folder", "This folder"), false).on_click(cx.listener(|ws, _, _, cx| ws.pick_this_folder(cx))))
                .child(btn("pick-sel", ek_core::tr("Wybierz zaznaczone", "Pick selected"), true).on_click(cx.listener(|ws, _, _, cx| ws.pick_selected(cx))))
                .into_any_element(),
        )
    }

    pub fn render_confirm(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.confirm.as_ref()?;
        let t = tokens(cx).clone();
        let confirm_key = anim::key(&c.text);
        let button = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .control(gpui::Role::Button, label, &t)
                .px(t.spacing * 1.5)
                .py(t.sp_half())
                .rounded(t.radius)
                .cursor_pointer()
                .when(primary, |d| d.bg(t.danger).text_color(t.accent_text))
                .when(!primary, |d| d.bg(t.hover))
                .when(t.glass, |d| d.border_1().border_color(t.highlight))
                .child(label)
        };
        let dialog = div()
                        .id("confirm-card")
                        .says(gpui::Role::AlertDialog, c.text.clone())
                        .w(px(380.))
                        .p(t.spacing * 2.)
                        .rounded(t.radius * 1.5)
                        .bg(t.bg_elevated)
                        .border_1()
                        .raised(&t, Elevation::High)
                        .flex()
                        .flex_col()
                        .gap(t.spacing * 2.)
                        .child(c.text.clone())
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(t.spacing)
                                .child(button("confirm-no", ek_core::tr("Anuluj", "Cancel"), false).on_click(cx.listener(|ws, _, _, cx| {
                                    ws.confirm = None;
                                    cx.notify()
                                })))
                                .child(button("confirm-yes", ek_core::tr("Usuń", "Delete"), true).on_click(cx.listener(|ws, _, _, cx| ws.confirm_yes(cx)))),
                        );
        // Dialog: drops in a few px and fades; the dimmed backdrop fades with it.
        let dialog = anim::enter(dialog, anim::id("confirm-dialog", confirm_key), &t, anim::DIALOG, |d, v| {
            d.mt(px(-anim::remaining(v, 10.))).opacity(anim::fade(v, 0.2))
        });
        let scrim = div()
            .absolute()
            .inset_0()
            .bg(gpui::black().opacity(0.35))
            .flex()
            .items_center()
            .justify_center()
            .child(dialog);
        Some(anim::enter(scrim, anim::id("confirm-scrim", confirm_key), &t, anim::DIALOG, |d, v| {
            d.bg(gpui::black().opacity(0.35 * v))
        }))
    }

    pub fn render_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.menu.as_ref()?;
        let t = tokens(cx).clone();
        let has_sel = !m.paths.is_empty();
        let paths = m.paths.clone();
        let pos = m.position;
        let screen = crate::platform::to_screen(window, pos);
        let hwnd = crate::platform::hwnd(window);
        let item = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .control(gpui::Role::MenuItem, label, &t)
                .px(t.spacing)
                .h(t.row_height)
                .flex()
                .items_center()
                .rounded(t.radius / 1.5)
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .child(label)
        };
        let menu_key = anim::key((f32::from(pos.x).to_bits(), f32::from(pos.y).to_bits(), has_sel));
        let sep = || div().my(px(3.)).h(px(1.)).bg(t.border);
        let mut col = div()
            .id("ctx-menu")
            .role(gpui::Role::Menu)
            .w(px(230.))
            .p(t.sp_half())
            .rounded(t.radius)
            .bg(t.bg_elevated)
            .border_1()
            .raised(&t, Elevation::High)
            .flex()
            .flex_col()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if has_sel {
            col = col
                .child(item("m-open", ek_core::tr("Otwórz", "Open")).on_click(cx.listener(|ws, _, w, cx| {
                    ws.menu = None;
                    w.dispatch_action(Box::new(crate::actions::OpenSelected), cx);
                })))
                .child(item("m-tab", ek_core::tr("Otwórz w nowej karcie", "Open in new tab")).on_click(cx.listener({
                    let p = paths.clone();
                    move |ws, _, _, cx| {
                        ws.menu = None;
                        for d in p.iter().filter(|d| d.is_dir()) {
                            ws.open_tab(d.clone(), cx);
                        }
                    }
                })))
                .child(sep())
                .child(item("m-cut", ek_core::tr("Wytnij", "Cut")).on_click(cx.listener(|ws, _, _, cx| {
                    ws.menu = None;
                    ws.copy(true, cx);
                    cx.notify()
                })))
                .child(item("m-copy", ek_core::tr("Kopiuj", "Copy")).on_click(cx.listener(|ws, _, _, cx| {
                    ws.menu = None;
                    ws.copy(false, cx);
                    cx.notify()
                })));
        }
        col = col
            .child(item("m-path", ek_core::tr("Kopiuj ścieżkę", "Copy path")).on_click(cx.listener(|ws, _, _, cx| {
                ws.menu = None;
                ws.copy_paths(cx);
                cx.notify()
            })))
            .child(item("m-term", ek_core::tr("Otwórz terminal tutaj", "Open terminal here")).on_click(cx.listener(|ws, _, _, cx| {
                ws.menu = None;
                ws.open_terminal_here(cx);
                cx.notify()
            })));
        col = col.child(item("m-paste", ek_core::tr("Wklej", "Paste")).on_click(cx.listener(|ws, _, _, cx| {
            ws.menu = None;
            ws.paste(cx)
        })));
        if has_sel {
            col = col
                .child(item("m-rename", ek_core::tr("Zmień nazwę", "Rename")).on_click(cx.listener(|ws, _, w, cx| {
                    ws.menu = None;
                    ws.begin_rename(w, cx)
                })))
                .child(item("m-delete", ek_core::tr("Usuń", "Delete")).on_click(cx.listener(|ws, _, _, cx| {
                    ws.menu = None;
                    ws.delete(false, cx)
                })))
                .child(item("m-size", ek_core::tr("Policz rozmiar", "Calculate size")).on_click(cx.listener({
                    let p = paths.clone();
                    move |ws, _, _, cx| {
                        ws.menu = None;
                        ws.compute_sizes_now(p.iter().filter(|d| d.is_dir()).cloned().collect());
                        cx.notify()
                    }
                })))
                .children(self.render_tool_items(&paths, &t, cx))
                .child(sep())
                .child(self.render_tag_row(paths.clone(), &t, cx));
        } else {
            col = col
                .child(item("m-new", ek_core::tr("Nowy folder", "New folder")).on_click(cx.listener(|ws, _, _, cx| {
                    ws.menu = None;
                    ws.new_folder(cx)
                })))
                .child(item("m-refresh", ek_core::tr("Odśwież", "Refresh")).on_click(cx.listener(|ws, _, _, cx| {
                    ws.menu = None;
                    ws.refresh(cx)
                })))
                .child(sep())
                .children(self.render_view_menu_items(f32::from(pos.x) > f32::from(window.viewport_size().width) - 460., &t, cx));
        }
        let props: Vec<PathBuf> = if has_sel { paths.clone() } else { vec![self.current_dir()] };
        let shell_paths = props.clone();
        col = col
            .child(sep())
            .child(item("m-props", ek_core::tr("Właściwości", "Properties")).on_click(cx.listener(move |ws, _, _, cx| {
                ws.menu = None;
                ek_shell::reveal_properties(&props);
                cx.notify()
            })))
            .child(item("m-shell", ek_core::tr("Więcej opcji Windows…", "More Windows options…")).on_click(cx.listener(move |ws, _, _, cx| {
                ws.menu = None;
                if let Some(h) = hwnd {
                    // Modal menu loop: run it from the main loop, not inside this click dispatch.
                    let paths = shell_paths.clone();
                    cx.spawn(async move |_, _| ek_shell::show_shell_menu(h, &paths, screen)).detach();
                }
                cx.notify()
            })));
        // Fade + short drop from the cursor (GPUI can't scale a div; the slide reads as "opening").
        let col = anim::enter(col, anim::id("ctx-menu-anim", menu_key), &t, anim::MENU, |d, v| {
            d.mt(px(-anim::remaining(v, 6.))).opacity(anim::fade(v, 0.))
        });
        Some(deferred(anchored().position(pos).snap_to_window_with_margin(px(8.)).child(col)).with_priority(1).into_any_element())
    }
}

/// "Skopiowano 1,2 GB w 8 s (150 MB/s)" style summary of a finished job.
pub fn job_summary(bytes: u64, took: std::time::Duration) -> String {
    let secs = took.as_secs_f64();
    let time = if secs < 1.0 { ek_core::tr("mniej niż sekundę", "under a second").to_string() } else if secs < 90.0 { format!("{:.0} s", secs) } else { format!("{:.0} min", secs / 60.0) };
    if bytes == 0 {
        return ek_core::trf!("Gotowe w {time}", "Done in {time}");
    }
    let speed = if secs >= 0.5 { format!(" ({}/s)", format_size((bytes as f64 / secs) as u64)) } else { String::new() };
    ek_core::trf!("Gotowe: {} w {time}{speed}", "Done: {} in {time}{speed}", format_size(bytes))
}

#[cfg(test)]
mod summary_tests {
    use super::job_summary;
    use std::time::Duration;

    #[test]
    fn summary_shows_size_time_and_speed() {
        let s = job_summary(1_000_000_000, Duration::from_secs(10));
        assert!(s.starts_with("Gotowe: "), "{s}");
        assert!(s.contains("w 10 s"), "{s}");
        assert!(s.contains("/s)"), "{s}");
        assert_eq!(job_summary(0, Duration::from_millis(300)), "Gotowe w mniej niż sekundę");
        assert!(!job_summary(5, Duration::from_millis(100)).contains("/s"), "no speed for instant jobs");
    }
}
