//! Ogólne: language, how files are copied, the error log.
use super::{SettingsPage, button, checkbox, choice, disabled, heading, note};
use crate::theme::Tokens;
use ek_core::i18n::Language;
use ek_core::settings::Settings;
use ek_core::tr;
use gpui::{AnyElement, Context, div, prelude::*};

impl SettingsPage {
    pub(super) fn render_general(&mut self, s: &Settings, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut out: Vec<AnyElement> = Vec::new();
        out.push(heading("Język / Language", t));
        let mut langs = div().flex().gap(t.spacing);
        for (id, label, l) in [
            ("set-lang-system", tr("Jak w systemie", "Same as Windows"), Language::System),
            ("set-lang-pl", "Polski", Language::Polish),
            ("set-lang-en", "English", Language::English),
        ] {
            langs = langs.child(choice(id, label, s.language == l, t).on_click(cx.listener(move |p, _, _, cx| p.edit(cx, |s| s.language = l))));
        }
        out.push(langs.into_any_element());

        out.push(heading(tr("Operacje na plikach", "File operations"), t));
        out.push(
            checkbox("set-verify", tr("Sprawdzaj kopie po skopiowaniu", "Check copies after copying"), s.verify_copies, t)
                .on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.verify_copies = !s.verify_copies)))
                .into_any_element(),
        );
        out.push(note(
            tr(
                "Każdy skopiowany plik jest czytany jeszcze raz i porównywany z oryginałem. Przy przenoszeniu na inny dysk oryginał \
                 znika dopiero wtedy, gdy kopia się zgadza. Kopiowanie trwa mniej więcej dwa razy dłużej. Pliki wymagające uprawnień \
                 administratora trzeba wtedy kopiować z tą opcją wyłączoną.",
                "Every copied file is read again and compared with the original. When moving to another drive, the original is removed \
                 only once the copy matches. Copying takes about twice as long. Files that need administrator rights have to be copied \
                 with this turned off.",
            ),
            t,
        ));
        out.push(
            checkbox("set-confirm-recycle", tr("Pytaj przed przeniesieniem do Kosza", "Ask before moving to the Recycle Bin"), s.confirm_recycle, t)
                .on_click(cx.listener(|p, _, _, cx| p.edit(cx, |s| s.confirm_recycle = !s.confirm_recycle)))
                .into_any_element(),
        );

        out.push(heading(tr("Dziennik błędów", "Error log"), t));
        out.push(note(
            tr(
                "Awarie i nieudane operacje na plikach są zapisywane w pliku dziennik.txt obok ustawień. Plik zawiera nazwy i ścieżki \
                 plików, zostaje na tym komputerze i nigdzie nie jest wysyłany.",
                "Crashes and failed file operations are written to dziennik.txt next to the settings. It contains file names and paths, \
                 stays on this computer and is never sent anywhere.",
            ),
            t,
        ));
        let log = ek_core::log::path().filter(|p| p.exists());
        let open = button("set-log", tr("Otwórz dziennik", "Open the log"), t);
        out.push(match log {
            Some(p) => div().flex().child(open.on_click(move |_, _, cx| crate::workspace::open_bg(p.clone(), cx))).into_any_element(),
            None => div()
                .flex()
                .items_center()
                .gap(t.spacing)
                .child(disabled(open))
                .child(note(tr("Na razie pusty.", "Empty so far."), t))
                .into_any_element(),
        });
        div().flex().flex_col().gap(t.sp_half()).children(out).into_any_element()
    }
}
