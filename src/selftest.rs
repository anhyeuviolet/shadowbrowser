//! `shadowbrowser --self-test`: checks the whole chain against a real snapshot.
//!
//! Creates one snapshot, changes the live files, and proves that browsing, searching and
//! exporting return the old content. Deletes only the snapshot it created.

use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::export::{self, Conflict, Progress, Request, Target};
use crate::filter::FilterSpec;
use crate::fsread::{self, ReadError};
use crate::{search, timefmt, vss};

struct Log {
    text: String,
    failed: usize,
}

impl Log {
    fn check(&mut self, what: &str, ok: bool, detail: impl std::fmt::Display) {
        self.failed += usize::from(!ok);
        let _ = writeln!(self.text, "[{}] {what}: {detail}", if ok { "PASS" } else { "FAIL" });
    }
}

/// Returns the report and whether everything passed.
///
/// Refuses when the drive already has snapshots, unless `allow_existing` is set: a new one
/// can make Windows delete the oldest to free space.
pub fn run(work_parent: Option<PathBuf>, allow_existing: bool) -> (String, bool) {
    let mut log = Log { text: String::new(), failed: 0 };
    let parent = work_parent.unwrap_or_else(std::env::temp_dir);
    let work = parent.join(format!("shadowbrowser-selftest-{}", std::process::id()));
    let mut snapshot = None;
    if let Err(e) = steps(&mut log, &work, &mut snapshot, allow_existing) {
        log.check("run", false, e);
    }
    // Cleanup happens on every path. Only things created by this run are removed.
    if let Some(id) = snapshot {
        let r = vss::delete(&id);
        log.check("delete own snapshot", r.is_ok(), r.err().unwrap_or(id));
    }
    let _ = std::fs::remove_dir_all(&work);
    let _ = writeln!(log.text, "{} failed", log.failed);
    (log.text, log.failed == 0)
}

fn steps(
    log: &mut Log,
    work: &Path,
    snapshot: &mut Option<String>,
    allow_existing: bool,
) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    log.check("administrator", vss::is_admin(), vss::is_admin());

    const OLD: &str = "nội dung cũ";
    let data = work.join("dữ liệu");
    std::fs::create_dir_all(data.join("con")).map_err(io)?;
    std::fs::write(data.join("Báo cáo.txt"), OLD).map_err(io)?;
    std::fs::write(data.join(r"con\đã xoá.txt"), OLD).map_err(io)?;

    let before = vss::list().map_err(|e| format!("{e:?}"))?;
    let count = |v: &[vss::Volume]| v.iter().map(|v| v.snapshots.len()).sum::<usize>();
    let _ = writeln!(log.text, "snapshots before: {}", count(&before));
    let abs = std::path::absolute(&data).map_err(io)?;
    let vol = before
        .iter()
        .find(|v| v.mounts.iter().any(|m| abs.starts_with(m)))
        .ok_or("no volume holds the work folder")?;
    if !vol.snapshots.is_empty() && !allow_existing {
        return Err(format!(
            "{} already has {} snapshots. Creating another can make Windows delete the oldest. \
             Use --work on another drive, or add --allow-existing.",
            vol.title(),
            vol.snapshots.len()
        ));
    }
    let mount = vol.mounts.iter().find(|m| abs.starts_with(m)).ok_or("no mount")?.clone();
    let rel = abs.strip_prefix(&mount).map_err(|e| e.to_string())?.to_path_buf();

    let started = timefmt::now();
    let id = vss::create(&mount.display().to_string())?;
    *snapshot = Some(id.clone());
    log.check("create snapshot", true, &id);

    // The live files change after the snapshot.
    std::fs::write(data.join("Báo cáo.txt"), "nội dung MỚI").map_err(io)?;
    std::fs::remove_dir_all(data.join("con")).map_err(io)?;

    let after = vss::list().map_err(|e| format!("{e:?}"))?;
    log.check("list grew by one", count(&after) == count(&before) + 1, count(&after));
    let snap = after
        .iter()
        .flat_map(|v| &v.snapshots)
        .find(|s| s.id.eq_ignore_ascii_case(&id))
        .ok_or("the new snapshot is not listed")?
        .clone();
    let age = snap.created.abs_diff(started) / timefmt::TICKS_PER_SEC;
    log.check("creation time is right", age < 120, format!("{age} s apart"));
    if let Ok(o) = std::process::Command::new(vss::windows_dir().join(r"System32\vssadmin.exe")).args(["list", "shadows"]).output() {
        let n = String::from_utf8_lossy(&o.stdout).matches("HarddiskVolumeShadowCopy").count();
        log.check("same count as vssadmin", n == count(&after), n);
    }

    let (got, list) =
        fsread::list_or_ancestor(&snap.root, &rel).map_err(|e| format!("{e:?}"))?;
    log.check("browse", got == rel && list.entries.len() == 2, list.entries.len());
    let old = std::fs::read_to_string(snap.root.join(&rel).join("Báo cáo.txt")).map_err(io)?;
    log.check("old content is read", old == OLD, old);

    let spec = FilterSpec { text: "da xoa".into(), ..Default::default() };
    let s = search::start(
        snap.root.clone(),
        rel.clone(),
        spec.compile().map_err(|e| e.detail)?,
        || {},
    );
    let mut hits = 0;
    for e in &s.events {
        if let search::Event::Batch(b) = e {
            hits += b.len();
        }
    }
    log.check("search finds a deleted file", hits == 1, hits);

    let zip = work.join("out.zip");
    let mut req = Request {
        root: snap.root.clone(),
        items: vec![rel.clone()],
        target: Target::Zip(zip.clone()),
        conflict: Conflict::KeepBoth,
        keep_paths: false,
    };
    let r = export::run(&req, &Progress::default());
    log.check("export ZIP", r.is_clean() && r.files == 2, r.to_text().trim());
    let mut z = zip::ZipArchive::new(std::fs::File::open(&zip).map_err(io)?)
        .map_err(|e| e.to_string())?;
    let mut text = String::new();
    z.by_name("dữ liệu/con/đã xoá.txt")
        .map_err(|e| e.to_string())?
        .read_to_string(&mut text)
        .map_err(io)?;
    log.check("ZIP holds the old content", text == OLD, text);

    req.target = Target::Folder(work.join("out"));
    let r = export::run(&req, &Progress::default());
    log.check("export folder", r.is_clean() && r.files == 2, r.to_text().trim());
    let text = std::fs::read_to_string(work.join(r"out\dữ liệu\Báo cáo.txt")).map_err(io)?;
    log.check("folder holds the old content", text == OLD, text);

    // What used to crash the original: the snapshot disappears while it is being browsed.
    let r = vss::delete(&id);
    log.check("delete snapshot while browsing", r.is_ok(), r.clone().err().unwrap_or_default());
    if r.is_ok() {
        *snapshot = None;
        let r = fsread::list_or_ancestor(&snap.root, &rel);
        log.check(
            "a vanished snapshot is reported, not fatal",
            matches!(r, Err(ReadError::SnapshotGone)),
            format!("{:?}", r.map(|x| x.0)),
        );
    }
    Ok(())
}
