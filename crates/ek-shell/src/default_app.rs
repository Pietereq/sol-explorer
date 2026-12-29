//! Making Eksplorator the folder handler and the Win+E target, per user (HKCU only,
//! no admin rights), opt-in and reversible.
//!
//! # What is written
//!
//! **Folders** — `HKCU\Software\Classes\Directory\shell` and `…\Drive\shell`:
//! the default value (the default verb) becomes [`VERB`], and the verb
//! `…\shell\openineksplorator\command` runs `"<exe>" "%1"`. This is the approach of
//! third-party explorers (Total Commander, Files' "Directory" variant).
//!
//! `Directory` and `Drive` are used on purpose, not `Folder`: `Folder` is the class of
//! *every* shell folder, virtual ones included (Ten komputer, Kosz, Panel sterowania,
//! Sieć, libraries). Taking over `Folder` would hand those to us as `::{CLSID}`
//! arguments we cannot show, and Control Panel applets would stop opening.
//! `Directory` only covers file-system folders and `Drive` drive roots, so the
//! special folders keep opening in Windows Explorer.
//!
//! **Win+E** — `HKCU\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command`:
//! default value `"<exe>"` and `DelegateExecute` = empty string (an empty
//! `DelegateExecute` makes the shell run the command line instead of Explorer's COM
//! handler — the trick the Files app uses).
//!
//! # Backup and restore
//!
//! Before a value is overwritten for the first time its previous state is saved under
//! [`BACKUP_KEY`] (`=<old value>` or `-` for "did not exist"; for Win+E also whether the
//! CLSID key existed at all). Re-enabling never overwrites an existing backup.
//! Disabling deletes only what we created (the verb subtree, the CLSID subtree when it
//! did not exist before), puts the backed-up values back — but only while the value
//! is still ours, so a later change by another program is not undone — removes the
//! backup values and deletes keys left empty.
//!
//! The planning is pure (`plan_*`, `status_from`, tested against an in-memory
//! registry); the Windows part only reads values and executes [`RegOp`]s.
use std::path::Path;

/// Our verb under `Directory\shell` / `Drive\shell`.
pub const VERB: &str = "openineksplorator";
/// Its label in the context menu.
pub fn verb_label() -> &'static str {
    ek_core::tr("Otwórz w Sol Explorer", "Open in Sol Explorer")
}
/// Where the previous values are kept (relative to HKCU).
pub const BACKUP_KEY: &str = r"Software\Eksplorator\Backup";
const APP_KEY: &str = r"Software\Eksplorator";
/// The "open new window" (Win+E) object (relative to HKCU).
pub const WIN_E_KEY: &str = r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
const WIN_E_SUFFIX: &str = r"shell\opennewwindow\command";
/// (backup tag, shell key) for the folder takeover.
const SHELL_KEYS: [(&str, &str); 2] = [("Directory", r"Software\Classes\Directory\shell"), ("Drive", r"Software\Classes\Drive\shell")];

const B_WIN_E_KEY: &str = "WinE.key";
const B_WIN_E_CMD: &str = "WinE.command";
const B_WIN_E_DELEGATE: &str = "WinE.DelegateExecute";
const DELEGATE: &str = "DelegateExecute";

/// Whether each integration is currently on (pointing at the running exe).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntegrationStatus {
    pub folders: bool,
    pub win_e: bool,
}

/// One registry change, relative to HKCU. `name` "" is the key's default value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegOp {
    /// Creates the key (and its parents) and sets a REG_SZ value.
    Set { key: String, name: String, value: String },
    /// Deletes a value; missing value or key is not an error.
    DeleteValue { key: String, name: String },
    /// Deletes the key with all its subkeys; missing key is not an error.
    DeleteTree { key: String },
    /// Deletes the key if it has neither values nor subkeys.
    DeleteKeyIfEmpty { key: String },
}

/// Read access to HKCU (string values only).
pub trait RegRead {
    /// The REG_SZ value `name` ("" = default) of `key`, or None when missing.
    fn get(&self, key: &str, name: &str) -> Option<String>;
    /// Whether `key` exists.
    fn exists(&self, key: &str) -> bool;
}

