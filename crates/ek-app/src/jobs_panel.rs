//! Overlays: job progress, warnings, confirmation dialog, context menu, status bar, tooltips.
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
            text.push_str(" · wczytywanie…");
        }
        if sel > 0 {
            text.push_str(&format!(" · zaznaczono {sel}"));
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
            .child(text)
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
                    let frac = match j.total {
                        Some(total) if total > 0 => (j.done as f32 / total as f32).min(1.0),
                        _ if j.finished_at.is_some() => 1.0,
                        _ => 0.0,
                    };
                    let detail = match (j.total, &j.error) {
                        (_, Some(e)) => e.clone(),
                        _ if j.finished_at.is_some() => "Gotowe".into(),
                        (Some(total), _) => format!("{} z {} · {}", format_size(j.done), format_size(total), j.current),
                        (None, _) => j.current.clone(),
                    };
                    div()
                        .p(t.spacing)
                        .rounded(t.radius)
                        .bg(t.bg_elevated)
                        .border_1()
                        .raised(&t, Elevation::Mid)
                        .flex()
                        .flex_col()
                        .gap(t.sp_half())
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .child(j.label.clone())
                                .when(j.finished_at.is_none(), |d| {
                                    d.child(
                                        div()
                                            .id(SharedString::from(format!("job-cancel-{id}")))
                                            .px_1()
                                            .rounded(t.radius / 2.)
                                            .cursor_pointer()
                                            .text_color(t.text_muted)
                                            .hover(|s| s.bg(t.hover).text_color(t.text))
                                            .child("Anuluj")
                                            .on_click(cx.listener(move |ws, _, _, _| ws.jobs.cancel(id))),
                                    )
                                }),
                        )
                        .child(div().h(px(4.)).w_full().rounded_full().bg(t.border).child(
                            div().h_full().w(relative(frac)).rounded_full().bg(if j.error.is_some() { t.danger } else { t.accent }),
                        ))
                        .child(div().text_size(t.font_size * 0.85).text_color(t.text_muted).truncate().child(detail))
                }));
        // Slides up from the bottom edge when the first job appears.
        Some(anim::enter(panel, anim::id("jobs-panel", 0), &t, anim::PANEL, move |d, v| {
            d.bottom(bottom - px(anim::remaining(v, 24.))).opacity(anim::fade(v, 0.))
        }))
    }

    pub fn render_warnings(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let w = self.warnings.last()?.clone();
        let t = tokens(cx).clone();
        let top = t.row_height * 2.;
        let toast_key = anim::key((self.warnings.len(), &w));
        let toast = div()
                .absolute()
                .top(top)
                .left(relative(0.3))
                .right(relative(0.3))
                .p(t.spacing)
                .rounded(t.radius)
                .bg(t.bg_elevated)
                .border_1()
                .border_color(t.danger)
                .when(t.glass, |d| d.shadow(t.glass_shadows(Elevation::Mid)))
                .when(!t.glass, |d| d.shadow_lg())
                .flex()
                .gap(t.spacing)
                .child(div().flex_1().child(w))
                .child(
                    div()
                        .id("warn-close")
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

    pub fn render_confirm(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.confirm.as_ref()?;
        let t = tokens(cx).clone();
        let confirm_key = anim::key(&c.text);
        let button = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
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
                                .child(button("confirm-no", "Anuluj", false).on_click(cx.listener(|ws, _, _, cx| {
                                    ws.confirm = None;
                                    cx.notify()
                                })))
                                .child(button("confirm-yes", "Usuń", true).on_click(cx.listener(|ws, _, _, cx| ws.confirm_yes(cx)))),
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
                .child(item("m-open", "Otwórz").on_click(cx.listener(|ws, _, w, cx| {
                    ws.menu = None;
                    w.dispatch_action(Box::new(crate::actions::OpenSelected), cx);
                })))
                .child(item("m-tab", "Otwórz w nowej karcie").on_click(cx.listener({
                    let p = paths.clone();
                    move |ws, _, _, cx| {
                        ws.menu = None;
                        for d in p.iter().filter(|d| d.is_dir()) {
                            ws.open_tab(d.clone(), cx);
                        }
                    }
                })))
                .child(sep())
                .child(item("m-cut", "Wytnij").on_click(cx.listener(|ws, _, _, cx| {
                    ws.menu = None;
                    ws.copy(true);
                    cx.notify()
                })))
                .child(item("m-copy", "Kopiuj").on_click(cx.listener(|ws, _, _, cx| {
                    ws.menu = None;
                    ws.copy(false);
                    cx.notify()
                })));
        }
        col = col.child(item("m-paste", "Wklej").on_click(cx.listener(|ws, _, _, cx| {
            ws.menu = None;
            ws.paste(cx)
        })));
        if has_sel {
            col = col
                .child(item("m-rename", "Zmień nazwę").on_click(cx.listener(|ws, _, w, cx| {
                    ws.menu = None;
                    ws.begin_rename(w, cx)
                })))
                .child(item("m-delete", "Usuń").on_click(cx.listener(|ws, _, _, cx| {
                    ws.menu = None;
                    ws.delete(false, cx)
                })))
                .child(item("m-size", "Policz rozmiar").on_click(cx.listener({
                    let p = paths.clone();
                    move |ws, _, _, cx| {
                        ws.menu = None;
                        ws.compute_sizes_now(p.iter().filter(|d| d.is_dir()).cloned().collect());
                        cx.notify()
                    }
                })));
        } else {
            col = col
                .child(item("m-new", "Nowy folder").on_click(cx.listener(|ws, _, _, cx| {
                    ws.menu = None;
                    ws.new_folder(cx)
                })))
                .child(item("m-refresh", "Odśwież").on_click(cx.listener(|ws, _, _, cx| {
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
            .child(item("m-props", "Właściwości").on_click(cx.listener(move |ws, _, _, cx| {
                ws.menu = None;
                ek_shell::reveal_properties(&props);
                cx.notify()
            })))
            .child(item("m-shell", "Więcej opcji Windows…").on_click(cx.listener(move |ws, _, _, cx| {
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
