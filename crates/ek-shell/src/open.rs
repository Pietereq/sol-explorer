//! Opening files with their default application and the Properties dialog.
use std::path::{Path, PathBuf};

/// Opens `path` with its default application (default verb, like a double
/// click in Explorer; unknown types get the "Open with" dialog). May block
/// briefly on network paths. Errors are dropped; see [`try_open`].
pub fn open(path: &Path) {
    let _ = try_open(path);
}

/// [`open`] with a Polish error message. Non-Windows: error.
pub fn try_open(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::open(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(crate::unsupported().into())
    }
}

/// A terminal window in `dir`: Windows Terminal, else PowerShell.
pub fn open_terminal(dir: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        // wt treats ";" as "next command" even inside an argument.
        let escaped = dir.to_string_lossy().replace(';', "\\;");
        if std::process::Command::new("wt.exe").arg("-d").arg(escaped).spawn().is_ok() {
            return Ok(());
        }
        std::process::Command::new("powershell.exe")
            .current_dir(dir)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map(drop)
            .map_err(|e| ek_core::trf!("Nie można otworzyć terminala: {e}", "Cannot open the terminal: {e}"))
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        Err(crate::unsupported().into())
    }
}

/// Shows the Windows Properties dialog for `paths` (one dialog for several
/// items, as in Explorer). Returns at once; the dialog is modeless.
/// Errors are dropped; see [`try_reveal_properties`].
pub fn reveal_properties(paths: &[PathBuf]) {
    let _ = try_reveal_properties(paths);
}

/// [`reveal_properties`] with a Polish error message. Non-Windows: error.
pub fn try_reveal_properties(paths: &[PathBuf]) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::properties(paths)
    }
    #[cfg(not(windows))]
    {
        let _ = paths;
        Err(crate::unsupported().into())
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::util::{ensure_com, item_array, wide_shell, win_err};
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::UI::Shell::{SHMultiFileProperties, ShellExecuteExW, BHID_DataObject, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    pub(super) fn open(path: &Path) -> Result<(), String> {
        ensure_com(true);
        let file = wide_shell(path);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            // NOASYNC: the caller may be a short-lived background thread.
            fMask: SEE_MASK_NOASYNC,
            lpFile: PCWSTR(file.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }.map_err(|e| ek_core::trf!("Nie można otworzyć „{}”: {}", "Cannot open “{}”: {}", path.display(), win_err(&e)))
    }

    pub(super) fn properties(paths: &[PathBuf]) -> Result<(), String> {
        ensure_com(true);
        let items = item_array(paths)?;
        let data: IDataObject =
            unsafe { items.BindToHandler(None, &BHID_DataObject) }.map_err(|e| ek_core::trf!("Nie można pokazać właściwości: {}", "Cannot show the properties: {}", win_err(&e)))?;
        unsafe { SHMultiFileProperties(&data, 0) }.map_err(|e| ek_core::trf!("Nie można pokazać właściwości: {}", "Cannot show the properties: {}", win_err(&e)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(windows))]
    fn stubs_compile_and_return_unsupported() {
        assert!(try_open(Path::new("/tmp")).is_err());
        assert!(try_reveal_properties(&[PathBuf::from("/tmp")]).is_err());
        open(Path::new("/tmp"));
        reveal_properties(&[PathBuf::from("/tmp")]);
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "interactive: opens Explorer and a Properties dialog"]
    fn smoke_open_and_properties() {
        try_open(&std::env::temp_dir()).unwrap();
        try_reveal_properties(&[std::env::temp_dir()]).unwrap();
        assert!(try_open(Path::new(r"C:\nie\istnieje\x.txt")).is_err());
    }
}
