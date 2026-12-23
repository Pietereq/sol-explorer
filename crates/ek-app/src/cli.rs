//! What to show at start (or when another launch forwards its arguments):
//! `eksplorator.exe "C:\folder"`, a file path (open its folder, select it),
//! Explorer-style `/select,<path>`, `shell:`/`::{CLSID}` monikers.
use std::path::{Path, PathBuf};

/// "Ten komputer" (This PC) as a shell namespace item.
const THIS_PC_CLSID: &str = "::{20d04fe0-3aea-1069-a2d8-08002b30309d}";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StartTarget {
    /// No (usable) argument: the usual start folder.
    #[default]
    Default,
    /// "Ten komputer".
    ThisPc,
    /// Open this folder.
    Folder(PathBuf),
    /// Open the file's folder and select the file.
    SelectFile(PathBuf),
    /// A file dialog of another program asked to be filled in (Ctrl+Alt+O).
    Pick { hwnd: isize, title: String },
}

/// What kind of item a path is: Some(true) folder, Some(false) file, None missing.
/// Passed by the uninstaller: undo the Windows integration (folders, Win+E, autostart).
pub const UNINSTALL_FLAG: &str = "--uninstall";

pub fn is_uninstall(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| a.eq_ignore_ascii_case(UNINSTALL_FLAG))
}

pub fn probe(p: &Path) -> Option<bool> {
    std::fs::metadata(p).ok().map(|m| m.is_dir())
}

/// Parses the arguments (without the program name). `cwd` resolves relative paths;
/// `kind` tells folders from files (see [`probe`]).
pub fn parse(args: &[String], cwd: &Path, kind: impl Fn(&Path) -> Option<bool>) -> StartTarget {
    let mut select = false;
    for raw in args {
        let mut a = raw.trim().to_string();
        // Explorer-style switches: /e, /n, /root,<x>, /select,<x> (also combined "/e,/select,x").
        loop {
            if let Some(rest) = strip_switch(&a, &["/select,", "-select,"]) {
                select = true;
                a = rest;
            } else if let Some(rest) = strip_switch(&a, &["/root,", "/e,", "/n,"]) {
                a = rest;
            } else {
                break;
            }
        }
        let a = a.trim_matches('"').trim();
        let lower = a.to_lowercase();
        if a.is_empty() || matches!(lower.as_str(), "/e" | "/n" | "/separate" | "/select" | "-select") {
            if matches!(lower.as_str(), "/select" | "-select") {
                select = true;
            }
            continue;
        }
        if lower.starts_with("shell:") {
            return if lower == "shell:mycomputerfolder" { StartTarget::ThisPc } else { StartTarget::Default };
        }
        if lower.starts_with("::") {
            return if lower.starts_with(THIS_PC_CLSID) { StartTarget::ThisPc } else { StartTarget::Default };
        }
        // "/x" is a switch unless something with that name exists ("/dir" is a valid path).
        if lower.starts_with('-') || (lower.starts_with('/') && cfg!(windows) && kind(Path::new(a)).is_none()) {
            continue; // unknown switch
        }
        return resolve(a, cwd, select, &kind);
    }
    StartTarget::Default
}

/// `a` without the first matching prefix (ASCII case-insensitive), trimmed.
fn strip_switch(a: &str, prefixes: &[&str]) -> Option<String> {
    prefixes.iter().find_map(|p| a.get(..p.len()).filter(|h| h.eq_ignore_ascii_case(p)).map(|_| a[p.len()..].trim().to_string()))
}

fn resolve(a: &str, cwd: &Path, select: bool, kind: &impl Fn(&Path) -> Option<bool>) -> StartTarget {
    let mut s = a.to_string();
    // "C:" means the drive root here, not "current directory on C:".
    if s.len() == 2 && s.ends_with(':') && s.as_bytes()[0].is_ascii_alphabetic() {
        s.push('\\');
    }
    let p = PathBuf::from(&s);
    let drive_abs = s.len() >= 3 && s.as_bytes()[1] == b':' && matches!(s.as_bytes()[2], b'\\' | b'/');
    let p = if p.is_absolute() || drive_abs || s.starts_with('\\') || s.starts_with('/') { p } else { cwd.join(p) };
    match kind(&p) {
        Some(true) if !select => StartTarget::Folder(p),
        Some(_) => {
            if p.parent().is_some() {
                StartTarget::SelectFile(p)
            } else {
                StartTarget::Folder(p)
            }
        }
        None => StartTarget::Default,
    }
}

