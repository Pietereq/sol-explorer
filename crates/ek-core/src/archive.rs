//! Archives browsed like folders and extracted: ZIP, 7z, RAR, tar (plain, .gz, .bz2,
//! .xz, .zst) and single compressed files (.gz, .bz2, .xz, .zst). Listing adds the
//! folders implied by paths; extracting skips names that would escape the target.

use crate::CancelToken;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct ArcItem {
    /// Inside path, '/'-separated, without a trailing '/'.
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl ArcItem {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comp {
    None,
    Gz,
    Bz2,
    Xz,
    Zst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Zip,
    SevenZ,
    Rar,
    Tar(Comp),
    /// One compressed file (`notes.txt.gz`).
    Single(Comp),
}

/// (ending, format), longest endings first so `.tar.gz` wins over `.gz`.
const ENDINGS: &[(&str, Format)] = &[
    (".tar.gz", Format::Tar(Comp::Gz)),
    (".tar.bz2", Format::Tar(Comp::Bz2)),
    (".tar.xz", Format::Tar(Comp::Xz)),
    (".tar.zst", Format::Tar(Comp::Zst)),
    (".tgz", Format::Tar(Comp::Gz)),
    (".tbz2", Format::Tar(Comp::Bz2)),
    (".tbz", Format::Tar(Comp::Bz2)),
    (".txz", Format::Tar(Comp::Xz)),
    (".tzst", Format::Tar(Comp::Zst)),
    (".tar", Format::Tar(Comp::None)),
    (".zip", Format::Zip),
    (".7z", Format::SevenZ),
    (".rar", Format::Rar),
    (".gz", Format::Single(Comp::Gz)),
    (".bz2", Format::Single(Comp::Bz2)),
    (".xz", Format::Single(Comp::Xz)),
    (".zst", Format::Single(Comp::Zst)),
];

fn file_name(p: &Path) -> String {
    p.to_string_lossy().rsplit(['/', '\\']).next().unwrap_or_default().to_string()
}

fn split_ending(p: &Path) -> Option<(String, Format)> {
    let name = file_name(p);
    let low = name.to_lowercase();
    ENDINGS
        .iter()
        .find(|(e, _)| low.len() > e.len() && low.ends_with(e))
        .map(|(e, f)| (name[..name.len() - e.len()].to_string(), *f))
}

fn format_of(p: &Path) -> Option<Format> {
    split_ending(p).map(|(_, f)| f)
}

/// Name for a folder holding the archive's contents: `pack.tar.gz` → `pack`.
pub fn stem_name(p: &Path) -> String {
    split_ending(p).map(|(stem, _)| stem).unwrap_or_else(|| file_name(p))
}

fn decompress(file: &Path, comp: Comp) -> io::Result<Box<dyn io::Read>> {
    let f = io::BufReader::new(std::fs::File::open(file)?);
    Ok(match comp {
        Comp::None => Box::new(f),
        Comp::Gz => Box::new(flate2::read::MultiGzDecoder::new(f)),
        Comp::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(f)),
        Comp::Xz => Box::new(lzma_rust2::XzReader::new(f, true)),
        Comp::Zst => Box::new(ruzstd::decoding::StreamingDecoder::new(f).map_err(io::Error::other)?),
    })
}

/// ZIP / 7z errors: a missing password in words people understand.
fn lib_err(e: impl std::fmt::Display) -> io::Error {
    let t = e.to_string();
    if t.to_lowercase().contains("password") {
        io::Error::other(crate::tr("Archiwum jest chronione hasłem", "The archive is protected with a password"))
    } else {
        io::Error::other(t)
    }
}

/// RAR errors in words people understand.
fn rar_err(e: unrar::error::UnrarError) -> io::Error {
    use unrar::error::Code;
    match e.code {
        Code::MissingPassword | Code::BadPassword => io::Error::other(crate::tr("Archiwum jest chronione hasłem", "The archive is protected with a password")),
        Code::BadArchive | Code::UnknownFormat => io::Error::other(crate::tr("To nie jest poprawne archiwum RAR", "This is not a valid RAR archive")),
        Code::BadData => io::Error::other(crate::tr("Archiwum jest uszkodzone", "The archive is damaged")),
        _ => io::Error::other(crate::trf!("Błąd RAR: {e}", "RAR error: {e}")),
    }
}

fn list_rar(file: &Path, password: Option<&str>) -> io::Result<Vec<ArcItem>> {
    let mut out = Vec::new();
    let archive = match password {
        Some(p) => unrar::Archive::with_password(file, p),
        None => unrar::Archive::new(file),
    };
    for e in archive.open_for_listing().map_err(rar_err)? {
        let e = e.map_err(rar_err)?;
        let Some(path) = clean(&e.filename.to_string_lossy()) else { continue };
        out.push(ArcItem { path, is_dir: e.is_directory(), size: e.unpacked_size, modified: dos_time(e.file_time) });
    }
    Ok(out)
}

/// MS-DOS date/time (local time, 2 s steps) as RAR stores it.
fn dos_time(t: u32) -> Option<SystemTime> {
    let (date, time) = (t >> 16, t & 0xffff);
    let (y, m, d) = (1980 + (date >> 9) as i64, (date >> 5) & 15, date & 31);
    if m == 0 || d == 0 {
        return None;
    }
    let s = unix_secs(y, m, d, time >> 11, (time >> 5) & 63, (time & 31) * 2);
    (s > 0).then(|| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s as u64))
}