/// `"C:\path\eksplorator.exe" "%1"` — the folder verb's command line.
pub fn folder_command(exe: &Path) -> String {
    format!("{} \"%1\"", quoted_exe(exe))
}

/// `"C:\path\eksplorator.exe"` — the Win+E command line.
pub fn win_e_command(exe: &Path) -> String {
    quoted_exe(exe)
}

/// The exe path in quotes, without the `\\?\` prefix (Windows paths cannot contain `"`).
fn quoted_exe(exe: &Path) -> String {
    let s = crate::util::strip_verbatim(&exe.to_string_lossy());
    format!("\"{}\"", s.replace('"', ""))
}

/// Backup value text: `=<value>` when the value existed, `-` when it did not.
pub fn encode_backup(prior: Option<&str>) -> String {
    match prior {
        Some(v) => format!("={v}"),
        None => "-".into(),
    }
}

/// Inverse of [`encode_backup`]; None for text it did not produce.
pub fn decode_backup(s: &str) -> Option<Option<String>> {
    if s == "-" {
        Some(None)
    } else {
        s.strip_prefix('=').map(|v| Some(v.to_string()))
    }
}

/// Case-insensitive equality (registry values hold Windows paths).
fn same(a: Option<&str>, b: &str) -> bool {
    a.is_some_and(|a| a.to_lowercase() == b.to_lowercase())
}

fn win_e_cmd_key() -> String {
    format!(r"{WIN_E_KEY}\{WIN_E_SUFFIX}")
}

fn set(key: &str, name: &str, value: &str) -> RegOp {
    RegOp::Set { key: key.into(), name: name.into(), value: value.into() }
}

fn del_value(key: &str, name: &str) -> RegOp {
    RegOp::DeleteValue { key: key.into(), name: name.into() }
}

/// Puts back `backup` (decoded) into `key\name`: set the old value or delete ours.
fn restore(key: &str, name: &str, backup: Option<Option<String>>) -> RegOp {
    match backup {
        Some(Some(old)) => set(key, name, &old),
        _ => del_value(key, name),
    }
}

fn cleanup_backup() -> [RegOp; 2] {
    [RegOp::DeleteKeyIfEmpty { key: BACKUP_KEY.into() }, RegOp::DeleteKeyIfEmpty { key: APP_KEY.into() }]
}

/// Registry changes that turn the folder takeover on or off.
pub fn plan_folders(enable: bool, exe: &Path, reg: &dyn RegRead) -> Vec<RegOp> {
    let mut ops = Vec::new();
    for (tag, shell) in SHELL_KEYS {
        let bname = format!("{tag}.shell");
        let verb_key = format!(r"{shell}\{VERB}");
        let current = reg.get(shell, "");
        let ours = same(current.as_deref(), VERB);
        let backup = reg.get(BACKUP_KEY, &bname);
        if enable {
            if backup.as_deref().and_then(decode_backup).is_none() {
                let prior = if ours { None } else { current.as_deref() };
                ops.push(set(BACKUP_KEY, &bname, &encode_backup(prior)));
            }
            ops.push(set(shell, "", VERB));
            ops.push(set(&verb_key, "", verb_label()));
            ops.push(set(&format!(r"{verb_key}\command"), "", &folder_command(exe)));
        } else {
            ops.push(RegOp::DeleteTree { key: verb_key });
            if ours {
                ops.push(restore(shell, "", backup.as_deref().and_then(decode_backup)));
            }
            if backup.is_some() {
                ops.push(del_value(BACKUP_KEY, &bname));
            }
            ops.push(RegOp::DeleteKeyIfEmpty { key: shell.into() });
            if let Some((class, _)) = shell.rsplit_once('\\') {
                ops.push(RegOp::DeleteKeyIfEmpty { key: class.into() });
            }
        }
    }
    if !enable {
        ops.extend(cleanup_backup());
    }
    ops
}

