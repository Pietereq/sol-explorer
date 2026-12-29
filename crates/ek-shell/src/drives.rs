//! Drives: list, kind, free space, system drive.
use ek_core::DriveKind;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    /// `C:\` (with the trailing backslash).
    pub root: PathBuf,
    /// Volume label, or a Polish default name when the volume has none
    /// ("Dysk lokalny", "Dysk wymienny", …). Without the letter.
    pub label: String,
    pub kind: DriveKind,
    pub total: u64,
    pub free: u64,
}

// GetDriveTypeW results (System/WindowsProgramming DRIVE_*).
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn kind_from_drive_type(t: u32) -> DriveKind {
    match t {
        DRIVE_FIXED | DRIVE_RAMDISK => DriveKind::Fixed,
        DRIVE_REMOVABLE | DRIVE_CDROM => DriveKind::Removable,
        DRIVE_REMOTE => DriveKind::Network,
        _ => DriveKind::Other,
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn default_label(t: u32) -> &'static str {
    match t {
        DRIVE_FIXED | DRIVE_RAMDISK => ek_core::tr("Dysk lokalny", "Local Disk"),
        DRIVE_REMOVABLE => ek_core::tr("Dysk wymienny", "Removable Disk"),
        DRIVE_REMOTE => ek_core::tr("Dysk sieciowy", "Network Drive"),
        DRIVE_CDROM => ek_core::tr("Stacja dysków CD/DVD", "CD/DVD Drive"),
        _ => ek_core::tr("Dysk", "Drive"),
    }
}

/// Root of the volume holding `path`, as Windows wants it for
/// `GetDriveTypeW`: `C:\` or `\\server\share\`. `None` for relative paths.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn drive_root(path: &str) -> Option<String> {
    let s = crate::util::strip_verbatim(&path.replace('/', "\\"));
    if let Some(rest) = s.strip_prefix(r"\\") {
        let mut parts = rest.split('\\').filter(|p| !p.is_empty());
        return match (parts.next(), parts.next()) {
            (Some(server), Some(share)) => Some(format!(r"\\{server}\{share}\")),
            _ => None,
        };
    }
    let b = s.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| format!("{}:\\", (b[0] as char).to_ascii_uppercase()))
}

/// All mounted drives with label, kind and space. Can block on network or
/// optical drives: call from a background thread.
pub fn drives() -> Vec<Drive> {
    #[cfg(windows)]
    {
        win::drives()
    }
    #[cfg(not(windows))]
    {
        // Dev builds elsewhere: one "drive" for the root, so the sidebar tree works.
        vec![Drive { root: std::path::PathBuf::from("/"), label: ek_core::tr("System plików", "File system").into(), kind: DriveKind::Fixed, total: 0, free: 0 }]
    }
}

/// Kind of the drive holding `path` (UNC paths are `Network`).
/// Non-Windows: always `Fixed`.
pub fn drive_kind(path: &Path) -> DriveKind {
    #[cfg(windows)]
    {
        win::drive_kind(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        DriveKind::Fixed
    }
}

/// Root of the drive Windows is installed on (`%SystemDrive%\`, normally
/// `C:\`). Non-Windows: `/`.
pub fn system_drive() -> PathBuf {
    #[cfg(windows)]
    {
        let d = std::env::var("SystemDrive").ok().filter(|s| s.len() == 2 && s.ends_with(':')).unwrap_or_else(|| "C:".into());
        PathBuf::from(format!("{d}\\"))
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/")
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn drive_type(root: &str) -> u32 {
        let w = wide(root);
        unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) }
    }

    pub(super) fn drive_kind(path: &Path) -> DriveKind {
        let s = crate::util::strip_verbatim(&path.to_string_lossy().replace('/', "\\"));
        if s.starts_with(r"\\") {
            return DriveKind::Network;
        }
        match drive_root(&s) {
            Some(root) => kind_from_drive_type(drive_type(&root)),
            None => DriveKind::Other,
        }
    }

    pub(super) fn drives() -> Vec<Drive> {
        let mask = unsafe { GetLogicalDrives() };
        let mut out = Vec::new();
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let root = format!("{}:\\", (b'A' + i as u8) as char);
            let t = drive_type(&root);
            let w = wide(&root);
            let mut name = [0u16; 261];
            let label = match unsafe { GetVolumeInformationW(PCWSTR(w.as_ptr()), Some(&mut name[..]), None, None, None, None) } {
                Ok(()) => {
                    let n = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                    String::from_utf16_lossy(&name[..n]).trim().to_string()
                }
                Err(_) => String::new(),
            };
            let label = if label.is_empty() { default_label(t).to_string() } else { label };
            let (mut avail, mut total) = (0u64, 0u64);
            if unsafe { GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut avail as *mut u64), Some(&mut total as *mut u64), None) }.is_err() {
                avail = 0;
                total = 0;
            }
            out.push(Drive { root: PathBuf::from(root), label, kind: kind_from_drive_type(t), total, free: avail });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_type_mapping() {
        assert_eq!(kind_from_drive_type(DRIVE_FIXED), DriveKind::Fixed);
        assert_eq!(kind_from_drive_type(DRIVE_RAMDISK), DriveKind::Fixed);
        assert_eq!(kind_from_drive_type(DRIVE_REMOVABLE), DriveKind::Removable);
        assert_eq!(kind_from_drive_type(DRIVE_CDROM), DriveKind::Removable);
        assert_eq!(kind_from_drive_type(DRIVE_REMOTE), DriveKind::Network);
        assert_eq!(kind_from_drive_type(0), DriveKind::Other);
        assert_eq!(kind_from_drive_type(1), DriveKind::Other);
    }

    #[test]
    fn default_labels_are_polish() {
        assert_eq!(default_label(DRIVE_FIXED), "Dysk lokalny");
        assert_eq!(default_label(DRIVE_REMOVABLE), "Dysk wymienny");
        assert_eq!(default_label(DRIVE_REMOTE), "Dysk sieciowy");
        assert_eq!(default_label(DRIVE_CDROM), "Stacja dysków CD/DVD");
        assert_eq!(default_label(0), "Dysk");
    }

    #[test]
    fn drive_roots() {
        assert_eq!(drive_root(r"C:\Users\ja").as_deref(), Some(r"C:\"));
        assert_eq!(drive_root(r"d:").as_deref(), Some(r"D:\"));
        assert_eq!(drive_root(r"\\?\E:\x").as_deref(), Some(r"E:\"));
        assert_eq!(drive_root(r"\\srv\share\a\b").as_deref(), Some(r"\\srv\share\"));
        assert_eq!(drive_root(r"\\?\UNC\srv\share\a").as_deref(), Some(r"\\srv\share\"));
        assert_eq!(drive_root(r"\\srv").as_deref(), None);
        assert_eq!(drive_root(r"relative\x").as_deref(), None);
    }

    #[test]
    #[cfg(not(windows))]
    fn stubs_compile_and_return_unsupported() {
        let d = drives();
        assert_eq!(d.len(), 1, "one root drive so the sidebar tree works in dev builds");
        assert_eq!(d[0].root, PathBuf::from("/"));
        assert_eq!(drive_kind(Path::new("/home")), DriveKind::Fixed);
        assert_eq!(system_drive(), PathBuf::from("/"));
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "needs a real Windows machine"]
    fn smoke_drives() {
        let sys = system_drive();
        let all = drives();
        assert!(all.iter().any(|d| d.root == sys && d.kind == DriveKind::Fixed && d.total > 0));
        assert_eq!(drive_kind(&sys.join("Windows")), DriveKind::Fixed);
    }
}