/// Like [`dos_time`], as the real moment (it is stored in local time).
fn dos_time_local(t: u32) -> Option<SystemTime> {
    let (date, time) = (t >> 16, t & 0xffff);
    let part = |v: u32| v as u8;
    local_time(1980 + (date >> 9) as u16, part((date >> 5) & 15), part(date & 31), part(time >> 11), part((time >> 5) & 63), part((time & 31) * 2))
}

/// A local date and time, with the daylight saving rule that applied on that day.
fn local_time(y: u16, m: u8, d: u8, hh: u8, mm: u8, ss: u8) -> Option<SystemTime> {
    if m == 0 || d == 0 {
        return None;
    }
    #[cfg(windows)]
    let (y, m, d, hh, mm, ss) = {
        use windows::Win32::Foundation::SYSTEMTIME;
        use windows::Win32::System::Time::TzSpecificLocalTimeToSystemTime;
        let w = |v: u8| v as u16;
        let local = SYSTEMTIME { wYear: y, wMonth: w(m), wDay: w(d), wHour: w(hh), wMinute: w(mm), wSecond: w(ss), ..Default::default() };
        let mut utc = SYSTEMTIME::default();
        unsafe { TzSpecificLocalTimeToSystemTime(None, &local, &mut utc) }.ok()?;
        (utc.wYear, utc.wMonth as u8, utc.wDay as u8, utc.wHour as u8, utc.wMinute as u8, utc.wSecond as u8)
    };
    let s = unix_secs(y as i64, m as u32, d as u32, hh as u32, mm as u32, ss as u32);
    (s > 0).then(|| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s as u64))
}

/// Windows' "came from the internet" mark of a file (`Zone.Identifier` stream).
fn download_mark(file: &Path) -> Option<Vec<u8>> {
    if cfg!(windows) { std::fs::read(mark_path(file)).ok() } else { None }
}

/// Passed on to what is taken out of a downloaded archive, so Windows still warns
/// before running it. Best effort: FAT drives cannot store it.
fn set_download_mark(file: &Path, mark: Option<&[u8]>) {
    if let Some(m) = mark {
        let _ = std::fs::write(mark_path(file), m);
    }
}

fn mark_path(file: &Path) -> PathBuf {
    let mut p = crate::long_path(file).into_os_string();
    p.push(":Zone.Identifier");
    p.into()
}

fn list_tar(file: &Path, comp: Comp) -> io::Result<Vec<ArcItem>> {
    let mut a = tar::Archive::new(decompress(file, comp)?);
    let mut out = Vec::new();
    for e in a.entries()? {
        let e = e?;
        let kind = e.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            continue;
        }
        let Some(path) = clean(&String::from_utf8_lossy(&e.path_bytes())) else { continue };
        let modified = e.header().mtime().ok().filter(|&t| t > 0).map(|t| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(t));
        out.push(ArcItem { path, is_dir: kind.is_dir(), size: e.header().size().unwrap_or(0), modified });
    }
    Ok(out)
}

fn single_item(file: &Path) -> ArcItem {
    let modified = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    ArcItem { path: stem_name(file), is_dir: false, size: 0, modified }
}

/// Counts bytes read through it (progress), and pauses or stops in mid-file.
struct Counted<'a, R> {
    inner: R,
    done: &'a AtomicU64,
    cancel: &'a CancelToken,
}

/// Not `ErrorKind::Interrupted`: `io::copy` would simply try again.
fn cancelled() -> io::Error {
    io::Error::other(crate::tr("Anulowano", "Cancelled"))
}

impl<R: io::Read> io::Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.checkpoint() {
            return Err(cancelled());
        }
        let n = self.inner.read(buf)?;
        self.done.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// Opened like a folder (double click).
pub fn is_archive(p: &Path) -> bool {
    format_of(p).is_some()
}