/// Registry changes that turn the Win+E takeover on or off.
pub fn plan_win_e(enable: bool, exe: &Path, reg: &dyn RegRead) -> Vec<RegOp> {
    let cmd_key = win_e_cmd_key();
    let ours_cmd = win_e_command(exe);
    let current = reg.get(&cmd_key, "");
    let backed_up = reg.get(BACKUP_KEY, B_WIN_E_KEY);
    let mut ops = Vec::new();
    if enable {
        if backed_up.is_none() {
            let existed = reg.exists(WIN_E_KEY);
            ops.push(set(BACKUP_KEY, B_WIN_E_KEY, if existed { "1" } else { "0" }));
            if existed {
                let ours = same(current.as_deref(), &ours_cmd);
                let cmd = if ours { None } else { current.as_deref() };
                let delegate = if ours { None } else { reg.get(&cmd_key, DELEGATE) };
                ops.push(set(BACKUP_KEY, B_WIN_E_CMD, &encode_backup(cmd)));
                ops.push(set(BACKUP_KEY, B_WIN_E_DELEGATE, &encode_backup(delegate.as_deref())));
            }
        }
        ops.push(set(&cmd_key, "", &ours_cmd));
        ops.push(set(&cmd_key, DELEGATE, ""));
        return ops;
    }
    match backed_up.as_deref() {
        Some("0") => ops.push(RegOp::DeleteTree { key: WIN_E_KEY.into() }),
        Some(_) => {
            // The key existed before us: only put our two values back, and only if still ours.
            if same(current.as_deref(), &ours_cmd) {
                let cmd = reg.get(BACKUP_KEY, B_WIN_E_CMD).as_deref().and_then(decode_backup);
                let delegate = reg.get(BACKUP_KEY, B_WIN_E_DELEGATE).as_deref().and_then(decode_backup);
                ops.push(restore(&cmd_key, "", cmd));
                ops.push(restore(&cmd_key, DELEGATE, delegate));
            }
        }
        None => {
            // No backup (e.g. deleted by hand): remove our values only.
            if same(current.as_deref(), &ours_cmd) {
                ops.push(del_value(&cmd_key, ""));
                ops.push(del_value(&cmd_key, DELEGATE));
            }
        }
    }
    for name in [B_WIN_E_KEY, B_WIN_E_CMD, B_WIN_E_DELEGATE] {
        if reg.get(BACKUP_KEY, name).is_some() {
            ops.push(del_value(BACKUP_KEY, name));
        }
    }
    ops.extend(cleanup_backup());
    ops
}

/// Current state as seen in `reg`, for the running `exe`.
pub fn status_from(reg: &dyn RegRead, exe: &Path) -> IntegrationStatus {
    let folders = SHELL_KEYS.iter().all(|(_, shell)| {
        same(reg.get(shell, "").as_deref(), VERB)
            && same(reg.get(&format!(r"{shell}\{VERB}\command"), "").as_deref(), &folder_command(exe))
    });
    let cmd_key = win_e_cmd_key();
    let win_e = same(reg.get(&cmd_key, "").as_deref(), &win_e_command(exe)) && reg.get(&cmd_key, DELEGATE).as_deref() == Some("");
    IntegrationStatus { folders, win_e }
}

// ---------- public entry points ----------

/// Which integrations are on for the running exe. Reads the registry: call off the UI thread.
/// Non-Windows: both off.
pub fn integration_status() -> IntegrationStatus {
    #[cfg(windows)]
    {
        match std::env::current_exe() {
            Ok(exe) => status_from(&win::Hkcu, &exe),
            Err(_) => IntegrationStatus::default(),
        }
    }
    #[cfg(not(windows))]
    {
        IntegrationStatus::default()
    }
}

/// Opens folders and drives in `exe` (enable) or gives them back to Windows Explorer.
pub fn set_open_folders(enable: bool, exe: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let ops = plan_folders(enable, exe, &win::Hkcu);
        win::apply(&ops)
    }
    #[cfg(not(windows))]
    {
        let _ = (enable, exe);
        Err(crate::unsupported().into())
    }
}

/// Makes Win+E start `exe` (enable) or Windows Explorer again.
/// Autostart entry (HKCU Run) that keeps Eksplorator in the background, so
/// Win+E works right after login.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_NAME: &str = "Eksplorator";
/// Command-line flag: start without a window and wait for Win+E / folders.
pub const BACKGROUND_FLAG: &str = "--background";

