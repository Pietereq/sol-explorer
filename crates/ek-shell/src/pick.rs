//! The Windows "choose a folder" dialog (for "Wypakuj do…"). Blocks the calling
//! thread until closed, so call it off the UI thread.

use std::path::{Path, PathBuf};

/// The folder the person picked, or `None` when they cancelled.
pub fn pick_folder(title: &str, start: Option<&Path>) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        imp::pick_folder(title, start)
    }
    #[cfg(not(windows))]
    {
        let _ = (title, start);
        None
    }
}

#[cfg(windows)]
mod imp {
    use crate::util::wide_shell;
    use std::path::{Path, PathBuf};
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};

    pub fn pick_folder(title: &str, start: Option<&Path>) -> Option<PathBuf> {
        let inited = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let result = (|| unsafe {
            let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let opts = dlg.GetOptions().ok()?;
            dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
            let _ = dlg.SetTitle(&HSTRING::from(title));
            if let Some(s) = start {
                let w = wide_shell(s);
                let item: windows::core::Result<IShellItem> = SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None);
                if let Ok(item) = item {
                    let _ = dlg.SetFolder(&item);
                }
            }
            dlg.Show(None).ok()?;
            let item = dlg.GetResult().ok()?;
            let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = String::from_utf16_lossy(p.as_wide());
            CoTaskMemFree(Some(p.0 as *const _));
            Some(PathBuf::from(s))
        })();
        if inited {
            unsafe { CoUninitialize() };
        }
        result
    }
}