/// Normalised inside path, or `None` for names that would leave the archive's folder.
fn clean(name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    let mut parts = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.contains(':') => return None,
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Every item, with the folders that only appear inside paths added. ZIP stores local
/// time without a zone: `local_offset_secs` (local minus UTC) turns it into real time.
pub fn list(file: &Path, local_offset_secs: i32) -> io::Result<Vec<ArcItem>> {
    list_with(file, local_offset_secs, None)
}

/// An error that a password would solve.
pub fn needs_password(error: &str) -> bool {
    error.contains("hasłem") || error.contains("password")
}

/// [`list`] for archives that hide even their names behind a password (7z, RAR).
pub fn list_with(file: &Path, local_offset_secs: i32, password: Option<&str>) -> io::Result<Vec<ArcItem>> {
    let raw = match format_of(file) {
        Some(Format::Zip) => list_zip(file, local_offset_secs)?,
        Some(Format::SevenZ) => list_7z(file, password)?,
        Some(Format::Rar) => list_rar(file, password)?,
        Some(Format::Tar(c)) => list_tar(file, c)?,
        Some(Format::Single(_)) => vec![single_item(file)],
        None => return Err(io::Error::other(crate::tr("To nie jest obsługiwane archiwum", "This archive type is not supported"))),
    };
    let mut all: BTreeMap<String, ArcItem> = BTreeMap::new();
    for it in raw {
        // Every parent folder exists, even without its own entry.
        let mut acc = String::new();
        let parts: Vec<&str> = it.path.split('/').collect();
        for part in &parts[..parts.len() - 1] {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            all.entry(acc.clone()).or_insert_with(|| ArcItem { path: acc.clone(), is_dir: true, size: 0, modified: None });
        }
        all.insert(it.path.clone(), it);
    }
    Ok(all.into_values().collect())
}

/// Seconds since the Unix epoch of a civil date (proleptic Gregorian).
fn unix_secs(y: i64, m: u32, d: u32, hh: u32, mm: u32, ss: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + (hh * 3600 + mm * 60 + ss) as i64
}

fn list_zip(file: &Path, local_offset_secs: i32) -> io::Result<Vec<ArcItem>> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(file)?).map_err(io::Error::other)?;
    let mut out = Vec::with_capacity(z.len());
    for i in 0..z.len() {
        let f = z.by_index_raw(i).map_err(io::Error::other)?; // names are readable without a password
        let Some(path) = f.name().ok().and_then(|n| clean(&n)) else { continue };
        let modified = f.last_modified().and_then(|t| {
            let s = unix_secs(t.year() as i64, t.month() as u32, t.day() as u32, t.hour() as u32, t.minute() as u32, t.second() as u32)
                - local_offset_secs as i64;
            (s > 0).then(|| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s as u64))
        });
        out.push(ArcItem { path, is_dir: f.is_dir(), size: f.size(), modified });
    }
    Ok(out)
}

fn list_7z(file: &Path, password: Option<&str>) -> io::Result<Vec<ArcItem>> {
    let password = password.map_or_else(sevenz_rust2::Password::empty, sevenz_rust2::Password::from);
    let r = sevenz_rust2::ArchiveReader::open(file, password).map_err(lib_err)?;
    Ok(r.archive()
        .files
        .iter()
        .filter_map(|e| {
            let path = clean(e.name())?;
            let modified = e.has_last_modified_date.then(|| SystemTime::from(e.last_modified_date()));
            Some(ArcItem { path, is_dir: e.is_directory(), size: e.size(), modified })
        })
        .collect())
}

/// "Extract here": a lone top-level item goes straight into the folder (no wrapper
/// folder around one folder); several items get a folder named after the archive.
pub fn needs_own_folder(items: &[ArcItem]) -> bool {
    children(items, "").len() != 1
}

/// Inside paths that extract the whole archive (its top-level items).
pub fn whole(items: &[ArcItem]) -> Vec<String> {
    children(items, "").iter().map(|i| i.path.clone()).collect()
}

/// Direct children of `inner` ("" = the archive's top level).
pub fn children<'a>(items: &'a [ArcItem], inner: &str) -> Vec<&'a ArcItem> {
    items
        .iter()
        .filter(|i| match i.path.rsplit_once('/') {
            Some((parent, _)) => parent == inner,
            None => inner.is_empty(),
        })
        .collect()
}

