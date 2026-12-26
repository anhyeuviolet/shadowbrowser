//! Copying snapshot content out, to a folder or into a ZIP file.
//!
//! Runs in two passes: plan (walk everything, count bytes) and write. Problems with single
//! files never stop the job; they are collected in the report.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{File, FileTimes, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    COPY_FILE_ALLOW_DECRYPTED_DESTINATION, COPYPROGRESSROUTINE_PROGRESS, CopyFileExW,
    GetDiskFreeSpaceExW, LPPROGRESS_ROUTINE_CALLBACK_REASON, MOVE_FILE_FLAGS, MoveFileExW,
    PROGRESS_CANCEL, PROGRESS_CONTINUE,
};
use windows::core::PCWSTR;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::fsread::{self, Entry};
use crate::timefmt::{self, FileTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Conflict {
    Overwrite,
    Skip,
    #[default]
    KeepBoth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Folder(PathBuf),
    Zip(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Request {
    pub root: PathBuf,
    /// Selected items, relative to the snapshot root. An empty path means the whole snapshot.
    pub items: Vec<PathBuf>,
    pub target: Target,
    pub conflict: Conflict,
    /// Recreate the full folder path of each item. Used for search results, which come from
    /// many folders.
    pub keep_paths: bool,
}

#[derive(Debug, Default)]
pub struct Progress {
    pub planning: AtomicBool,
    pub files_total: AtomicU64,
    pub bytes_total: AtomicU64,
    pub files_done: AtomicU64,
    pub bytes_done: AtomicU64,
    pub current: Mutex<String>,
    pub cancel: AtomicBool,
}

impl Progress {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn set_current(&self, p: &Path) {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = p.display().to_string();
    }
    pub fn fraction(&self) -> f32 {
        let (b, bt) = (
            self.bytes_done.load(Ordering::Relaxed),
            self.bytes_total.load(Ordering::Relaxed),
        );
        let (f, ft) = (
            self.files_done.load(Ordering::Relaxed),
            self.files_total.load(Ordering::Relaxed),
        );
        // Count each file as 64 KB of extra work so that many tiny files still move the bar.
        let (done, total) = (b + f * 65_536, bt + ft * 65_536);
        if total == 0 { 0.0 } else { (done as f64 / total as f64).min(1.0) as f32 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// The item could not be read or written.
    Failed,
    /// Junction or symlink: its target is not part of the snapshot.
    Link,
    /// A file of that name was already there and the user chose to skip.
    Exists,
}

#[derive(Debug, Default)]
pub struct Report {
    /// What was really written. Differs from the request when that name could not be used.
    pub output: PathBuf,
    /// Something is there to look at, even if the job stopped early.
    pub saved: bool,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub cancelled: bool,
    /// Set when the whole job had to stop.
    pub fatal: Option<String>,
    pub problems: Vec<(Problem, PathBuf, String)>,
}

impl Report {
    pub fn count(&self, p: Problem) -> usize {
        self.problems.iter().filter(|x| x.0 == p).count()
    }
    pub fn is_clean(&self) -> bool {
        self.fatal.is_none() && !self.cancelled && self.problems.is_empty()
    }
    fn failed(&mut self, path: &Path, e: impl ToString) {
        self.problems.push((Problem::Failed, path.to_path_buf(), e.to_string()));
    }

    pub fn to_text(&self) -> String {
        let mut s = format!(
            "{}\r\nfiles: {}, folders: {}, bytes: {}\r\n",
            self.output.display(),
            self.files,
            self.dirs,
            self.bytes
        );
        if self.cancelled {
            s.push_str("CANCELLED\r\n");
        }
        if let Some(f) = &self.fatal {
            s.push_str(&format!("STOPPED: {f}\r\n"));
        }
        for (kind, p, d) in &self.problems {
            s.push_str(&format!("{kind:?}\t{}\t{d}\r\n", p.display()));
        }
        s
    }
}

struct Planned {
    /// Relative to the snapshot root.
    src: PathBuf,
    /// Relative to the target.
    dest: PathBuf,
    is_dir: bool,
    size: u64,
    times: [FileTime; 3], // created, accessed, modified
}

impl Planned {
    fn new(src: PathBuf, dest: PathBuf, e: &Entry) -> Self {
        Self {
            src,
            dest,
            is_dir: e.is_dir,
            size: e.size,
            times: [e.created, e.accessed, e.modified],
        }
    }
}

const GONE: &str = "the snapshot no longer exists";

pub fn run(req: &Request, progress: &Progress) -> Report {
    let mut report = Report {
        output: match &req.target {
            Target::Folder(p) | Target::Zip(p) => p.clone(),
        },
        ..Report::default()
    };
    progress.planning.store(true, Ordering::Relaxed);
    let plan = make_plan(req, progress, &mut report);
    progress.planning.store(false, Ordering::Relaxed);
    if progress.cancelled() {
        report.cancelled = true;
        return report;
    }
    // Checked before anything is written: a job that starts on half a plan is worthless.
    if report.count(Problem::Failed) > 0 && !fsread::root_is_alive(&req.root) {
        report.fatal = Some(GONE.into());
        return report;
    }
    match &req.target {
        Target::Folder(dir) => write_folder(req, dir, &plan, progress, &mut report),
        Target::Zip(file) => {
            if let Err(e) = write_zip(req, file, &plan, progress, &mut report) {
                report.fatal = Some(e.to_string());
            }
        }
    }
    report
}

/// Names that exist in the target folder already, looking only at the first path component.
pub fn existing_targets(req: &Request) -> usize {
    let Target::Folder(dir) = &req.target else { return 0 };
    let dir = fsread::verbatim(dir);
    let mut names: HashSet<OsString> = req
        .items
        .iter()
        .filter_map(|i| {
            if req.keep_paths {
                i.components().next().map(|c| c.as_os_str().to_owned())
            } else {
                i.file_name().map(OsStr::to_owned)
            }
        })
        .collect();
    if req.items.iter().any(|i| i.as_os_str().is_empty()) {
        // The whole snapshot: its top level lands directly in the target.
        let top = fsread::list_dir(&req.root).unwrap_or_default();
        names.extend(top.entries.iter().map(|e| e.name.clone()));
    }
    names.iter().filter(|n| dir.join(n).symlink_metadata().is_ok()).count()
}

fn make_plan(req: &Request, progress: &Progress, report: &mut Report) -> Vec<Planned> {
    let mut plan = Vec::new();
    let mut seen_src = HashSet::new();
    let mut used = Names::default();
    let mut stack: Vec<(PathBuf, PathBuf)> = Vec::new(); // folders left to walk: (src, dest)

    let mut add = |src: PathBuf,
                   dest: PathBuf,
                   e: &Entry,
                   stack: &mut Vec<(PathBuf, PathBuf)>,
                   report: &mut Report| {
        // The same file can be selected twice, once itself and once through its folder.
        if !seen_src.insert(src.clone()) {
            return;
        }
        if e.is_link {
            report.problems.push((Problem::Link, src, String::new()));
            return;
        }
        let dest = if e.is_dir { dest } else { used.unique(dest) };
        if e.is_dir {
            stack.push((src.clone(), dest.clone()));
        } else {
            progress.files_total.fetch_add(1, Ordering::Relaxed);
            progress.bytes_total.fetch_add(e.size, Ordering::Relaxed);
        }
        plan.push(Planned::new(src, dest, e));
    };

    for item in &req.items {
        if item.as_os_str().is_empty() {
            stack.push((PathBuf::new(), PathBuf::new()));
            continue;
        }
        // A link above the item would make us read the live drive.
        let parent = item.parent().unwrap_or(Path::new(""));
        let checked = fsread::first_link(&req.root, parent).and_then(|link| {
            if link.is_some() { Ok(None) } else { stat(&req.root.join(item)).map(Some) }
        });
        match checked {
            Ok(None) => report.problems.push((Problem::Link, item.clone(), String::new())),
            Ok(Some(e)) => {
                let dest = if req.keep_paths {
                    item.clone()
                } else {
                    item.file_name().map(PathBuf::from).unwrap_or_default()
                };
                add(item.clone(), dest, &e, &mut stack, report);
            }
            Err(e) => report.failed(item, e),
        }
    }
    while let Some((src, dest)) = stack.pop() {
        if progress.cancelled() {
            break;
        }
        progress.set_current(&src);
        match fsread::list_dir(&req.root.join(&src)) {
            Ok(list) => {
                if list.unreadable > 0 {
                    report.failed(&src, format!("{} entries could not be read", list.unreadable));
                }
                if list.incomplete {
                    report.failed(&src, "Windows stopped listing this folder early");
                }
                for e in list.entries {
                    add(src.join(&e.name), dest.join(&e.name), &e, &mut stack, report);
                }
            }
            Err(e) => report.failed(&src, e),
        }
    }
    plan
}

fn stat(path: &Path) -> io::Result<Entry> {
    use std::os::windows::fs::MetadataExt;
    let md = path.symlink_metadata()?;
    let link = md.file_type().is_symlink();
    let is_dir = md.is_dir() || (link && md.file_attributes() & 0x10 != 0);
    Ok(Entry::new(path.file_name().unwrap_or_default().to_owned(), is_dir, link, &md))
}

/// Hands out names that do not clash, ignoring case.
#[derive(Default)]
struct Names {
    used: HashSet<String>,
    next: HashMap<String, u32>,
}

impl Names {
    fn unique(&mut self, p: PathBuf) -> PathBuf {
        let key = p.to_string_lossy().to_lowercase();
        if self.used.insert(key.clone()) {
            return p;
        }
        let n = self.next.entry(key).or_insert(2);
        loop {
            let candidate = numbered(&p, *n);
            *n += 1;
            if self.used.insert(candidate.to_string_lossy().to_lowercase()) {
                return candidate;
            }
        }
    }
}

/// `report.docx` -> `report (2).docx`
fn numbered(p: &Path, n: u32) -> PathBuf {
    let mut name = p.file_stem().unwrap_or_default().to_owned();
    name.push(format!(" ({n})"));
    if let Some(e) = p.extension() {
        name.push(".");
        name.push(e);
    }
    p.with_file_name(name)
}

// ---------------------------------------------------------------- folder

fn write_folder(req: &Request, dir: &Path, plan: &[Planned], pr: &Progress, rep: &mut Report) {
    let out = fsread::verbatim(dir);
    if let Err(e) = std::fs::create_dir_all(&out) {
        rep.fatal = Some(format!("{}: {e}", dir.display()));
        return;
    }
    rep.saved = true;
    let need: u64 = plan
        .iter()
        .filter(|p| !p.is_dir)
        .filter(|p| {
            req.conflict != Conflict::Skip || out.join(&p.dest).symlink_metadata().is_err()
        })
        .map(|p| p.size)
        .sum();
    if let Some(free) = free_space(&out)
        && free < need
    {
        rep.saved = false;
        rep.fatal = Some(format!(
            "not enough space: need {}, free {}",
            timefmt::format_size(need),
            timefmt::format_size(free)
        ));
        return;
    }
    let mut made_dirs = Vec::new();
    for p in plan {
        if pr.cancelled() {
            rep.cancelled = true;
            break;
        }
        let dest = out.join(&p.dest);
        if p.is_dir {
            let existed = dest.is_dir();
            match std::fs::create_dir_all(&dest) {
                Ok(()) => {
                    rep.dirs += 1;
                    if !existed {
                        made_dirs.push((dest, p.times));
                    }
                }
                Err(e) => rep.failed(&p.src, e),
            }
            continue;
        }
        pr.set_current(&p.src);
        let before = pr.bytes_done.load(Ordering::Relaxed);
        match copy_one(&req.root.join(&p.src), &dest, p, req.conflict, pr) {
            Ok(Copied::Done(bytes)) => {
                rep.files += 1;
                rep.bytes += bytes;
            }
            Ok(Copied::Skipped) => {
                rep.problems.push((Problem::Exists, p.src.clone(), String::new()));
            }
            Ok(Copied::Cancelled) => {
                rep.cancelled = true;
                break;
            }
            Err(e) => {
                rep.failed(&p.src, e);
                if vanished(req, pr, rep) {
                    break;
                }
            }
        }
        finish_file(pr, before, p.size);
    }
    // Creating files changes the folder's own times, so folders come last, deepest first.
    for (d, t) in made_dirs.iter().rev() {
        let _ = set_times(d, *t);
    }
}

/// After a failure: did the whole snapshot go away? Then trying every other file is useless.
fn vanished(req: &Request, pr: &Progress, rep: &mut Report) -> bool {
    if fsread::root_is_alive(&req.root) {
        return false;
    }
    rep.fatal = Some(format!(
        "{GONE}; only {} of {} files were saved",
        rep.files,
        pr.files_total.load(Ordering::Relaxed)
    ));
    true
}

enum Copied {
    /// With the size of the copy.
    Done(u64),
    Skipped,
    Cancelled,
}

fn copy_one(
    src: &Path,
    dest: &Path,
    p: &Planned,
    conflict: Conflict,
    pr: &Progress,
) -> io::Result<Copied> {
    let parent = dest.parent().unwrap_or(dest);
    if !parent.is_dir() {
        std::fs::create_dir_all(parent)?;
    }
    if conflict == Conflict::Skip && dest.symlink_metadata().is_ok() {
        return Ok(Copied::Skipped);
    }
    // Copy under a temporary name first. An interrupted copy must never destroy the file
    // that is already there.
    let tmp = temp_name(parent);
    let done = copy_file(src, &tmp, pr).and_then(|finished| {
        if !finished {
            return Ok(Copied::Cancelled);
        }
        let _ = set_times(&tmp, p.times);
        let bytes = tmp.symlink_metadata()?.len();
        let placed = match conflict {
            Conflict::Overwrite => {
                replace(&tmp, dest)?;
                true
            }
            Conflict::KeepBoth => {
                place_numbered(&tmp, dest)?;
                true
            }
            Conflict::Skip => move_new(&tmp, dest)?,
        };
        Ok(if placed { Copied::Done(bytes) } else { Copied::Skipped })
    });
    if !matches!(done, Ok(Copied::Done(_))) {
        remove_even_readonly(&tmp);
    }
    done
}

fn temp_name(dir: &Path) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    dir.join(format!(
        "~shadowbrowser-{}-{}.part",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Moves `from` to `to` unless something is already there; then returns false.
///
/// `std::fs::rename` would replace it. Checking first is not enough either: another export
/// can create the file in between. Here Windows does both in one step.
fn move_new(from: &Path, to: &Path) -> io::Result<bool> {
    let (f, t) = (wide(from), wide(to));
    // SAFETY: both strings are NUL terminated and outlive the call.
    match unsafe { MoveFileExW(PCWSTR(f.as_ptr()), PCWSTR(t.as_ptr()), MOVE_FILE_FLAGS(0)) } {
        Ok(()) => Ok(true),
        Err(e) => {
            let e = win_err(&e);
            // 80 file exists, 183 already exists
            if matches!(e.raw_os_error(), Some(80 | 183)) { Ok(false) } else { Err(e) }
        }
    }
}

/// Moves `tmp` to `dest`, or to `dest (2)`, `dest (3)`... when taken. Returns the name used.
fn place_numbered(tmp: &Path, dest: &Path) -> io::Result<PathBuf> {
    let mut to = dest.to_path_buf();
    let mut n = 2;
    while !move_new(tmp, &to)? {
        to = numbered(dest, n);
        n += 1;
    }
    Ok(to)
}

/// Replaces `dest`, also when it is read-only: the user chose to overwrite.
fn replace(tmp: &Path, dest: &Path) -> io::Result<()> {
    match std::fs::rename(tmp, dest) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && clear_readonly(dest) => {
            std::fs::rename(tmp, dest)
        }
        r => r,
    }
}

/// Returns true when the file was read-only and no longer is.
fn clear_readonly(p: &Path) -> bool {
    let Ok(md) = p.symlink_metadata() else { return false };
    let mut perm = md.permissions();
    if md.is_dir() || !perm.readonly() {
        return false;
    }
    #[allow(clippy::permissions_set_readonly_false)] // Windows only: clears one attribute
    perm.set_readonly(false);
    std::fs::set_permissions(p, perm).is_ok()
}

fn remove_even_readonly(p: &Path) {
    if std::fs::remove_file(p).is_err() && clear_readonly(p) {
        let _ = std::fs::remove_file(p);
    }
}

struct CopyState<'a> {
    pr: &'a Progress,
    base: u64,
}

/// `CopyFileExW` keeps attributes and alternate data streams, like the original program did.
/// Returns false when the user cancelled.
fn copy_file(src: &Path, dest: &Path, pr: &Progress) -> io::Result<bool> {
    unsafe extern "system" fn callback(
        _total: i64,
        transferred: i64,
        _stream_size: i64,
        _stream_done: i64,
        _stream: u32,
        _reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
        _src: HANDLE,
        _dst: HANDLE,
        data: *const core::ffi::c_void,
    ) -> COPYPROGRESSROUTINE_PROGRESS {
        // SAFETY: `data` is the `CopyState` below, alive for the whole CopyFileExW call.
        let st = unsafe { &*data.cast::<CopyState>() };
        st.pr
            .bytes_done
            .store(st.base + u64::try_from(transferred).unwrap_or(0), Ordering::Relaxed);
        if st.pr.cancelled() { PROGRESS_CANCEL } else { PROGRESS_CONTINUE }
    }
    let state = CopyState { pr, base: pr.bytes_done.load(Ordering::Relaxed) };
    let (s, d) = (wide(src), wide(dest));
    // SAFETY: both strings are NUL terminated and outlive the call, as does `state`.
    let r = unsafe {
        CopyFileExW(
            PCWSTR(s.as_ptr()),
            PCWSTR(d.as_ptr()),
            Some(callback),
            Some((&raw const state).cast()),
            None,
            COPY_FILE_ALLOW_DECRYPTED_DESTINATION,
        )
    };
    match r {
        Ok(()) => Ok(true),
        Err(_) if pr.cancelled() => Ok(false),
        Err(e) => Err(win_err(&e)),
    }
}

fn win_err(e: &windows::core::Error) -> io::Error {
    let hr = e.code().0 as u32;
    if hr >> 16 == 0x8007 {
        io::Error::from_raw_os_error((hr & 0xffff) as i32)
    } else {
        io::Error::other(e.message())
    }
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

fn set_times(p: &Path, [created, accessed, modified]: [FileTime; 3]) -> io::Result<()> {
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000; // needed to open folders
    let f = OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(p)?;
    let mut t = FileTimes::new();
    if let Some(x) = timefmt::to_system_time(created) {
        t = t.set_created(x);
    }
    if let Some(x) = timefmt::to_system_time(accessed) {
        t = t.set_accessed(x);
    }
    if let Some(x) = timefmt::to_system_time(modified) {
        t = t.set_modified(x);
    }
    f.set_times(t)
}

fn free_space(dir: &Path) -> Option<u64> {
    let w = wide(dir);
    let mut free = 0u64;
    // SAFETY: `w` is NUL terminated and `free` is valid for writing.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&raw mut free), None, None) }.ok()?;
    Some(free)
}

// ---------------------------------------------------------------- zip

/// Already compressed formats: storing them is much faster and not larger.
const STORED: &[&str] = &[
    "zip", "7z", "rar", "gz", "bz2", "xz", "zst", "cab", "jar", "apk", "msix", "docx", "xlsx",
    "xlsm", "pptx", "odt", "ods", "jpg", "jpeg", "png", "gif", "webp", "heic", "avif", "mp3",
    "m4a", "aac", "ogg", "flac", "mp4", "m4v", "mkv", "mov", "avi", "webm", "wmv",
];

struct Cleanup(Option<PathBuf>);
impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn write_zip(
    req: &Request,
    file: &Path,
    plan: &[Planned],
    pr: &Progress,
    rep: &mut Report,
) -> io::Result<()> {
    let shown = file;
    let file = fsread::verbatim(file);
    // The save dialog asked about replacing a file that was there then, not about one that
    // another export writes in the meantime.
    let may_replace = file.symlink_metadata().is_ok();
    let part = temp_name(file.parent().unwrap_or(&file));
    let out = File::create(&part)?;
    // Removes the unfinished file on every early return.
    let mut cleanup = Cleanup(Some(part.clone()));
    let mut zip = ZipWriter::new(BufWriter::with_capacity(1 << 20, out));
    let mut names = HashSet::new();
    let mut buf = vec![0u8; 1 << 20];

    for p in plan {
        if pr.cancelled() {
            rep.cancelled = true;
            return Ok(());
        }
        let name = zip_name(&p.dest);
        if p.is_dir {
            let opts = zip_options(p, 0);
            // Two folders whose names differ only in unprintable ways become one entry.
            if names.insert(name.clone()) {
                zip.add_directory(name, opts).map_err(zip_err)?;
            }
            rep.dirs += 1;
            continue;
        }
        pr.set_current(&p.src);
        let before = pr.bytes_done.load(Ordering::Relaxed);
        // The size in the folder listing can be out of date (hard links, files that were
        // open), so the format is chosen from the size of the opened file.
        let opened = File::open(req.root.join(&p.src)).and_then(|f| {
            let n = f.metadata()?.len();
            Ok((f, n))
        });
        let (mut src, size) = match opened {
            Ok(x) => x,
            Err(e) => {
                rep.failed(&p.src, e);
                if vanished(req, pr, rep) {
                    break;
                }
                finish_file(pr, before, p.size);
                continue;
            }
        };
        let opts = zip_options(p, size);
        let mut name = name;
        let mut n = 2;
        while !names.insert(name.clone()) {
            name = zip_name(&numbered(&p.dest, n));
            n += 1;
        }
        zip.start_file(name, opts).map_err(zip_err)?;
        let mut written = 0u64;
        let failed = loop {
            if pr.cancelled() {
                rep.cancelled = true;
                return Ok(());
            }
            match src.read(&mut buf) {
                Ok(0) => break None,
                Ok(k) => {
                    // A write error (disk full) ends the whole job.
                    zip.write_all(&buf[..k])?;
                    written += k as u64;
                    pr.bytes_done.store(before + written, Ordering::Relaxed);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => break Some(e),
            }
        };
        if let Some(e) = failed {
            // Never leave half a file in the archive looking like a whole one.
            zip.abort_file().map_err(zip_err)?;
            rep.failed(&p.src, e);
            if vanished(req, pr, rep) {
                break;
            }
        } else {
            rep.files += 1;
            rep.bytes += written;
        }
        finish_file(pr, before, p.size);
    }
    if rep.fatal.is_some() && rep.files == 0 {
        return Ok(()); // nothing worth keeping
    }
    let out = zip.finish().map_err(zip_err)?;
    let out = out.into_inner().map_err(|e| e.into_error())?;
    out.sync_all()?;
    drop(out);
    let place = || -> io::Result<PathBuf> {
        if rep.fatal.is_some() {
            // The snapshot is gone, so these files may be the last copies. Keep them, but
            // never under a name that suggests the archive is complete.
            let mut name = file.file_stem().unwrap_or_default().to_owned();
            name.push(" (incomplete).zip");
            return place_numbered(&part, &file.with_file_name(name));
        }
        if may_replace && replace(&part, &file).is_ok() {
            return Ok(file.clone());
        }
        // Taken, or open in another program: the finished archive gets the next free name.
        place_numbered(&part, &file)
    };
    let used = place()?;
    cleanup.0 = None;
    rep.saved = true;
    rep.output = shown.with_file_name(used.file_name().unwrap_or_default());
    Ok(())
}

fn finish_file(pr: &Progress, before: u64, size: u64) {
    pr.bytes_done.store(before + size, Ordering::Relaxed);
    pr.files_done.fetch_add(1, Ordering::Relaxed);
}

fn zip_err(e: zip::result::ZipError) -> io::Error {
    match e {
        zip::result::ZipError::Io(e) => e,
        e => io::Error::other(e.to_string()),
    }
}

fn zip_name(p: &Path) -> String {
    p.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn zip_options(p: &Planned, size: u64) -> SimpleFileOptions {
    use chrono::{Datelike, Timelike};
    let ext = p.dest.extension().map(|e| e.to_string_lossy().to_lowercase());
    let stored = p.is_dir || ext.is_some_and(|e| STORED.contains(&e.as_str()));
    let mut o = SimpleFileOptions::default()
        .compression_method(if stored {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        })
        // Leave room for data that does not shrink.
        .large_file(size >= 0xF000_0000);
    if let Some(t) = timefmt::to_local(p.times[2])
        && let Ok(dt) = zip::DateTime::from_date_and_time(
            u16::try_from(t.year()).unwrap_or(0),
            t.month() as u8,
            t.day() as u8,
            t.hour() as u8,
            t.minute() as u8,
            t.second() as u8,
        )
    {
        o = o.last_modified_time(dt);
    }
    o
}

/// Runs the export on its own thread. `done` receives the report, even after a panic.
pub fn spawn(
    req: Request,
    progress: Arc<Progress>,
    done: impl FnOnce(Report) + Send + 'static,
) {
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&req, &progress)));
        done(r.unwrap_or_else(|_| Report {
            fatal: Some("internal error, see the log file".into()),
            ..Report::default()
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_names() {
        let mut n = Names::default();
        assert_eq!(n.unique("a.txt".into()), PathBuf::from("a.txt"));
        assert_eq!(n.unique("A.TXT".into()), PathBuf::from("A (2).TXT"));
        assert_eq!(n.unique("a (2).txt".into()), PathBuf::from("a (2) (2).txt"));
        assert_eq!(n.unique("a.txt".into()), PathBuf::from("a (3).txt"));
        assert_eq!(n.unique(r"d\noext".into()), PathBuf::from(r"d\noext"));
        assert_eq!(n.unique(r"d\noext".into()), PathBuf::from(r"d\noext (2)"));
    }

    #[test]
    fn zip_names_use_forward_slashes() {
        assert_eq!(zip_name(Path::new(r"a\b\Báo cáo.docx")), "a/b/Báo cáo.docx");
    }
}
