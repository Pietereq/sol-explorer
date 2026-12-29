//! User settings: theme choice, layout, keymap, folder-size policy. Stored as TOML in
//! `%APPDATA%\\Eksplorator\\settings.toml`; themes in `themes\\*.toml` next to it.
//!
//! Loading never fails: a missing file is created with defaults, a broken one is moved to
//! `settings.toml.bak` and replaced by defaults, and every problem becomes a warning string
//! for the UI banner. Unknown fields are ignored and missing ones defaulted, so files from
//! older or newer versions keep working.

pub mod appearance;
pub mod keys;
pub mod layout;
pub mod theme;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use appearance::{
    accent_choice, base_theme_name, effective_theme, glass_highlight, mode_choice, opacity_percent, pick_gallery_theme, pick_theme, set_base_theme,
    set_mode_choice, step_opacity, theme_is_picked, AccentChoice, Appearance, Backdrop, ContentStyle, FavoritesStyle,
    Mode, ModeChoice, TitleBar, theme_label, ACCENTS,
};
pub use keys::{Action, Keymap};
pub use layout::{SidePane, TabsPosition, ToolbarStyle, Column, ColumnKind, Density, Layout, Side, SidebarSection, ToolbarButton};
pub use theme::{bundled_themes, contrast, Colors, Rgba, Theme};

pub const SETTINGS_FILE: &str = "settings.toml";
pub const BACKUP_FILE: &str = "settings.toml.bak";
pub const THEMES_DIR: &str = "themes";

/// Settings-side copy of the folder-size exceptions. The size engine (`sizes::SizePolicy`)
/// is built from this; kept separate so settings don't depend on the engine module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SizePolicySettings {
    pub skip_network: bool,
    pub skip_removable: bool,
    pub skip_system_root: bool,
    pub skip_paths: Vec<PathBuf>,
}

impl Default for SizePolicySettings {
    fn default() -> Self {
        SizePolicySettings {
            skip_network: true,
            skip_removable: true,
            skip_system_root: true,
            skip_paths: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Name of the active theme. If no theme has this name the UI uses [`find_theme`]'s fallback.
    pub theme: String,
    pub show_hidden: bool,
    /// Ask before moving to the Recycle Bin. Permanent delete always asks, regardless.
    pub confirm_recycle: bool,
    /// Open the same tabs as last time when started without a folder.
    pub restore_tabs: bool,
    /// Keep an index of all names on the drives for instant search (Ctrl+Shift+F).
    pub search_index: bool,
    /// Look for a new version on GitHub at start and once a day.
    pub check_updates: bool,
    /// The search box in the title bar also finds names in subfolders.
    pub filter_subfolders: bool,
    /// Ctrl+Alt+O over another program's Open/Save dialog picks the file in Sol Explorer.
    pub dialog_bridge: bool,
    /// Read every copied file back and compare it with the original.
    pub verify_copies: bool,
    pub language: crate::i18n::Language,
    pub favorites: Vec<PathBuf>,
    pub layout: Layout,
    pub size_policy: SizePolicySettings,
    pub keymap: Keymap,
    pub appearance: Appearance,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: theme::DEFAULT_THEME.to_string(),
            show_hidden: false,
            confirm_recycle: false,
            restore_tabs: true,
            search_index: true,
            check_updates: true,
            filter_subfolders: true,
            dialog_bridge: true,
            verify_copies: false,
            language: Default::default(),
            favorites: Vec::new(),
            layout: Layout::default(),
            size_policy: SizePolicySettings::default(),
            keymap: Keymap::default(),
            appearance: Appearance::default(),
        }
    }
}

impl Settings {
    fn sanitize(&mut self) {
        self.layout.sanitize();
    }
}

fn header() -> &'static str {
    crate::tr(
        "# Ustawienia Sol Explorer. Brakujące pola przyjmują wartości domyślne.\n\n",
        "# Sol Explorer settings. Missing fields take their default values.\n\n",
    )
}