/// The name each requested item gets in `dest`: its own, or "name (2)" when that
/// is taken, so extracting never writes over what is already there.
fn top_names<'a>(requested: &'a [String], dest: &Path) -> Vec<(&'a str, String)> {
    let mut used = std::collections::HashSet::new();
    requested
        .iter()
        .map(|r| {
            let leaf = r.rsplit('/').next().unwrap_or(r);
            let mut name = crate::unique_name(dest, leaf);
            let mut n = 2;
            while !used.insert(name.to_lowercase()) {
                name = crate::unique_name(dest, &format!("{leaf} ({n})"));
                n += 1;
            }
            (r.as_str(), name)
        })
        .collect()
}

/// Where an inside path goes under `dest`, given the requested item it belongs to.
fn target_for(name: &str, tops: &[(&str, String)], dest: &Path) -> Option<PathBuf> {
    tops.iter().find_map(|(r, top)| {
        if name == *r {
            return Some(dest.join(top));
        }
        let rest = name.strip_prefix(*r)?.strip_prefix('/')?;
        Some(dest.join(top).join(rest))
    })
}

/// `t`, or a free name next to it (an archive can hold two names that differ only
/// in letter case).
fn free_path(t: PathBuf) -> PathBuf {
    match (t.exists(), t.parent(), t.file_name()) {
        (true, Some(dir), Some(leaf)) => dir.join(crate::unique_name(dir, &leaf.to_string_lossy())),
        _ => t,
    }
}

/// Extract the given inside paths (folders with everything in them) into `dest`,
/// keeping each item's own name at the top. Returns the top-level paths written.
/// `done` counts bytes written (for progress against the listed sizes).
pub fn extract(file: &Path, inners: &[String], dest: &Path, cancel: &CancelToken, done: &AtomicU64) -> io::Result<Vec<PathBuf>> {
    extract_with(file, None, inners, dest, cancel, done)
}

/// [`extract`] for a password-protected ZIP, 7z or RAR.
pub fn extract_with(
    file: &Path,
    password: Option<&str>,
    inners: &[String],
    dest: &Path,
    cancel: &CancelToken,
    done: &AtomicU64,
) -> io::Result<Vec<PathBuf>> {
    let names = top_names(inners, dest);
    let tops: Vec<PathBuf> = names.iter().map(|(_, n)| dest.join(n)).collect();
    let mark = download_mark(file);
    let write = |name: &str, is_dir: bool, modified: Option<SystemTime>, data: &mut dyn io::Read| -> io::Result<()> {
        let Some(t) = target_for(name, &names, dest) else { return Ok(()) };
        if is_dir {
            return std::fs::create_dir_all(&t);
        }
        if let Some(p) = t.parent() {
            std::fs::create_dir_all(p)?;
        }
        let t = free_path(t);
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&t)?;
        if let Err(e) = io::copy(&mut Counted { inner: data, done, cancel }, &mut out) {
            // Don't leave a cut-off file behind.
            drop(out);
            let _ = std::fs::remove_file(&t);
            return Err(e);
        }
        // The mark first: writing it changes the date.
        set_download_mark(&t, mark.as_deref());
        if let Some(m) = modified {
            let _ = out.set_modified(m);
        }
        Ok(())
    };
    let sevenz_password = || password.map_or_else(sevenz_rust2::Password::empty, sevenz_rust2::Password::from);
    match format_of(file) {
        Some(Format::Zip) => {
            let mut z = zip::ZipArchive::new(std::fs::File::open(file)?).map_err(io::Error::other)?;
            for i in 0..z.len() {
                if cancel.checkpoint() {
                    return Err(cancelled());
                }
                let mut f = match password {
                    Some(p) => z.by_index_decrypt(i, p.as_bytes()),
                    None => z.by_index(i),
                }
                .map_err(lib_err)?;
                let Some(name) = f.name().ok().and_then(|n| clean(&n)) else { continue };
                let is_dir = f.is_dir();
                let modified = f.last_modified().and_then(|t| local_time(t.year(), t.month(), t.day(), t.hour(), t.minute(), t.second()));
                write(&name, is_dir, modified, &mut f)?;
            }
        }
        Some(Format::SevenZ) => {
            let mut r = sevenz_rust2::ArchiveReader::open(file, sevenz_password()).map_err(lib_err)?;
            let mut failed: Option<io::Error> = None;
            r.for_each_entries(|e, data| {
                if cancel.checkpoint() {
                    failed = Some(cancelled());
                    return Ok(false);
                }
                let modified = e.has_last_modified_date.then(|| SystemTime::from(e.last_modified_date()));
                if let Some(name) = clean(e.name()) {
                    if let Err(err) = write(&name, e.is_directory(), modified, data) {
                        failed = Some(err);
                        return Ok(false);
                    }
                }
                Ok(true)
            })
            .map_err(lib_err)?;
            if let Some(e) = failed {
                return Err(e);
            }
        }
        Some(Format::Rar) => {
            let archive = match password {
                Some(p) => unrar::Archive::with_password(file, p),
                None => unrar::Archive::new(file),
            };
            let mut a = archive.open_for_processing().map_err(rar_err)?;
            while let Some(h) = a.read_header().map_err(rar_err)? {
                if cancel.checkpoint() {
                    return Err(cancelled());
                }
                let e = h.entry();
                let target = clean(&e.filename.to_string_lossy()).and_then(|n| target_for(&n, &names, dest));
                a = match target {
                    Some(t) if e.is_directory() => {
                        std::fs::create_dir_all(&t)?;
                        h.skip().map_err(rar_err)?
                    }
                    Some(t) => {
                        if let Some(p) = t.parent() {
                            std::fs::create_dir_all(p)?;
                        }
                        let size = e.unpacked_size;
                        let t = free_path(t);
                        let modified = dos_time_local(e.file_time);
                        let next = h.extract_to(&t).map_err(rar_err)?;
                        set_download_mark(&t, mark.as_deref());
                        if let (Some(m), Ok(f)) = (modified, std::fs::OpenOptions::new().write(true).open(&t)) {
                            let _ = f.set_modified(m);
                        }
                        done.fetch_add(size, Ordering::Relaxed);
                        next
                    }
                    None => h.skip().map_err(rar_err)?,
                };
            }
        }
        Some(Format::Tar(c)) => {
            let mut a = tar::Archive::new(decompress(file, c)?);
            for e in a.entries()? {
                if cancel.checkpoint() {
                    return Err(cancelled());
                }
                let mut e = e?;
                let kind = e.header().entry_type();
                if !(kind.is_file() || kind.is_dir()) {
                    continue; // links and devices are not written
                }
                let Some(name) = clean(&String::from_utf8_lossy(&e.path_bytes())) else { continue };
                let modified = e.header().mtime().ok().filter(|&t| t > 0).map(|t| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(t));
                write(&name, kind.is_dir(), modified, &mut e)?;
            }
        }
        Some(Format::Single(c)) => {
            let name = stem_name(file);
            if target_for(&name, &names, dest).is_some() {
                write(&name, false, single_item(file).modified, &mut decompress(file, c)?)?;
            }
        }
        None => return Err(io::Error::other(crate::tr("To nie jest obsługiwane archiwum", "This archive type is not supported"))),
    }
    // Folders without entries of their own (only implied by paths).
    for t in &tops {
        if !t.exists() {
            std::fs::create_dir_all(t)?;
        }
    }
    Ok(tops)
}

