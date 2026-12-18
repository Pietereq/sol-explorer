//! `.lnk` shortcuts to Eksplorator on the desktop and in the Start menu (per user).
use std::path::{Path, PathBuf};

/// Where a shortcut goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutPlace {
    /// The user's desktop (`FOLDERID_Desktop`).
    Desktop,
    /// The user's Start menu programs (`FOLDERID_Programs`).
    StartMenu,
}

/// File name of the shortcut.
pub const SHORTCUT_NAME: &str = "Sol Explorer.lnk";

/// Full path of the shortcut inside `dir`.
pub fn shortcut_path(dir: &Path) -> PathBuf {
    dir.join(SHORTCUT_NAME)
}

/// Creates (or replaces) `Eksplorator.lnk` in `place`, pointing at `exe` with its icon.
/// Returns the shortcut's path. Uses COM: call on a background thread.
pub fn create_shortcut(place: ShortcutPlace, exe: &Path) -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        win::create(place, exe)
    }
    #[cfg(not(windows))]
    {
        let _ = (place, exe);
        Err(crate::UNSUPPORTED.into())
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::util::{ensure_com, wide_shell, win_err};
    use std::os::windows::ffi::OsStringExt;
    use windows::core::{Interface, GUID, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, SHGetKnownFolderPath, ShellLink, FOLDERID_Desktop, FOLDERID_Programs, KF_FLAG_DEFAULT};

    fn known_folder(id: &GUID) -> Result<PathBuf, String> {
        let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.map_err(|e| format!("Nie znaleziono folderu: {}", win_err(&e)))?;
        let path = PathBuf::from(std::ffi::OsString::from_wide(unsafe { p.as_wide() }));
        unsafe { CoTaskMemFree(Some(p.as_ptr() as *const _)) };
        Ok(path)
    }

    pub(super) fn create(place: ShortcutPlace, exe: &Path) -> Result<PathBuf, String> {
        ensure_com(true);
        let dir = known_folder(match place {
            ShortcutPlace::Desktop => &FOLDERID_Desktop,
            ShortcutPlace::StartMenu => &FOLDERID_Programs,
        })?;
        let lnk = shortcut_path(&dir);
        let fail = |e: windows::core::Error| format!("Nie można utworzyć skrótu „{}”: {}", lnk.display(), win_err(&e));
        let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.map_err(fail)?;
        let exe_w = wide_shell(exe);
        let work = exe.parent().map(wide_shell).unwrap_or_else(|| vec![0]);
        let desc: Vec<u16> = "Lekki, szybki eksplorator plików".encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            link.SetPath(PCWSTR(exe_w.as_ptr())).map_err(fail)?;
            link.SetWorkingDirectory(PCWSTR(work.as_ptr())).map_err(fail)?;
            link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0).map_err(fail)?;
            link.SetDescription(PCWSTR(desc.as_ptr())).map_err(fail)?;
        }
        let file: IPersistFile = link.cast().map_err(fail)?;
        let lnk_w = wide_shell(&lnk);
        unsafe { file.Save(PCWSTR(lnk_w.as_ptr()), true) }.map_err(fail)?;
        Ok(lnk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_in_dir() {
        assert_eq!(shortcut_path(Path::new("/x/Desktop")), Path::new("/x/Desktop/Sol Explorer.lnk"));
    }

    #[test]
    #[cfg(not(windows))]
    fn stub_errors() {
        assert!(create_shortcut(ShortcutPlace::Desktop, Path::new("/bin/true")).is_err());
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "writes Sol Explorer.lnk to the desktop"]
    fn smoke_desktop() {
        let exe = std::env::current_exe().expect("exe");
        let p = create_shortcut(ShortcutPlace::Desktop, &exe).expect("lnk");
        assert!(p.exists());
        let _ = std::fs::remove_file(p);
    }
}