/// Loads settings and all themes (bundled + `dir/themes/*.toml`) from `dir`.
/// Never fails; problems are returned as human-readable warnings.
/// Live re-read after a file change: never renames, rewrites or backs up anything.
/// A file that does not parse (e.g. mid-edit) is reported as `Err` and the caller keeps its settings.
pub fn reload(dir: &Path) -> Result<(Settings, Vec<Theme>, Vec<String>), String> {
    let file = dir.join(SETTINGS_FILE);
    let src = fs::read_to_string(&file).map_err(|e| crate::trf!("Nie można odczytać {}: {e}", "Cannot read {}: {e}", file.display()))?;
    let mut s: Settings = toml::from_str(&src)
        .map_err(|e| crate::trf!("Błąd w pliku ustawień ({}), zmiany nie zostały zastosowane.", "There is an error in the settings file ({}), the changes were not applied.", e.message()))?;
    s.sanitize();
    let mut warnings = Vec::new();
    let themes = load_themes(dir, &mut warnings);
    Ok((s, themes, warnings))
}

pub fn load(dir: &Path) -> (Settings, Vec<Theme>, Vec<String>) {
    let mut warnings = Vec::new();
    let file = dir.join(SETTINGS_FILE);
    let settings = match fs::read_to_string(&file) {
        Ok(src) => match toml::from_str::<Settings>(&src) {
            Ok(mut s) => {
                s.sanitize();
                s
            }
            Err(e) => {
                let bak = dir.join(BACKUP_FILE);
                let kept = match fs::rename(&file, &bak) {
                    Ok(()) => crate::trf!("oryginał zapisano jako {}", "the original was saved as {}", bak.display()),
                    Err(err) => crate::trf!("nie udało się zrobić kopii ({err})", "a copy could not be made ({err})"),
                };
                warnings.push(crate::trf!(
                    "Plik ustawień {} jest uszkodzony, użyto domyślnych; {kept}. Błąd: {}", "The settings file {} is damaged, defaults are used; {kept}. Error: {}",
                    file.display(),
                    e.message()
                ));
                write_defaults(dir, &mut warnings);
                Settings::default()
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            write_defaults(dir, &mut warnings);
            Settings::default()
        }
        Err(e) => {
            warnings.push(crate::trf!(
                "Nie można odczytać {}: {e}; użyto domyślnych ustawień.", "Cannot read {}: {e}; default settings are used.",
                file.display()
            ));
            Settings::default()
        }
    };
    let themes = load_themes(dir, &mut warnings);
    if !themes.iter().any(|t| same_name(&t.name, &settings.theme)) {
        warnings.push(crate::trf!(
            "Motyw \"{}\" nie istnieje; użyto motywu \"{}\".", "The theme \"{}\" does not exist; \"{}\" is used.",
            settings.theme,
            find_theme(&themes, &settings.theme).name
        ));
    }
    (settings, themes, warnings)
}

fn write_defaults(dir: &Path, warnings: &mut Vec<String>) {
    if let Err(e) = save(dir, &Settings::default()) {
        warnings.push(crate::trf!(
            "Nie można zapisać ustawień w {}: {e}", "Cannot save the settings in {}: {e}",
            dir.display()
        ));
    }
}

/// Bundled themes followed by user themes from `dir/themes/*.toml` (sorted by file name).
/// A user theme with the same name (case-insensitive) as an earlier one replaces it in place.
fn load_themes(dir: &Path, warnings: &mut Vec<String>) -> Vec<Theme> {
    let mut themes = bundled_themes();
    let tdir = dir.join(THEMES_DIR);
    let mut files: Vec<PathBuf> = match fs::read_dir(&tdir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("toml"))
            })
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            warnings.push(crate::trf!(
                "Nie można odczytać folderu motywów {}: {e}", "Cannot read the theme folder {}: {e}",
                tdir.display()
            ));
            Vec::new()
        }
    };
    files.sort();
    for path in files {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let parsed = fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|src| theme::parse_theme(&src, &stem).map_err(|e| e.message().to_string()));
        match parsed {
            Ok(t) => match themes.iter_mut().find(|x| same_name(&x.name, &t.name)) {
                Some(slot) => *slot = t,
                None => themes.push(t),
            },
            Err(e) => warnings.push(crate::trf!("Pominięto motyw {}: {e}", "Skipped the theme {}: {e}", path.display())),
        }
    }
    themes
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The theme called `name` (case-insensitive), else Noc, else the first one.
/// `themes` comes from [`load`] and always holds the bundled themes.
pub fn find_theme<'a>(themes: &'a [Theme], name: &str) -> &'a Theme {
    themes
        .iter()
        .find(|t| same_name(&t.name, name))
        .or_else(|| themes.iter().find(|t| t.name == theme::DEFAULT_THEME))
        .or_else(|| themes.first())
        .unwrap_or_else(|| default_theme())
}