/// Pack files and folders into a new ZIP at `target` (which must not exist yet).
/// A cancelled or failed run leaves no file behind. `done` counts bytes read.
pub fn create_zip(sources: &[PathBuf], target: &Path, cancel: &CancelToken, done: &AtomicU64) -> io::Result<()> {
    fn add(
        w: &mut zip::ZipWriter<std::fs::File>,
        p: &Path,
        name: String,
        skip: &Path,
        cancel: &CancelToken,
        done: &AtomicU64,
    ) -> io::Result<()> {
        if cancel.checkpoint() {
            return Err(cancelled());
        }
        let meta = std::fs::symlink_metadata(p)?;
        // Links are left out: following them could pack half the disk, or loop.
        if meta.is_symlink() || p == skip {
            return Ok(());
        }
        let opt = zip::write::SimpleFileOptions::default().large_file(meta.len() >= u32::MAX as u64);
        if meta.is_dir() {
            w.add_directory(format!("{name}/"), opt).map_err(io::Error::other)?;
            for e in std::fs::read_dir(p)? {
                let e = e?;
                add(w, &e.path(), format!("{name}/{}", e.file_name().to_string_lossy()), skip, cancel, done)?;
            }
        } else {
            let data = std::fs::File::open(p)?;
            w.start_file(name, opt).map_err(io::Error::other)?;
            io::copy(&mut Counted { inner: data, done, cancel }, w)?;
        }
        Ok(())
    }
    let out = std::fs::OpenOptions::new().write(true).create_new(true).open(target)?;
    let mut w = zip::ZipWriter::new(out);
    let result = sources
        .iter()
        .try_for_each(|s| add(&mut w, s, file_name(s), target, cancel, done))
        .and_then(|()| w.finish().map(drop).map_err(io::Error::other));
    if result.is_err() {
        let _ = std::fs::remove_file(target);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(dir: &Path) -> PathBuf {
        let f = dir.join("pack.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&f).unwrap());
        let opt = zip::write::SimpleFileOptions::default();
        for (name, data) in [("readme.txt", "hej"), ("docs/a.txt", "aaaa"), ("docs/img/b.png", "bb"), ("../evil.txt", "x")] {
            w.start_file(name, opt).unwrap();
            w.write_all(data.as_bytes()).unwrap();
        }
        w.add_directory("empty/", opt).unwrap();
        w.finish().unwrap();
        f
    }

    #[test]
    fn lists_with_implied_folders_and_without_escapes() {
        let d = tempfile::tempdir().unwrap();
        let items = list(&make_zip(d.path()), 0).unwrap();
        let mut paths: Vec<(&str, bool)> = items.iter().map(|i| (i.path.as_str(), i.is_dir)).collect();
        paths.sort();
        assert_eq!(
            paths,
            [("docs", true), ("docs/a.txt", false), ("docs/img", true), ("docs/img/b.png", false), ("empty", true), ("readme.txt", false)]
        );
        let a = items.iter().find(|i| i.path == "docs/a.txt").unwrap();
        assert_eq!(a.size, 4);
        assert!(a.modified.is_some());
        let shifted = list(&make_zip(d.path()), 3600).unwrap();
        let b = shifted.iter().find(|i| i.path == "docs/a.txt").unwrap();
        assert_eq!(a.modified.unwrap().duration_since(b.modified.unwrap()).unwrap().as_secs(), 3600, "local time one hour ahead of UTC");
    }

    #[test]
    fn children_of_a_folder() {
        let d = tempfile::tempdir().unwrap();
        let items = list(&make_zip(d.path()), 0).unwrap();
        let mut top: Vec<&str> = children(&items, "").iter().map(|i| i.name()).collect();
        top.sort();
        assert_eq!(top, ["docs", "empty", "readme.txt"]);
        let mut docs: Vec<&str> = children(&items, "docs").iter().map(|i| i.name()).collect();
        docs.sort();
        assert_eq!(docs, ["a.txt", "img"]);
    }

    #[test]
    fn extracts_files_and_whole_folders() {
        let d = tempfile::tempdir().unwrap();
        let zip = make_zip(d.path());
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let written = extract(&zip, &["docs".into(), "readme.txt".into()], &out, &CancelToken::new(), &AtomicU64::new(0)).unwrap();
        assert_eq!(written.len(), 2);
        assert_eq!(std::fs::read_to_string(out.join("readme.txt")).unwrap(), "hej");
        assert_eq!(std::fs::read_to_string(out.join("docs/img/b.png")).unwrap(), "bb");
        assert!(!d.path().join("evil.txt").exists());
        // From inside a folder: the item keeps only its own name.
        let out2 = d.path().join("out2");
        std::fs::create_dir(&out2).unwrap();
        extract(&zip, &["docs/img".into()], &out2, &CancelToken::new(), &AtomicU64::new(0)).unwrap();
        assert!(out2.join("img/b.png").exists());
    }

    #[test]
    fn extracting_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let zip = make_zip(d.path());
        let out = d.path().join("out");
        std::fs::create_dir_all(out.join("docs")).unwrap();
        std::fs::write(out.join("readme.txt"), "moje").unwrap();
        std::fs::write(out.join("docs/a.txt"), "moje").unwrap();
        let written = extract(&zip, &["docs".into(), "readme.txt".into()], &out, &CancelToken::new(), &AtomicU64::new(0)).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("readme.txt")).unwrap(), "moje");
        assert_eq!(std::fs::read_to_string(out.join("docs/a.txt")).unwrap(), "moje");
        assert_eq!(written, [out.join("docs (2)"), out.join("readme (2).txt")]);
        assert_eq!(std::fs::read_to_string(out.join("docs (2)/a.txt")).unwrap(), "aaaa");
        assert_eq!(std::fs::read_to_string(out.join("readme (2).txt")).unwrap(), "hej");
    }

    #[test]
    fn created_zip_extracts_back_and_replaces_nothing() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("projekt");
        std::fs::create_dir_all(src.join("pusty")).unwrap();
        std::fs::write(src.join("zażółć.txt"), "gęśl").unwrap();
        let zip = d.path().join("projekt.zip");
        create_zip(std::slice::from_ref(&src), &zip, &CancelToken::new(), &AtomicU64::new(0)).unwrap();
        assert!(create_zip(std::slice::from_ref(&src), &zip, &CancelToken::new(), &AtomicU64::new(0)).is_err());
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        extract(&zip, &["projekt".into()], &out, &CancelToken::new(), &AtomicU64::new(0)).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("projekt/zażółć.txt")).unwrap(), "gęśl");
        assert!(out.join("projekt/pusty").is_dir());
    }

    #[test]
    fn password_protected_zip() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("tajne.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&f).unwrap());
        let opt = zip::write::SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, "sezam");
        w.start_file("a.txt", opt).unwrap();
        w.write_all(b"hej").unwrap();
        w.finish().unwrap();
        let run = |pw: Option<&str>, out: &str| {
            let out = d.path().join(out);
            std::fs::create_dir(&out).unwrap();
            extract_with(&f, pw, &["a.txt".into()], &out, &CancelToken::new(), &AtomicU64::new(0)).map(|_| out)
        };
        assert!(run(None, "bez").unwrap_err().to_string().contains("hasłem"));
        assert!(run(Some("zle"), "zle").unwrap_err().to_string().contains("hasłem"));
        assert_eq!(std::fs::read_to_string(run(Some("sezam"), "ok").unwrap().join("a.txt")).unwrap(), "hej");
    }

    #[test]
    fn seven_zip_lists_and_extracts() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        std::fs::create_dir_all(src.join("docs")).unwrap();
        std::fs::write(src.join("docs/a.txt"), "aaaa").unwrap();
        std::fs::write(src.join("top.txt"), "t").unwrap();
        let f = d.path().join("pack.7z");
        sevenz_rust2::compress_to_path(&src, &f).unwrap();
        let items = list(&f, 0).unwrap();
        let mut paths: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
        paths.sort();
        assert_eq!(paths, ["docs", "docs/a.txt", "top.txt"]);
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        extract(&f, &["docs".into()], &out, &CancelToken::new(), &AtomicU64::new(0)).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("docs/a.txt")).unwrap(), "aaaa");
        assert!(!out.join("top.txt").exists());
    }

    fn tar_bytes() -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for (name, data) in [("docs/a.txt", "aaaa"), ("top.txt", "t"), ("../evil.txt", "x")] {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_mtime(1_700_000_000);
            h.set_entry_type(tar::EntryType::Regular);
            // set_path refuses "..": write the raw name like a hostile archive would.
            let raw = name.as_bytes();
            h.as_old_mut().name[..raw.len()].copy_from_slice(raw);
            h.set_cksum();
            b.append(&h, data.as_bytes()).unwrap();
        }
        b.into_inner().unwrap()
    }

    fn compress(data: &[u8], comp: &str) -> Vec<u8> {
        match comp {
            "gz" => {
                let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
                e.write_all(data).unwrap();
                e.finish().unwrap()
            }
            "bz2" => {
                let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
                e.write_all(data).unwrap();
                e.finish().unwrap()
            }
            "xz" => {
                let mut e = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
                e.write_all(data).unwrap();
                e.finish().unwrap()
            }
            "zst" => ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest),
            _ => data.to_vec(),
        }
    }

    #[test]
    fn tar_in_every_compression_lists_and_extracts() {
        let d = tempfile::tempdir().unwrap();
        for (ext, comp) in [("tar", ""), ("tar.gz", "gz"), ("tgz", "gz"), ("tar.bz2", "bz2"), ("tar.xz", "xz"), ("tar.zst", "zst")] {
            let f = d.path().join(format!("pack.{ext}"));
            std::fs::write(&f, compress(&tar_bytes(), comp)).unwrap();
            assert!(is_archive(&f), "{ext}");
            let items = list(&f, 0).unwrap();
            let mut paths: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
            paths.sort();
            assert_eq!(paths, ["docs", "docs/a.txt", "top.txt"], "{ext}: escaping names are left out");
            assert!(items.iter().find(|i| i.path == "top.txt").unwrap().modified.is_some());
            let out = d.path().join(format!("out-{ext}"));
            std::fs::create_dir(&out).unwrap();
            let done = AtomicU64::new(0);
            extract(&f, &whole(&items), &out, &CancelToken::new(), &done).unwrap();
            assert_eq!(std::fs::read_to_string(out.join("docs/a.txt")).unwrap(), "aaaa", "{ext}");
            assert_eq!(done.load(Ordering::Relaxed), 5, "{ext}: bytes written");
            assert!(!d.path().join("evil.txt").exists());
        }
    }

    #[test]
    fn single_compressed_file_is_one_item() {
        let d = tempfile::tempdir().unwrap();
        for ext in ["gz", "bz2", "xz", "zst"] {
            let f = d.path().join(format!("notatki.txt.{ext}"));
            std::fs::write(&f, compress(b"hej hej", ext)).unwrap();
            let items = list(&f, 0).unwrap();
            assert_eq!(items.len(), 1, "{ext}");
            assert_eq!((items[0].path.as_str(), items[0].is_dir), ("notatki.txt", false));
            let out = d.path().join(format!("o-{ext}"));
            std::fs::create_dir(&out).unwrap();
            extract(&f, &whole(&items), &out, &CancelToken::new(), &AtomicU64::new(0)).unwrap();
            assert_eq!(std::fs::read_to_string(out.join("notatki.txt")).unwrap(), "hej hej", "{ext}");
        }
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
    }

    #[test]
    fn rar_lists_extracts_and_reports_passwords() {
        let items = list(&fixture("unicode.rar"), 0).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].path, "te…―st✌");
        let d = tempfile::tempdir().unwrap();
        let out = extract(&fixture("unicode.rar"), &whole(&items), d.path(), &CancelToken::new(), &AtomicU64::new(0)).unwrap();
        assert!(out[0].is_file(), "{out:?}");
        let crypted = list(&fixture("crypted.rar"), 0).unwrap();
        let err = extract(&fixture("crypted.rar"), &whole(&crypted), d.path(), &CancelToken::new(), &AtomicU64::new(0)).unwrap_err();
        assert!(err.to_string().contains("hasłem"), "{err}");
    }

    #[test]
    fn extract_here_wraps_only_several_items() {
        let it = |p: &str, d: bool| ArcItem { path: p.into(), is_dir: d, size: 0, modified: None };
        assert!(!needs_own_folder(&[it("Projekt", true), it("Projekt/a.txt", false)]), "one folder inside");
        assert!(!needs_own_folder(&[it("film.mkv", false)]), "one file");
        assert!(needs_own_folder(&[it("a.txt", false), it("b.txt", false)]));
        assert!(needs_own_folder(&[it("docs", true), it("docs/x", false), it("readme.txt", false)]));
    }

    #[test]
    fn names_and_folder_names() {
        for (n, yes) in [("a.zip", true), ("a.7z", true), ("a.RAR", true), ("a.tar.gz", true), ("a.tgz", true), ("a.tbz2", true), ("a.txz", true), ("a.tar.zst", true), ("a.gz", true), ("a.txt", false), ("a.docx", false)] {
            assert_eq!(is_archive(Path::new(n)), yes, "{n}");
        }
        assert_eq!(stem_name(Path::new("C:/x/Pack.v2.tar.gz")), "Pack.v2");
        assert_eq!(stem_name(Path::new("zdjęcia.zip")), "zdjęcia");
        assert_eq!(stem_name(Path::new("log.txt.gz")), "log.txt");
    }

    #[test]
    fn knows_archive_types() {
        assert!(is_archive(Path::new("a.ZIP")));
        assert!(is_archive(Path::new("a.7z")));

        assert_eq!(clean("a\\\\b/../c"), None);
        assert_eq!(clean("./a//b/"), Some("a/b".into()));
    }

    #[test]
    fn extracted_files_keep_their_dates() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("pack.tar");
        std::fs::write(&f, tar_bytes()).unwrap();
        extract(&f, &["top.txt".into()], d.path(), &CancelToken::new(), &AtomicU64::new(0)).unwrap();
        let m = std::fs::metadata(d.path().join("top.txt")).unwrap().modified().unwrap();
        assert_eq!(m.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs(), 1_700_000_000);
    }

    #[test]
    #[cfg(windows)]
    fn files_from_a_downloaded_archive_stay_marked_as_downloaded() {
        let d = tempfile::tempdir().unwrap();
        let zip = make_zip(d.path());
        let mark = "[ZoneTransfer]\r\nZoneId=3\r\n";
        std::fs::write(format!("{}:Zone.Identifier", zip.display()), mark).unwrap();
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        extract(&zip, &["docs".into()], &out, &CancelToken::new(), &AtomicU64::new(0)).unwrap();
        let got = std::fs::read_to_string(format!("{}:Zone.Identifier", out.join("docs").join("a.txt").display()));
        assert_eq!(got.unwrap(), mark);
    }

    #[test]
    fn cancelling_stops_in_the_middle_of_a_big_file() {
        let d = tempfile::tempdir().unwrap();
        let big = d.path().join("big.bin");
        std::fs::File::create(&big).unwrap().set_len(400 << 20).unwrap();
        let zip = d.path().join("big.zip");
        let (cancel, done) = (CancelToken::new(), std::sync::Arc::new(AtomicU64::new(0)));
        let (c, n) = (cancel.clone(), done.clone());
        let h = std::thread::spawn(move || {
            while n.load(Ordering::Relaxed) == 0 {
                std::hint::spin_loop();
            }
            c.cancel();
        });
        let r = create_zip(std::slice::from_ref(&big), &zip, &cancel, &done);
        h.join().unwrap();
        assert!(r.is_err(), "packing went on to the end");
        assert!(done.load(Ordering::Relaxed) < 400 << 20);
        assert!(!zip.exists());
    }
}
