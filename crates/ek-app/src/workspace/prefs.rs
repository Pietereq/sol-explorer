//! Settings: applying, saving, live reload of hand-edited files.
use super::*;

/// Settings the core libraries hold themselves; returns the size policy.
pub(super) fn apply_global(s: &Settings) -> SizePolicy {
    ek_core::i18n::set_english(s.language.is_english(&ek_shell::locale()));
    ek_core::jobs::set_verify(s.verify_copies);
    crate::search_ui::set_enabled(s.search_index);
    policy_from(s)
}

impl Workspace {
    // ---------- settings ----------

    pub fn apply_settings(&mut self, cx: &mut Context<Self>) {
        ek_shell::dialog_bridge::set_active(self.settings.dialog_bridge);
        cx.set_global(crate::theme::resolve(&self.settings, &self.themes, self.system_dark));
        bind(&self.settings.keymap, cx);
        self.policy = apply_global(&self.settings);
        for (input, hint) in [
            (&self.path_input, ek_core::tr("Wpisz ścieżkę…", "Type a path…")),
            (&self.filter_input, ek_core::tr("Szukaj", "Search")),
            (&self.password_input, ek_core::tr("Hasło", "Password")),
        ] {
            input.update(cx, |i, cx| i.set_placeholder(hint, cx));
        }
        let ids: Vec<u64> = self.views.keys().copied().collect();
        for id in ids {
            self.recompute(id, cx);
        }
        cx.refresh_windows();
    }

    pub fn save_settings(&mut self) {
        if let Err(e) = settings::save(&self.settings_dir, &self.settings) {
            self.warnings.push(ek_core::trf!("Nie udało się zapisać ustawień: {e}", "Could not save the settings: {e}"));
        }
    }

    /// Hand-edited settings/theme files apply live.
    pub(super) fn watch_settings(&mut self, cx: &mut Context<Self>) {
        let dir = self.settings_dir.clone();
        let _ = std::fs::create_dir_all(&dir);
        let (tx, mut rx) = mpsc::unbounded::<()>();
        let tx2 = tx.clone();
        ek_shell::watch(&dir, CancelToken::new(), move || {
            let _ = tx.unbounded_send(());
        });
        ek_shell::watch(&dir.join(settings::THEMES_DIR), CancelToken::new(), move || {
            let _ = tx2.unbounded_send(());
        });
        self._bg.push(cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                while let Ok(()) = rx.try_recv() {}
                let ok = this.update(cx, |ws, cx| {
                    if ws.settings_dirty || !ws.dirty_themes.is_empty() {
                        return;
                    }
                    // Another window may have tagged something.
                    if let Some(l) = ek_core::labels::Labels::read(&ws.settings_dir.join("labels.toml")) {
                        ws.labels = l;
                        cx.notify();
                    }
                    match settings::reload(&ws.settings_dir) {
                        Ok((mut s, themes, warnings)) => {
                            if s.favorites.is_empty() {
                                s.favorites = platform::known_folders();
                            }
                            if s != ws.settings || themes != ws.themes {
                                ws.settings = s;
                                ws.themes = themes;
                                ws.warnings.extend(warnings);
                                ws.apply_settings(cx);
                            }
                        }
                        // Mid-edit or typo: keep current settings, leave the file alone.
                        Err(e) => {
                            if ws.warnings.last() != Some(&e) {
                                ws.warnings.push(e);
                            }
                            cx.notify();
                        }
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        }));
    }

    pub fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        self.settings.show_hidden = !self.settings.show_hidden;
        self.save_settings();
        let ids: Vec<u64> = self.views.keys().copied().collect();
        for id in ids {
            self.recompute(id, cx);
        }
    }

    pub fn save_size_cache(&self) {
        let _ = self.sizes.save_cache(&self.settings_dir.join("sizes-cache.json"));
    }


    /// "Otwórz plik ustawień" link on the settings page: opens settings.toml in the editor.
    pub fn open_settings_file(&mut self, cx: &mut Context<Self>) {
        let f = self.settings_dir.join(settings::SETTINGS_FILE);
        if !f.exists() {
            self.save_settings();
        }
        open_bg(f, cx);
        cx.notify();
    }
}
