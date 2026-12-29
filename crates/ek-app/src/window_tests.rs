//! The real window without a screen: keys go in, files on disk and dialogs come out.
use crate::text_input::TextInput;
use crate::workspace::{ConflictChoice, Startup, Workspace};
use ek_core::{Op, OpKind, StdBackend};
use gpui::{Entity, Focusable, TestAppContext, VisualTestContext};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Bench {
    dir: tempfile::TempDir,
    ws: Entity<Workspace>,
    cx: VisualTestContext,
}

impl Bench {
    /// A window showing a fresh folder `files` that holds `names` (each with its own name inside).
    fn open(cx: &mut TestAppContext, names: &[&str]) -> Bench {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("files");
        std::fs::create_dir(&files).unwrap();
        for n in names {
            std::fs::write(files.join(n), n).unwrap();
        }
        let mut settings = ek_core::settings::Settings::default();
        settings.language = ek_core::i18n::Language::Polish;
        settings.check_updates = false;
        settings.search_index = false;
        settings.restore_tabs = false;
        let themes = ek_core::settings::bundled_themes();
        let start = Startup {
            settings: settings.clone(),
            themes: themes.clone(),
            warnings: Vec::new(),
            dir: dir.path().join("settings"),
            start: crate::cli::StartTarget::Folder(files),
            backend: Arc::new(StdBackend),
        };
        let window = cx.update(|cx| {
            crate::actions::bind(&settings.keymap, cx);
            cx.set_global(crate::theme::resolve(&settings, &themes, false));
            cx.open_window(Default::default(), |window, cx| gpui::AppContext::new(cx, |cx| Workspace::new(start, window, cx)))
        });
        cx.run_until_parked();
        let window = futures::executor::block_on(window).unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let ws = window.root(&mut cx).unwrap();
        let mut b = Bench { dir, ws, cx };
        let n = names.len();
        b.wait("the listing", move |ws| ws.active_view().is_some_and(|v| !v.loading && v.visible.len() == n));
        b
    }

