//! Network side of updates: `curl.exe` (built into Windows 10 1803+ and 11) fetches the
//! release info and the installer, so the app itself carries no HTTP/TLS code.
//! The installer replaces the program and starts it again.

use std::path::Path;
use std::process::Command;

/// The system's own curl by its full path: a bare name would first match a file
/// lying next to this program (say, in Downloads).
fn curl_path() -> std::path::PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Path::new(&root).join("System32").join("curl.exe")
    } else {
        "curl".into()
    }
}

fn curl() -> Command {
    let mut c = Command::new(curl_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c.args(["--fail", "--silent", "--show-error", "--location", "--user-agent", "SolExplorer-updater"]);
    c
}

fn run(mut c: Command) -> Result<Vec<u8>, String> {
    let out = c.output().map_err(|e| ek_core::trf!("Nie można uruchomić curl: {e}", "Cannot run curl: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { ek_core::tr("Brak połączenia z GitHubem", "No connection to GitHub").into() } else { err })
    }
}

/// Body of a GET request (short timeout: this runs in the background).
pub fn http_get(url: &str) -> Result<String, String> {
    let mut c = curl();
    c.args(["--max-time", "20", "--header", "Accept: application/vnd.github+json", url]);
    String::from_utf8(run(c)?).map_err(|e| e.to_string())
}

/// Download `url` to `dest` (written next to it first, then renamed).
pub fn download(url: &str, dest: &Path) -> Result<(), String> {
    let part = dest.with_extension("part");
    let mut c = curl();
    c.args(["--max-time", "900", "--output"]).arg(&part).arg(url);
    run(c)?;
    std::fs::rename(&part, dest).map_err(|e| e.to_string())
}

/// Start the downloaded installer quietly; it closes Eksplorator, updates it and
/// starts it again. The caller should quit right after.
pub fn run_installer(installer: &Path) -> Result<(), String> {
    Command::new(installer)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
        .spawn()
        .map(|_| ())
        .map_err(|e| ek_core::trf!("Nie można uruchomić instalatora: {e}", "Cannot start the installer: {e}"))
}

#[cfg(all(test, windows))]
mod win_tests {
    #[test]
    fn curl_is_the_one_in_the_system_folder() {
        let p = super::curl_path();
        assert!(p.is_absolute() && p.exists(), "{p:?}");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn file_url(p: &Path) -> String {
        format!("file://{}", p.to_string_lossy().replace('\\', "/"))
    }

    #[test]
    fn get_and_download_work_and_report_errors() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("latest.json");
        std::fs::write(&src, "{\"tag_name\":\"v1.0.0\"}").unwrap();
        assert_eq!(http_get(&file_url(&src)).unwrap(), "{\"tag_name\":\"v1.0.0\"}");
        let dest = d.path().join("setup.exe");
        download(&file_url(&src), &dest).unwrap();
        assert!(dest.exists() && !dest.with_extension("part").exists());
        assert!(http_get(&file_url(&d.path().join("brak"))).is_err());
    }
}
