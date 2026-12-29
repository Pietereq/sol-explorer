//! Rename many files at once (F2 with several selected): template, find and
//! replace, letter case, with a live preview of every new name.

use crate::a11y::{Accessible, toggled};
use crate::modal::{Btn, actions, button, link, modal, title};
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{Tokens, tokens};
use crate::workspace::Workspace;
use ek_core::rename::{CaseMode, Planned, RenameItem, RenameRule, plan, run_steps, steps};
use gpui::{AnyElement, Context, Entity, Focusable, SharedString, Subscription, Window, div, prelude::*, px};
use std::collections::HashSet;
use std::path::PathBuf;

/// Items shown in the preview (the rest are renamed too).
const PREVIEW_ROWS: usize = 200;

pub struct BatchRename {
    items: Vec<RenameItem>,
    others: HashSet<String>,
    rule: RenameRule,
    planned: Vec<Planned>,
    template: Entity<TextInput>,
    find: Entity<TextInput>,
    replace: Entity<TextInput>,
    running: bool,
    _subs: Vec<Subscription>,
}

#[derive(Clone, Copy)]
enum Field {
    Template,
    Find,
    Replace,
}

impl Workspace {
    /// F2 with several items selected.
    pub(crate) fn open_batch_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.active_view() else { return };
        let sel: HashSet<PathBuf> = self.selected_paths().into_iter().collect();
        // Keep the on-screen order so {n} counts the way the list shows them.
        let items: Vec<RenameItem> = view
            .display_entries()
            .into_iter()
            .filter(|e| sel.contains(&*e.path))
            .map(|e| RenameItem { path: e.path.to_path_buf(), modified: e.modified, is_dir: e.is_dir() })
            .collect();
        if items.len() < 2 {
            return;
        }
        let others: HashSet<String> =
            view.all.iter().filter(|e| !sel.contains(&*e.path)).map(|e| e.name.to_string()).collect();
        let template = cx.new(|cx| TextInput::new(ek_core::tr("np. Wakacje {n}  ·  {name}  ·  {date}", "e.g. Holiday {n}  ·  {name}  ·  {date}"), cx));
        let find = cx.new(|cx| TextInput::new(ek_core::tr("Znajdź", "Find"), cx));
        let replace = cx.new(|cx| TextInput::new(ek_core::tr("Zamień na", "Replace with"), cx));
        let subs = vec![
            cx.subscribe_in(&template, window, |ws, _, ev, w, cx| ws.on_batch_input(Field::Template, ev, w, cx)),
            cx.subscribe_in(&find, window, |ws, _, ev, w, cx| ws.on_batch_input(Field::Find, ev, w, cx)),
            cx.subscribe_in(&replace, window, |ws, _, ev, w, cx| ws.on_batch_input(Field::Replace, ev, w, cx)),
        ];
        template.read(cx).focus_handle(cx).focus(window, cx);
        let mut b = BatchRename {
            items,
            others,
            rule: RenameRule::default(),
            planned: Vec::new(),
            template,
            find,
            replace,
            running: false,
            _subs: subs,
        };
        replan(&mut b);
        self.batch = Some(b);
        cx.notify();
    }

    fn on_batch_input(&mut self, field: Field, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.batch.as_mut() else { return };
        match ev {
            InputEvent::Changed(t) => {
                let t = t.to_string();
                match field {
                    Field::Template => b.rule.template = t,
                    Field::Find => b.rule.find = t,
                    Field::Replace => b.rule.replace = t,
                }
                replan(b);
            }
            InputEvent::Submit(_) => self.apply_batch_rename(window, cx),
            InputEvent::Cancel => self.close_batch_rename(window, cx),
            InputEvent::Blur => {}
        }
        cx.notify();
    }

    fn edit_rule(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut RenameRule)) {
        if let Some(b) = self.batch.as_mut() {
            f(&mut b.rule);
            replan(b);
        }
        cx.notify();
    }

    fn close_batch_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.batch = None;
        self.list_focus.focus(window, cx);
        cx.notify();
    }

    fn apply_batch_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.batch.as_mut() else { return };
        if b.running || !can_apply(&b.planned) {
            return;
        }
        b.running = true;
        let todo = steps(&b.planned);
        let dir = b.items.first().and_then(|i| i.path.parent()).map(PathBuf::from);
        cx.spawn_in(window, async move |this, cx| {
            let (errors, done) = cx
                .background_spawn(async move {
                    match run_steps(&todo) {
                        Ok(()) => (Vec::new(), todo),
                        Err(errors) => (errors, Vec::new()),
                    }
                })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.warnings.extend(errors);
                if !ws.labels.is_empty() && !done.is_empty() {
                    for (from, to) in &done {
                        ws.labels.moved(from, to);
                    }
                    ws.labels_changed(cx);
                }
                if !done.is_empty() {
                    let steps = done.iter().map(|(from, to)| ek_core::undo::Step::Move { now: to.clone(), before: from.clone() }).collect();
                    let group = ws.new_group();
                    ws.undo.push(group, ek_core::tr("Zbiorcza zmiana nazw", "Batch rename"), steps);
                }
                if let Some(d) = &dir {
                    ws.reload_dir(d, cx);
                }
                ws.close_batch_rename(window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn render_batch_rename(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let b = self.batch.as_ref()?;
        let t = tokens(cx).clone();
        let field = |label: &'static str, input: &Entity<TextInput>| {
            div()
                .flex()
                .items_center()
                .gap(t.spacing)
                .child(div().w(px(90.)).flex_none().text_color(t.text_muted).child(label))
                .child(div().flex_1().px(t.sp_half()).py(px(4.)).rounded(t.radius).bg(t.bg).border_1().border_color(t.border).child(input.clone()))
        };
        let rule = &b.rule;
        let case_pills = div().flex().gap(px(4.)).flex_wrap().children(CaseMode::ALL.into_iter().map(|c| {
            let on = rule.case == c;
            div()
                .id(SharedString::from(format!("br-case-{c:?}")))
                .control(gpui::Role::RadioButton, c.label(), &t)
                .aria_toggled(toggled(on))
                .px(t.spacing)
                .py(px(3.))
                .rounded(t.radius)
                .cursor_pointer()
                .when(on, |d| d.bg(t.accent).text_color(t.accent_text))
                .when(!on, |d| d.bg(t.hover))
                .child(c.label())
                .on_click(cx.listener(move |ws, _, _, cx| ws.edit_rule(cx, |r| r.case = c)))
        }));
        let stepper = |id: &'static str, label: &'static str, value: String, dec: fn(&mut RenameRule), inc: fn(&mut RenameRule)| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(div().text_color(t.text_muted).child(label))
                .child(link(SharedString::from(format!("{id}-dec")), "−", &t).on_click(cx.listener(move |ws, _, _, cx| ws.edit_rule(cx, dec))))
                .child(div().min_w(px(24.)).flex().justify_center().child(value))
                .child(link(SharedString::from(format!("{id}-inc")), "+", &t).on_click(cx.listener(move |ws, _, _, cx| ws.edit_rule(cx, inc))))
        };
        let toggle = |id: &'static str, label: &'static str, on: bool, f: fn(&mut RenameRule)| {
            div()
                .id(id)
                .control(gpui::Role::CheckBox, label, &t)
                .aria_toggled(toggled(on))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .child(crate::assets::icon(if on { "square-check-big" } else { "square" }, px(15.), if on { t.accent } else { t.text_muted }))
                .child(label)
                .on_click(cx.listener(move |ws, _, _, cx| ws.edit_rule(cx, f)))
        };
        let changed = b.planned.iter().filter(|p| p.changes()).count();
        let errors = b.planned.iter().filter(|p| p.new_name.is_err()).count();
        let rows = div().flex().flex_col().children(b.planned.iter().take(PREVIEW_ROWS).map(|p| preview_row(p, &t)));
        let more = b.planned.len().saturating_sub(PREVIEW_ROWS);
        let status = if errors > 0 {
            ek_core::trf!("Popraw {errors} {} zaznaczonych na czerwono", "Fix {errors} {} marked in red", if errors == 1 { ek_core::tr("nazwę", "name") } else { ek_core::tr("nazw", "names") })
        } else {
            ek_core::trf!("Zmieni się {changed} z {} nazw", "{changed} of {} names will change", b.planned.len())
        };
        let ok = can_apply(&b.planned) && !b.running;
        let body = div()
            .flex()
            .flex_col()
            .gap(t.spacing)
            .child(title(ek_core::trf!("Zmień nazwy {} elementów", "Rename {} items", b.items.len()), &t))
            .child(field(ek_core::tr("Szablon", "Template"), &b.template))
            .child(div().text_size(t.font_size * 0.85).text_color(t.text_muted).pl(px(98.)).child(ek_core::tr("{name} stara nazwa · {n} numer · {date} data modyfikacji · {ext} rozszerzenie", "{name} old name · {n} number · {date} date modified · {ext} extension")))
            .child(field(ek_core::tr("Znajdź", "Find"), &b.find))
            .child(field(ek_core::tr("Zamień na", "Replace with"), &b.replace))
            .child(div().flex().items_center().gap(t.spacing).child(div().w(px(90.)).text_color(t.text_muted).child(ek_core::tr("Litery", "Letter case"))).child(case_pills))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(t.spacing * 2.)
                    .pl(px(98.))
                    .child(stepper("br-start", ek_core::tr("Numer od", "Start at"), rule.start.to_string(), |r| r.start = r.start.saturating_sub(1), |r| r.start += 1))
                    .child(stepper("br-digits", ek_core::tr("Cyfr", "Digits"), rule.digits.to_string(), |r| r.digits = r.digits.saturating_sub(1).max(1), |r| r.digits = (r.digits + 1).min(6)))
                    .child(toggle("br-ext", ek_core::tr("Także rozszerzenie", "Extension too"), rule.include_ext, |r| r.include_ext = !r.include_ext))
                    .child(toggle("br-case", ek_core::tr("Rozróżniaj wielkość liter", "Match case"), rule.case_sensitive, |r| r.case_sensitive = !r.case_sensitive)),
            )
            .child(
                div()
                    .id("br-preview")
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .rounded(t.radius)
                    .border_1()
                    .border_color(t.border)
                    .bg(t.bg)
                    .child(rows)
                    .when(more > 0, |d| d.child(div().p(t.sp_half()).text_color(t.text_muted).child(ek_core::trf!("…i {more} więcej", "…and {more} more")))),
            )
            .child(div().text_color(if errors > 0 { t.danger } else { t.text_muted }).child(status))
            .child(
                actions()
                    .child(button("br-cancel", ek_core::tr("Anuluj", "Cancel"), Btn::Plain, &t).on_click(cx.listener(|ws, _, w, cx| ws.close_batch_rename(w, cx))))
                    .child(
                        button("br-apply", if b.running { ek_core::tr("Zmieniam…", "Renaming…") } else { ek_core::tr("Zmień nazwy", "Rename") }, Btn::Primary, &t)
                            .when(!ok, |d| d.opacity(0.5).cursor_default())
                            .on_click(cx.listener(|ws, _, w, cx| ws.apply_batch_rename(w, cx))),
                    ),
            );
        Some(modal("batch-rename", b.items.len() as u64, px(640.), &t, ek_core::trf!("Zmień nazwy {} elementów", "Rename {} items", b.items.len()), body))
    }
}

fn replan(b: &mut BatchRename) {
    let offset = chrono::Local::now().offset().local_minus_utc();
    b.planned = plan(&b.items, &b.rule, &b.others, offset);
}

fn can_apply(p: &[Planned]) -> bool {
    p.iter().all(|x| x.new_name.is_ok()) && p.iter().any(Planned::changes)
}

fn preview_row(p: &Planned, t: &Tokens) -> impl IntoElement {
    let old = p.from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (new, err) = match &p.new_name {
        Ok(n) => (n.clone(), None),
        Err(e) => (String::new(), Some(e.clone())),
    };
    div()
        .flex()
        .items_center()
        .gap(t.spacing)
        .px(t.sp_half())
        .h(t.row_height)
        .border_b_1()
        .border_color(t.border)
        .child(div().flex_1().min_w_0().truncate().text_color(t.text_muted).child(old))
        .child(div().flex_none().text_color(t.text_muted).child("→"))
        .child(match err {
            Some(e) => div().flex_1().min_w_0().truncate().text_color(t.danger).child(e),
            None => div().flex_1().min_w_0().truncate().when(p.changes(), |d| d.text_color(t.accent)).child(new),
        })
}