impl StartTarget {
    /// Folder to open and the item to select in it ("" = "Ten komputer").
    pub fn folder_and_selection(&self, default: &Path) -> (PathBuf, Option<PathBuf>) {
        match self {
            StartTarget::Default | StartTarget::Pick { .. } => (default.to_path_buf(), None),
            StartTarget::ThisPc => (PathBuf::new(), None),
            StartTarget::Folder(p) => (p.clone(), None),
            StartTarget::SelectFile(p) => match p.parent() {
                Some(dir) => (dir.to_path_buf(), Some(p.clone())),
                None => (p.clone(), None),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_flag_is_recognised_after_the_program_name() {
        assert!(is_uninstall(&s(&["eksplorator.exe", "--UNINSTALL"])));
        assert!(!is_uninstall(&s(&["--uninstall"])), "the program name itself doesn't count");
        assert!(!is_uninstall(&s(&["eksplorator.exe", "C:\\"])));
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    /// Fake disk: <root>, <root>/sub are folders, <root>/a.txt is a file, where <root>
    /// is `/data`, or `C:\\data` on Windows (there a leading `/` is a switch).
    fn root() -> &'static str {
        if cfg!(windows) { "C:\\data" } else { "/data" }
    }

    fn at(rel: &str) -> String {
        let sep = if cfg!(windows) { '\\' } else { '/' };
        if rel.is_empty() { root().to_string() } else { format!("{}{sep}{}", root(), rel.replace('/', &sep.to_string())) }
    }

    fn kind(p: &Path) -> Option<bool> {
        // cwd.join adds a backslash on Windows.
        let s = p.to_str()?;
        let s = s.replace('\\', "/");
        let s = s.as_str();
        let at = |rel: &str| at(rel).replace('\\', "/");
        if s == at("") || s == at("sub") || s == "C:/" {
            Some(true)
        } else if s == at("a.txt") {
            Some(false)
        } else {
            None
        }
    }

    fn cwd() -> PathBuf {
        PathBuf::from(root())
    }

    #[test]
    fn no_args_is_default() {
        assert_eq!(parse(&[], &cwd(), kind), StartTarget::Default);
        assert_eq!(parse(&s(&["", "  "]), &cwd(), kind), StartTarget::Default);
    }

    #[test]
    fn folder_and_file() {
        assert_eq!(parse(&[at("")], &cwd(), kind), StartTarget::Folder(at("").into()));
        assert_eq!(parse(&[format!("\"{}\"", at("sub"))], &cwd(), kind), StartTarget::Folder(at("sub").into()));
        assert_eq!(parse(&[at("a.txt")], &cwd(), kind), StartTarget::SelectFile(at("a.txt").into()));
    }

    #[test]
    fn relative_paths_use_cwd() {
        assert_eq!(parse(&s(&["sub"]), &cwd(), kind), StartTarget::Folder(at("sub").into()));
        assert_eq!(parse(&s(&["a.txt"]), &cwd(), kind), StartTarget::SelectFile(at("a.txt").into()));
    }

    #[test]
    fn missing_path_is_default() {
        assert_eq!(parse(&s(&["/nope"]), &cwd(), kind), StartTarget::Default);
    }

    #[test]
    fn shell_monikers() {
        assert_eq!(parse(&s(&["shell:MyComputerFolder"]), &cwd(), kind), StartTarget::ThisPc);
        assert_eq!(parse(&s(&["::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"]), &cwd(), kind), StartTarget::ThisPc);
        assert_eq!(parse(&s(&["shell:RecycleBinFolder"]), &cwd(), kind), StartTarget::Default);
        assert_eq!(parse(&s(&["::{645FF040-5081-101B-9F08-00AA002F954E}"]), &cwd(), kind), StartTarget::Default);
        assert_eq!(parse(&s(&["/e,::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"]), &cwd(), kind), StartTarget::ThisPc);
    }

    #[test]
    fn explorer_select_switch() {
        assert_eq!(parse(&[format!("/select,{}", at("a.txt"))], &cwd(), kind), StartTarget::SelectFile(at("a.txt").into()));
        assert_eq!(parse(&[format!("/select,\"{}\"", at("sub"))], &cwd(), kind), StartTarget::SelectFile(at("sub").into()));
        assert_eq!(parse(&["/select".to_string(), at("a.txt")], &cwd(), kind), StartTarget::SelectFile(at("a.txt").into()));
        assert_eq!(parse(&["-select".to_string(), at("sub")], &cwd(), kind), StartTarget::SelectFile(at("sub").into()));
        assert_eq!(parse(&[format!("/e,{}", at(""))], &cwd(), kind), StartTarget::Folder(at("").into()));
    }

    #[test]
    fn unknown_switches_are_skipped() {
        assert_eq!(parse(&["--verbose".to_string(), at("")], &cwd(), kind), StartTarget::Folder(at("").into()));
    }

    #[test]
    fn bare_drive_letter_is_root() {
        assert_eq!(parse(&s(&["C:"]), &cwd(), kind), StartTarget::Folder("C:\\".into()));
        // `"%1"` with a drive root is `"C:\"`, which the C runtime rules turn into `C:"`.
        assert_eq!(parse(&s(&["C:\""]), &cwd(), kind), StartTarget::Folder("C:\\".into()));
    }

    #[test]
    fn folder_and_selection() {
        let home = Path::new("/home/u");
        assert_eq!(StartTarget::Default.folder_and_selection(home), (home.to_path_buf(), None));
        assert_eq!(StartTarget::ThisPc.folder_and_selection(home), (PathBuf::new(), None));
        assert_eq!(
            StartTarget::SelectFile("/data/a.txt".into()).folder_and_selection(home),
            (PathBuf::from("/data"), Some(PathBuf::from("/data/a.txt")))
        );
    }
}