fn default_theme() -> &'static Theme {
    static DEFAULT: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
    DEFAULT.get_or_init(Theme::default)
}

/// Saves settings atomically (temp file + rename) to `dir/settings.toml`, creating `dir`.
pub fn save(dir: &Path, s: &Settings) -> io::Result<()> {
    let body =
        toml::to_string_pretty(s).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(&dir.join(SETTINGS_FILE), &format!("{}{body}", header()))
}

/// Writes `t` to `dir/themes/<name>.toml` ("Zapisz jako nowy motyw"); returns the path.
/// The file name is derived from the theme name with characters Windows forbids replaced.
pub fn save_theme(dir: &Path, t: &Theme) -> io::Result<PathBuf> {
    let body =
        toml::to_string_pretty(t).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let path = dir
        .join(THEMES_DIR)
        .join(format!("{}.toml", theme_file_stem(&t.name)));
    write_atomic(&path, &body)?;
    Ok(path)
}

fn theme_file_stem(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    s = s.trim().trim_end_matches('.').trim().to_string();
    if s.is_empty() {
        s = "motyw".to_string();
    }
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(&s)) {
        s.insert(0, '_');
    }
    s
}

/// Writes `contents` to a sibling temp file, flushes it to disk, then renames it over `path`
/// (atomic on NTFS and POSIX). The temp file is removed if anything fails.
pub(crate) fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    fs::create_dir_all(parent)?;
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".tmp");
    let tmp = parent.join(tmp_name);
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {

    #[test]
    fn update_checks_are_on_by_default_also_for_old_files() {
        assert!(Settings::default().check_updates);
        let s: Settings = toml::from_str("search_index = false").unwrap();
        assert!(s.check_updates);
    }

    #[test]
    fn subfolder_search_is_on_by_default_also_for_old_files() {
        assert!(Settings::default().filter_subfolders);
        let s: Settings = toml::from_str("search_index = false").unwrap();
        assert!(s.filter_subfolders);
    }

    #[test]
    fn dialog_bridge_is_on_by_default_also_for_old_files() {
        assert!(Settings::default().dialog_bridge);
        let s: Settings = toml::from_str("search_index = false").unwrap();
        assert!(s.dialog_bridge);
    }

    #[test]
    fn search_index_is_on_by_default_also_for_old_files() {
        assert!(Settings::default().search_index);
        let s: Settings = toml::from_str("theme = \"x\"").unwrap();
        assert!(s.search_index);
        let s: Settings = toml::from_str("search_index = false").unwrap();
        assert!(!s.search_index);
    }


    #[test]
    fn reload_never_touches_a_broken_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join(SETTINGS_FILE);
        std::fs::write(&f, "show_hidden = \"yes").unwrap(); // half-typed edit
        let r = reload(d.path());
        assert!(r.is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "show_hidden = \"yes");
        assert!(!d.path().join(BACKUP_FILE).exists());
    }

    #[test]
    fn reload_reads_a_valid_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(SETTINGS_FILE), "show_hidden = true").unwrap();
        let (s, themes, _) = reload(d.path()).unwrap();
        assert!(s.show_hidden);
        assert_eq!(themes.len(), theme::BUNDLED.len());
    }
    use super::*;
    use std::fs;

    #[test]
    fn defaults_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let (s, themes, warnings) = load(dir.path());
        assert_eq!(s, Settings::default());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(themes.len(), theme::BUNDLED.len());
        let file = dir.path().join(SETTINGS_FILE);
        assert!(file.exists(), "defaults written out");
        let written: Settings = toml::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(written, Settings::default());
    }

    #[test]
    fn defaults_when_dir_missing() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a").join("Eksplorator");
        let (s, _, warnings) = load(&nested);
        assert_eq!(s, Settings::default());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(nested.join(SETTINGS_FILE).exists());
    }

    #[test]
    fn broken_file_falls_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(SETTINGS_FILE);
        fs::write(&file, "this is = = not toml [[[").unwrap();
        let (s, _, warnings) = load(dir.path());
        assert_eq!(s, Settings::default());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let bak = dir.path().join("settings.toml.bak");
        assert!(bak.exists());
        assert_eq!(fs::read_to_string(bak).unwrap(), "this is = = not toml [[[");
    }

    #[test]
    fn wrong_type_falls_back() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SETTINGS_FILE), "show_hidden = \"yes\"\n").unwrap();
        let (s, _, warnings) = load(dir.path());
        assert_eq!(s, Settings::default());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }

    #[test]
    fn partial_file_merges() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(SETTINGS_FILE),
            "show_hidden = true\nsome_future_option = 42\n[future_table]\nx = 1\n",
        )
        .unwrap();
        let (s, _, warnings) = load(dir.path());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            s,
            Settings {
                show_hidden: true,
                ..Settings::default()
            }
        );
    }

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings {
            theme: "Grafit".into(),
            show_hidden: true,
            confirm_recycle: true,
            favorites: vec![
                PathBuf::from("C:\\Users\\x\\Desktop"),
                PathBuf::from("/tmp/ąę"),
            ],
            ..Settings::default()
        };
        s.layout.sidebar_side = layout::Side::Right;
        s.layout.sidebar_sections =
            vec![layout::SidebarSection::Drives, layout::SidebarSection::Tabs];
        s.layout.columns.swap(1, 3);
        s.layout.columns[1].width = 222.0;
        s.layout.density = layout::Density::Compact;
        s.keymap.bind("ctrl-k", keys::Action::Copy);
        s.size_policy.skip_removable = false;
        s.size_policy.skip_paths = vec![PathBuf::from("D:\\Games")];
        save(dir.path(), &s).unwrap();
        let (loaded, _, warnings) = load(dir.path());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(loaded, s);
        // No temp file left behind.
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [std::ffi::OsString::from(SETTINGS_FILE)]);
    }

    #[test]
    fn user_themes_override_and_bad_ones_warn() {
        let dir = tempfile::tempdir().unwrap();
        let tdir = dir.path().join(THEMES_DIR);
        fs::create_dir_all(&tdir).unwrap();
        fs::write(
            tdir.join("noc.toml"),
            "name = \"Noc\"\nradius = 0.0\n[colors]\naccent = \"#ff0000\"\n",
        )
        .unwrap();
        fs::write(tdir.join("mine.toml"), "[colors]\nbg = \"#000000\"\n").unwrap();
        fs::write(tdir.join("bad.toml"), "[colors]\nbg = \"red\"\n").unwrap();
        fs::write(tdir.join("notes.txt"), "ignored").unwrap();
        let (_, themes, warnings) = load(dir.path());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("bad.toml"), "{warnings:?}");
        let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
        let n = theme::BUNDLED.len();
        assert_eq!(names.len(), n + 1);
        assert_eq!(names[..3], ["Noc", "Dzień", "Grafit"]);
        assert_eq!(names[n], "mine");
        assert_eq!(themes[0].radius, 0.0);
        assert_eq!(themes[0].colors.accent, theme::Rgba(0xff0000ff));
        assert_eq!(themes[n].colors.bg, theme::Rgba(0x000000ff));
    }

    #[test]
    fn unknown_theme_name_warns() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SETTINGS_FILE), "theme = \"Nope\"\n").unwrap();
        let (s, themes, warnings) = load(dir.path());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(s.theme, "Nope", "user's choice kept; UI falls back");
        assert_eq!(find_theme(&themes, &s.theme).name, "Noc");
    }

    #[test]
    fn save_theme_writes_loadable_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = theme::Theme {
            name: "Mój: motyw?".into(),
            ..theme::Theme::default()
        };
        t.colors.accent = theme::Rgba(0x00ff00ff);
        let path = save_theme(dir.path(), &t).unwrap();
        assert!(path.starts_with(dir.path().join(THEMES_DIR)));
        let (_, themes, warnings) = load(dir.path());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(find_theme(&themes, "Mój: motyw?"), &t);
    }
}