    fn files(&self) -> PathBuf {
        self.dir.path().join("files")
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.files().join(name)).unwrap_or_else(|e| format!("<{e}>"))
    }

    /// Lets the window and the worker threads run until `done`.
    fn wait(&mut self, what: &str, done: impl Fn(&Workspace) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            self.cx.run_until_parked();
            if self.ws.read_with(&self.cx, |ws, _| done(ws)) {
                return;
            }
            assert!(Instant::now() < end, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn idle(&mut self) {
        self.wait("file operations", |ws| !ws.busy());
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
    }

    /// A whole key press: buttons act when the key is let go.
    fn press(&mut self, key: &'static str) {
        self.keys(key);
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        self.cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }

    fn update(&mut self, f: impl FnOnce(&mut Workspace, &mut gpui::Window, &mut gpui::Context<Workspace>)) {
        self.ws.clone().update_in(&mut self.cx, f);
        self.cx.run_until_parked();
    }

    /// Copy a file made next to the folder into it.
    fn copy_in(&mut self, name: &str, text: &str) {
        let src = self.dir.path().join(name);
        std::fs::write(&src, text).unwrap();
        let dest = self.files();
        self.update(|ws, _, cx| ws.submit(Op { kind: OpKind::Copy, sources: vec![src], dest: Some(dest) }, "Kopiowanie".into(), cx));
    }

    fn type_into(&mut self, input: fn(&Workspace) -> &Entity<TextInput>, text: &str) {
        let field = self.ws.read_with(&self.cx, |ws, _| input(ws).clone());
        field.update(&mut self.cx, |i, cx| i.set_text(text.to_string(), None, cx));
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[gpui::test]
fn arrows_move_the_selection(cx: &mut TestAppContext) {
    let mut b = Bench::open(cx, &["a.txt", "b.txt", "c.txt"]);
    b.keys("down down");
    let sel = b.ws.read_with(&b.cx, |ws, _| ws.selected_paths());
    assert_eq!(sel, [b.files().join("b.txt")]);
}

#[gpui::test]
fn a_taken_name_asks_and_enter_replaces(cx: &mut TestAppContext) {
    let mut b = Bench::open(cx, &["a.txt"]);
    b.copy_in("a.txt", "new");
    b.wait("the question", |ws| ws.conflict.is_some());
    assert_eq!(b.read("a.txt"), "a.txt", "nothing changes before the answer");
    b.update(|ws, _, cx| ws.resolve_conflict(ConflictChoice::KeepBoth, cx));
    b.idle();
    assert_eq!((b.read("a.txt").as_str(), b.read("a (2).txt").as_str()), ("a.txt", "new"));
}

#[gpui::test]
fn escape_in_the_question_copies_nothing(cx: &mut TestAppContext) {
    let mut b = Bench::open(cx, &["a.txt"]);
    b.copy_in("a.txt", "new");
    b.wait("the question", |ws| ws.conflict.is_some());
    b.keys("escape");
    b.idle();
    assert!(b.ws.read_with(&b.cx, |ws, _| ws.conflict.is_none()));
    assert_eq!(names(&b.files()), ["a.txt"]);
    assert_eq!(b.read("a.txt"), "a.txt");
}

#[gpui::test]
fn two_copies_with_taken_names_are_asked_one_after_another(cx: &mut TestAppContext) {
    let mut b = Bench::open(cx, &["a.txt", "b.txt"]);
    b.copy_in("a.txt", "new a");
    b.copy_in("b.txt", "new b");
    b.wait("both checks", |ws| ws.scanning == 0 && ws.conflict.is_some());
    b.update(|ws, _, cx| ws.resolve_conflict(ConflictChoice::KeepBoth, cx));
    b.wait("the second question", |ws| ws.conflict.is_some());
    b.update(|ws, _, cx| ws.resolve_conflict(ConflictChoice::Skip, cx));
    b.idle();
    assert_eq!(names(&b.files()), ["a (2).txt", "a.txt", "b.txt"]);
}

#[gpui::test]
fn ctrl_z_and_ctrl_y_walk_through_a_rename(cx: &mut TestAppContext) {
    let mut b = Bench::open(cx, &["a.txt"]);
    b.keys("down f2");
    b.type_into(|ws| &ws.rename_input, "z.txt");
    b.keys("enter");
    b.wait("the rename", |ws| !ws.job_list.is_empty() && !ws.busy());
    assert_eq!(names(&b.files()), ["z.txt"]);
    b.keys("ctrl-z");
    b.idle();
    assert_eq!(names(&b.files()), ["a.txt"]);
    b.keys("ctrl-y");
    b.idle();
    assert_eq!(names(&b.files()), ["z.txt"]);
}

#[gpui::test]
fn a_failed_copy_stays_on_screen(cx: &mut TestAppContext) {
    let mut b = Bench::open(cx, &[]);
    let (gone, dest) = (b.dir.path().join("gone.txt"), b.files());
    b.update(|ws, _, cx| ws.submit(Op { kind: OpKind::Copy, sources: vec![gone], dest: Some(dest) }, "Kopiowanie".into(), cx));
    b.wait("the failure", |ws| ws.job_list.iter().any(|j| j.finished_at.is_some()));
    let seen = b.ws.read_with(&b.cx, |ws, _| ws.job_list[0].error.is_some() || !ws.job_list[0].issues.is_empty());
    assert!(seen, "the user must learn that the file was not copied");
    assert!(names(&b.files()).is_empty());
}

#[gpui::test]
fn closing_is_refused_once_while_files_are_worked_on(cx: &mut TestAppContext) {
    let mut b = Bench::open(cx, &["a.txt"]);
    b.update(|ws, _, cx| {
        assert!(ws.may_close(cx));
        ws.scanning += 1;
        assert!(!ws.may_close(cx), "first try warns");
        assert!(ws.may_close(cx), "second try closes");
        ws.scanning -= 1;
    });
}

#[gpui::test]
fn tab_reaches_the_dialog_and_focus_returns_to_the_list(cx: &mut TestAppContext) {
    let mut b = Bench::open(cx, &["a.txt"]);
    b.keys("down");
    b.update(|ws, _, cx| ws.delete(true, cx));
    // The last button of the question is "Usuń"; the one before it is "Anuluj".
    b.keys("tab shift-tab");
    b.press("enter");
    b.idle();
    assert_eq!(names(&b.files()), ["a.txt"], "Anuluj deletes nothing");
    let (asking, on_list) = {
        let ws = b.ws.clone();
        b.cx.update(|window, cx| (ws.read(cx).confirm.is_some(), ws.read(cx).list_focus.is_focused(window)))
    };
    assert!(!asking, "Enter pressed the focused button");
    assert!(on_list);
    b.update(|ws, _, cx| ws.delete(true, cx));
    b.keys("tab");
    b.press("enter");
    b.idle();
    assert!(names(&b.files()).is_empty(), "Usuń deletes");
}

#[gpui::test]
fn a_screen_reader_can_attach_to_every_view(cx: &mut TestAppContext) {
    let mut b = Bench::open(cx, &["a.txt", "b.zip"]);
    b.cx.simulate_accessibility_activation();
    b.keys("down");
    for level in ek_core::ViewLevel::MENU {
        b.update(|ws, _, cx| ws.set_view(level, cx));
    }
    b.update(|ws, _, cx| ws.delete(true, cx));
    b.keys("escape");
    b.keys("tab");
    let on_input = {
        let ws = b.ws.clone();
        b.cx.update(|window, cx| ws.read(cx).path_input.read(cx).focus_handle(cx).is_focused(window))
    };
    assert!(!on_input);
    b.update(|ws, w, cx| ws.open_settings(w, cx));
    assert!(b.ws.read_with(&b.cx, |ws, _| ws.settings_open()));
}