pub fn autostart_command(exe: &Path) -> String {
    format!("{} {BACKGROUND_FLAG}", quoted_exe(exe))
}

/// Add or remove the autostart value. Disabling only removes it while it is ours.
pub fn plan_autostart(enable: bool, exe: &Path, reg: &dyn RegRead) -> Vec<RegOp> {
    let ours = autostart_command(exe);
    if enable {
        return vec![set(RUN_KEY, RUN_NAME, &ours)];
    }
    match reg.get(RUN_KEY, RUN_NAME) {
        Some(v) if v.eq_ignore_ascii_case(&ours) => vec![del_value(RUN_KEY, RUN_NAME)],
        _ => vec![],
    }
}

pub fn set_win_e(enable: bool, exe: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        // Newer Windows 11 ignores the registry for Win+E; the keyboard hook needs
        // Eksplorator running, so it starts in the background at login.
        let mut ops = plan_win_e(enable, exe, &win::Hkcu);
        ops.extend(plan_autostart(enable, exe, &win::Hkcu));
        win::apply(&ops)
    }
    #[cfg(not(windows))]
    {
        let _ = (enable, exe);
        Err(crate::unsupported().into())
    }
}

#[cfg(windows)]
mod win {
    use super::{RegOp, RegRead};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    };
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn err(what: &str, key: &str, e: WIN32_ERROR) -> String {
        ek_core::trf!("Rejestr: nie można {what} HKCU\\{key}: {}", "Registry: cannot {what} HKCU\\{key}: {}", crate::util::win_err(&windows::core::Error::from(e.to_hresult())))
    }

    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    fn open(key: &str) -> Option<Key> {
        let k = w(key);
        let mut h = HKEY::default();
        let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), None, KEY_READ, &mut h) };
        r.is_ok().then_some(Key(h))
    }

    /// HKCU through the Win32 registry API.
    pub(super) struct Hkcu;

    impl RegRead for Hkcu {
        fn get(&self, key: &str, name: &str) -> Option<String> {
            let k = w(key);
            let n = w(name);
            let mut bytes: u32 = 0;
            // First call: size in bytes (including the terminating NUL).
            let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_SZ, None, None, Some(&raw mut bytes)) };
            if r.is_err() {
                return None;
            }
            let mut buf = vec![0u16; (bytes as usize).div_ceil(2) + 1];
            let mut bytes = (buf.len() * 2) as u32;
            let r = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(k.as_ptr()),
                    PCWSTR(n.as_ptr()),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buf.as_mut_ptr().cast()),
                    Some(&raw mut bytes),
                )
            };
            if r.is_err() {
                return None;
            }
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..len]))
        }

        fn exists(&self, key: &str) -> bool {
            open(key).is_some()
        }
    }

    fn set(key: &str, name: &str, value: &str) -> Result<(), String> {
        let k = w(key);
        let mut h = HKEY::default();
        let r = unsafe {
            RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut h, None)
        };
        if r.is_err() {
            return Err(err(ek_core::tr("utworzyć klucza", "create the key"), key, r));
        }
        let h = Key(h);
        let n = w(name);
        let data: Vec<u8> = w(value).iter().flat_map(|u| u.to_le_bytes()).collect();
        let r = unsafe { RegSetValueExW(h.0, PCWSTR(n.as_ptr()), None, REG_SZ, Some(data.as_slice())) };
        if r.is_err() {
            return Err(err(ek_core::tr("zapisać wartości w", "write a value in"), key, r));
        }
        Ok(())
    }

    fn not_found_ok(r: WIN32_ERROR, what: &str, key: &str) -> Result<(), String> {
        if r.is_ok() || r == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(err(what, key, r))
        }
    }

    fn delete_if_empty(key: &str) -> Result<(), String> {
        let Some(h) = open(key) else { return Ok(()) };
        let (mut subkeys, mut values) = (0u32, 0u32);
        let r = unsafe { RegQueryInfoKeyW(h.0, None, None, None, Some(&raw mut subkeys), None, None, Some(&raw mut values), None, None, None, None) };
        drop(h);
        if r.is_err() || subkeys > 0 || values > 0 {
            return Ok(());
        }
        let k = w(key);
        not_found_ok(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr())) }, ek_core::tr("usunąć klucza", "delete the key"), key)
    }

    /// Executes `ops` in order (stops at the first error), then tells the shell that
    /// associations changed.
    pub(super) fn apply(ops: &[RegOp]) -> Result<(), String> {
        let mut result = Ok(());
        for op in ops {
            let r = match op {
                RegOp::Set { key, name, value } => set(key, name, value),
                RegOp::DeleteValue { key, name } => {
                    let (k, n) = (w(key), w(name));
                    not_found_ok(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr())) }, ek_core::tr("usunąć wartości z", "delete a value from"), key)
                }
                RegOp::DeleteTree { key } => {
                    let k = w(key);
                    // With a subkey name RegDeleteTreeW removes that key itself too.
                    not_found_ok(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr())) }, ek_core::tr("usunąć klucza", "delete the key"), key)
                }
                RegOp::DeleteKeyIfEmpty { key } => delete_if_empty(key),
            };
            if let Err(e) = r {
                result = Err(e);
                break;
            }
        }
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    /// In-memory HKCU: lowercase key path → (value name → value).
    #[test]
    fn autostart_starts_in_background_and_is_removed_only_when_ours() {
        let exe = Path::new(r"C:\Apps\Eksplorator\eksplorator.exe");
        assert_eq!(autostart_command(exe), r#""C:\Apps\Eksplorator\eksplorator.exe" --background"#);
        let reg = Fake::default();
        reg.run(&plan_autostart(true, exe, &reg));
        assert_eq!(reg.get(RUN_KEY, RUN_NAME).as_deref(), Some(autostart_command(exe).as_str()));
        reg.run(&plan_autostart(false, exe, &reg));
        assert_eq!(reg.get(RUN_KEY, RUN_NAME), None);
        // Someone else's entry under our name stays.
        let other = Fake::with(&[(RUN_KEY, RUN_NAME, r#""D:\other.exe""#)]);
        assert!(plan_autostart(false, exe, &other).is_empty());
        // Other autostart values are never touched.
        let mixed = Fake::with(&[(RUN_KEY, "Steam", "steam.exe")]);
        mixed.run(&plan_autostart(true, exe, &mixed));
        mixed.run(&plan_autostart(false, exe, &mixed));
        assert_eq!(mixed.get(RUN_KEY, "Steam").as_deref(), Some("steam.exe"));
    }

    #[derive(Default, Clone, PartialEq, Debug)]
    struct Fake(RefCell<BTreeMap<String, BTreeMap<String, String>>>);

    impl Fake {
        fn with(values: &[(&str, &str, &str)]) -> Self {
            let f = Fake::default();
            for (k, n, v) in values {
                f.apply(&set(k, n, v));
            }
            f
        }
        fn snapshot(&self) -> BTreeMap<String, BTreeMap<String, String>> {
            self.0.borrow().clone()
        }
        fn apply(&self, op: &RegOp) {
            let mut m = self.0.borrow_mut();
            match op {
                RegOp::Set { key, name, value } => {
                    let key = key.to_lowercase();
                    let mut acc = String::new();
                    for part in key.split('\\') {
                        if !acc.is_empty() {
                            acc.push('\\');
                        }
                        acc.push_str(part);
                        m.entry(acc.clone()).or_default();
                    }
                    m.entry(key).or_default().insert(name.to_lowercase(), value.clone());
                }
                RegOp::DeleteValue { key, name } => {
                    if let Some(v) = m.get_mut(&key.to_lowercase()) {
                        v.remove(&name.to_lowercase());
                    }
                }
                RegOp::DeleteTree { key } => {
                    let k = key.to_lowercase();
                    let prefix = format!("{k}\\");
                    m.retain(|x, _| *x != k && !x.starts_with(&prefix));
                }
                RegOp::DeleteKeyIfEmpty { key } => {
                    let k = key.to_lowercase();
                    let prefix = format!("{k}\\");
                    let has_sub = m.keys().any(|x| x.starts_with(&prefix));
                    if !has_sub && m.get(&k).is_some_and(|v| v.is_empty()) {
                        m.remove(&k);
                    }
                }
            }
        }
        fn run(&self, ops: &[RegOp]) {
            for op in ops {
                self.apply(op);
            }
        }
    }

    impl RegRead for Fake {
        fn get(&self, key: &str, name: &str) -> Option<String> {
            self.0.borrow().get(&key.to_lowercase())?.get(&name.to_lowercase()).cloned()
        }
        fn exists(&self, key: &str) -> bool {
            self.0.borrow().contains_key(&key.to_lowercase())
        }
    }

    fn exe() -> PathBuf {
        PathBuf::from(r"C:\Program Files\Eksplorator\eksplorator.exe")
    }

    #[test]
    fn commands_are_quoted() {
        assert_eq!(folder_command(&exe()), r#""C:\Program Files\Eksplorator\eksplorator.exe" "%1""#);
        assert_eq!(win_e_command(&exe()), r#""C:\Program Files\Eksplorator\eksplorator.exe""#);
        assert_eq!(win_e_command(Path::new(r"\\?\C:\a b\e.exe")), r#""C:\a b\e.exe""#);
    }

    #[test]
    fn backup_round_trip() {
        for v in [None, Some(""), Some("open"), Some("=x"), Some("-")] {
            assert_eq!(decode_backup(&encode_backup(v)), Some(v.map(String::from)));
        }
        assert_eq!(decode_backup("garbage"), None);
    }

    /// Typical machine: HKCU has a Directory\shell key with no default, plus unrelated verbs.
    fn typical() -> Fake {
        Fake::with(&[
            (r"Software\Classes\Directory\shell\git_shell\command", "", "git.exe"),
            (r"Software\Other", "x", "1"),
            (r"Software\Classes\CLSID\{00000000-1111-2222-3333-444444444444}", "", "other app"),
        ])
    }

    #[test]
    fn folders_enable_then_disable_restores_everything() {
        let reg = typical();
        let before = reg.snapshot();
        reg.run(&plan_folders(true, &exe(), &reg));
        assert_eq!(reg.get(r"Software\Classes\Directory\shell", "").as_deref(), Some(VERB));
        assert_eq!(reg.get(r"Software\Classes\Drive\shell", "").as_deref(), Some(VERB));
        assert_eq!(
            reg.get(r"Software\Classes\Directory\shell\openineksplorator\command", "").as_deref(),
            Some(folder_command(&exe()).as_str())
        );
        assert!(status_from(&reg, &exe()).folders);
        assert!(!status_from(&reg, &exe()).win_e);
        // Enabling twice must not overwrite the backup with our own verb.
        reg.run(&plan_folders(true, &exe(), &reg));
        reg.run(&plan_folders(false, &exe(), &reg));
        assert_eq!(reg.snapshot(), before);
        assert!(!status_from(&reg, &exe()).folders);
    }

    #[test]
    fn folders_restore_a_previous_default_verb() {
        let reg = Fake::with(&[(r"Software\Classes\Directory\shell", "", "opennewwindow"), (r"Software\Classes\Drive\shell", "", "")]);
        let before = reg.snapshot();
        reg.run(&plan_folders(true, &exe(), &reg));
        reg.run(&plan_folders(true, &exe(), &reg));
        reg.run(&plan_folders(false, &exe(), &reg));
        assert_eq!(reg.snapshot(), before);
    }

    #[test]
    fn folders_disable_leaves_a_default_changed_by_someone_else() {
        let reg = Fake::default();
        reg.run(&plan_folders(true, &exe(), &reg));
        reg.apply(&set(r"Software\Classes\Directory\shell", "", "openinfiles"));
        reg.run(&plan_folders(false, &exe(), &reg));
        assert_eq!(reg.get(r"Software\Classes\Directory\shell", "").as_deref(), Some("openinfiles"));
        assert!(!reg.exists(r"Software\Classes\Directory\shell\openineksplorator"));
        assert!(!reg.exists(BACKUP_KEY));
    }

    #[test]
    fn folders_never_touch_folder_class() {
        let reg = Fake::default();
        for op in plan_folders(true, &exe(), &reg).iter().chain(plan_folders(false, &exe(), &reg).iter()) {
            let key = match op {
                RegOp::Set { key, .. } | RegOp::DeleteValue { key, .. } | RegOp::DeleteTree { key } | RegOp::DeleteKeyIfEmpty { key } => key,
            };
            assert!(!key.to_lowercase().starts_with(r"software\classes\folder"), "{key}");
        }
    }

    #[test]
    fn win_e_on_clean_machine_creates_and_deletes_subtree() {
        let reg = typical();
        let before = reg.snapshot();
        reg.run(&plan_win_e(true, &exe(), &reg));
        let cmd = format!(r"{WIN_E_KEY}\shell\opennewwindow\command");
        assert_eq!(reg.get(&cmd, "").as_deref(), Some(win_e_command(&exe()).as_str()));
        assert_eq!(reg.get(&cmd, "DelegateExecute").as_deref(), Some(""));
        assert!(status_from(&reg, &exe()).win_e);
        reg.run(&plan_win_e(true, &exe(), &reg));
        reg.run(&plan_win_e(false, &exe(), &reg));
        assert_eq!(reg.snapshot(), before);
        assert!(!status_from(&reg, &exe()).win_e);
    }

    #[test]
    fn win_e_restores_another_apps_hijack() {
        let cmd = format!(r"{WIN_E_KEY}\shell\opennewwindow\command");
        let reg = Fake::with(&[(&cmd, "", r#""C:\Files\Files.exe""#), (&cmd, "DelegateExecute", ""), (WIN_E_KEY, "", "x")]);
        let before = reg.snapshot();
        reg.run(&plan_win_e(true, &exe(), &reg));
        assert!(status_from(&reg, &exe()).win_e);
        reg.run(&plan_win_e(false, &exe(), &reg));
        assert_eq!(reg.snapshot(), before);
    }

    #[test]
    fn win_e_disable_without_backup_removes_only_our_values() {
        let cmd = format!(r"{WIN_E_KEY}\shell\opennewwindow\command");
        let reg = Fake::with(&[(&cmd, "", &win_e_command(&exe())), (&cmd, "DelegateExecute", ""), (&cmd, "keep", "1")]);
        reg.run(&plan_win_e(false, &exe(), &reg));
        assert_eq!(reg.get(&cmd, ""), None);
        assert_eq!(reg.get(&cmd, "DelegateExecute"), None);
        assert_eq!(reg.get(&cmd, "keep").as_deref(), Some("1"));
    }

    #[test]
    fn both_features_share_the_backup_key() {
        let reg = typical();
        let before = reg.snapshot();
        reg.run(&plan_folders(true, &exe(), &reg));
        reg.run(&plan_win_e(true, &exe(), &reg));
        reg.run(&plan_folders(false, &exe(), &reg));
        // Win+E backup still there.
        assert!(reg.get(BACKUP_KEY, B_WIN_E_KEY).is_some());
        assert!(status_from(&reg, &exe()).win_e);
        reg.run(&plan_win_e(false, &exe(), &reg));
        assert_eq!(reg.snapshot(), before);
    }

    #[test]
    fn status_wants_the_current_exe() {
        let reg = Fake::default();
        reg.run(&plan_folders(true, &exe(), &reg));
        reg.run(&plan_win_e(true, &exe(), &reg));
        let moved = PathBuf::from(r"D:\Apps\eksplorator.exe");
        assert_eq!(status_from(&reg, &moved), IntegrationStatus::default());
        let upper = PathBuf::from(r"C:\PROGRAM FILES\Eksplorator\EKSPLORATOR.EXE");
        assert_eq!(status_from(&reg, &upper), IntegrationStatus { folders: true, win_e: true });
    }

    #[test]
    #[cfg(not(windows))]
    fn stubs() {
        assert_eq!(integration_status(), IntegrationStatus::default());
        assert!(set_open_folders(true, &exe()).is_err());
        assert!(set_win_e(false, &exe()).is_err());
    }
}
