//! Reading directories from a snapshot root.

use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;

use crate::timefmt::FileTime;

pub const ATTR_HIDDEN: u32 = 0x2;
pub const ATTR_SYSTEM: u32 = 0x4;

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: OsString,
    /// Text shown on screen.
    pub label: Box<str>,
    /// Lower-case label without accents, used for sorting and plain-letter search.
    pub key: Box<str>,
    /// Lower-case extension without the dot. Empty for folders.
    pub ext: Box<str>,
    pub is_dir: bool,
    /// Junction or symbolic link. Its target is on the live system, not in the snapshot.
    pub is_link: bool,
    pub attributes: u32,
    pub size: u64,
    pub modified: FileTime,
    pub created: FileTime,
    pub accessed: FileTime,
}

impl Entry {
    pub fn new(name: OsString, is_dir: bool, is_link: bool, md: &std::fs::Metadata) -> Self {
        let label = name.to_string_lossy();
        let key = crate::filter::fold(&label, false);
        let ext = if is_dir {
            String::new()
        } else {
            Path::new(&*label)
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };
        Self {
            label: label.into_owned().into_boxed_str(),
            key: key.into_boxed_str(),
            ext: ext.into_boxed_str(),
            name,
            is_dir,
            is_link,
            attributes: md.file_attributes(),
            size: if is_dir { 0 } else { md.file_size() },
            modified: md.last_write_time(),
            created: md.creation_time(),
            accessed: md.last_access_time(),
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.attributes & (ATTR_HIDDEN | ATTR_SYSTEM) != 0
    }
}

#[derive(Debug, Default)]
pub struct Listing {
    pub entries: Vec<Arc<Entry>>,
    /// Entries Windows refused to describe. They are counted, never hidden silently.
    pub unreadable: usize,
    /// Windows stopped the enumeration early, so any number of entries may be missing.
    pub incomplete: bool,
}

/// Lists one directory. Metadata comes with the enumeration itself, so this costs one
/// directory read no matter how many entries there are.
///
/// Follows links in `path`. Use `list_inside` unless the path is known to have none.
pub fn list_dir(path: &Path) -> io::Result<Listing> {
    let mut out = Listing::default();
    for item in std::fs::read_dir(path)? {
        let item = match item {
            Ok(i) => i,
            Err(e) if out.entries.is_empty() => return Err(e),
            Err(_) => {
                out.incomplete = true;
                break;
            }
        };
        let described = Ok(item).and_then(|e| {
            let ty = e.file_type()?;
            let md = e.metadata()?;
            let link = ty.is_symlink();
            // For links `is_dir()` is false; the attribute tells folder links from file links.
            let is_dir = ty.is_dir() || (link && md.file_attributes() & 0x10 != 0);
            Ok(Entry::new(e.file_name(), is_dir, link, &md))
        });
        match described {
            Ok(e) => out.entries.push(Arc::new(e)),
            Err::<_, io::Error>(_) => out.unreadable += 1,
        }
    }
    Ok(out)
}

#[derive(Debug)]
pub enum ReadError {
    /// The snapshot itself can no longer be read (usually deleted by Windows).
    SnapshotGone,
    Io(io::Error),
}

pub fn root_is_alive(root: &Path) -> bool {
    std::fs::read_dir(root).is_ok()
}

/// First junction or symlink on the way to `rel`: the link itself, and what follows it.
///
/// Windows follows links in the middle of a path without telling. In a snapshot they lead
/// to the live drive, so a path must be checked before anything below it is trusted.
pub fn first_link(root: &Path, rel: &Path) -> io::Result<Option<(PathBuf, PathBuf)>> {
    let mut walked = PathBuf::new();
    let mut parts = rel.components();
    while let Some(c) = parts.next() {
        walked.push(c);
        if root.join(&walked).symlink_metadata()?.file_type().is_symlink() {
            return Ok(Some((walked, parts.as_path().to_path_buf())));
        }
    }
    Ok(None)
}

/// Like `list_dir`, but refuses to leave the snapshot through a link.
pub fn list_inside(root: &Path, rel: &Path) -> io::Result<Listing> {
    if first_link(root, rel)?.is_some() {
        // To the caller this folder does not exist in the snapshot, which is the truth.
        return Err(io::ErrorKind::NotFound.into());
    }
    list_dir(&root.join(rel))
}

/// Lists `rel` inside the snapshot. When the folder does not exist there, walks up to the
/// nearest ancestor that does. Returns the folder that was really read.
pub fn list_or_ancestor(root: &Path, rel: &Path) -> Result<(PathBuf, Listing), ReadError> {
    let mut cur = rel.to_path_buf();
    loop {
        match list_inside(root, &cur) {
            Ok(l) => return Ok((cur, l)),
            Err(e) => {
                if !root_is_alive(root) {
                    return Err(ReadError::SnapshotGone);
                }
                if !is_missing(&e) || !cur.pop() {
                    return Err(ReadError::Io(e));
                }
            }
        }
    }
}

/// True when the error means "this path is not there", as opposed to "not allowed".
pub fn is_missing(e: &io::Error) -> bool {
    // 2 file not found, 3 path not found, 267 not a directory
    matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
        || matches!(e.raw_os_error(), Some(2 | 3 | 267))
}

/// Finds where a path with junctions or symlinks leads *inside the same snapshot*, through
/// any number of links. The result has no links left in it.
///
/// `mounts` are the live mount points of the snapshotted volume (such as `C:\`). Links to
/// other volumes return `None`: following them would show live data as if it were old.
pub fn resolve_link(root: &Path, rel: &Path, mounts: &[PathBuf]) -> io::Result<Option<PathBuf>> {
    let mut rel = rel.to_path_buf();
    for _ in 0..40 {
        let Some((link, rest)) = first_link(root, &rel)? else { return Ok(Some(rel)) };
        let target = std::fs::read_link(root.join(&link))?;
        match map_link_target(&target, &link, mounts) {
            Some(t) => rel = t.join(rest),
            None => return Ok(None),
        }
    }
    Err(io::Error::other("the links go round in circles"))
}

fn map_link_target(target: &Path, rel: &Path, mounts: &[PathBuf]) -> Option<PathBuf> {
    if target.is_absolute() {
        let target = strip_verbatim(target);
        return mounts.iter().find_map(|m| {
            let m = strip_verbatim(m);
            strip_prefix_ci(&target, &m)
        });
    }
    let mut out = if target.has_root() {
        PathBuf::new()
    } else {
        rel.parent().map(Path::to_path_buf).unwrap_or_default()
    };
    for c in target.components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::CurDir | Component::RootDir => {}
            Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

fn strip_prefix_ci(path: &Path, base: &Path) -> Option<PathBuf> {
    let mut p = path.components();
    for b in base.components() {
        let a = p.next()?;
        if !a.as_os_str().eq_ignore_ascii_case(b.as_os_str()) {
            return None;
        }
    }
    Some(p.as_path().to_path_buf())
}

/// `\\?\C:\x` -> `C:\x`. Other paths are returned unchanged.
pub fn strip_verbatim(p: &Path) -> PathBuf {
    let mut c = p.components();
    if let Some(Component::Prefix(pre)) = c.next()
        && let Prefix::VerbatimDisk(d) = pre.kind()
    {
        let mut out = PathBuf::from(format!("{}:\\", d as char));
        for part in c {
            if let Component::Normal(n) = part {
                out.push(n);
            }
        }
        return out;
    }
    p.to_path_buf()
}

/// Adds the `\\?\` prefix so long paths and odd names (trailing dots, `con`) work.
pub fn verbatim(p: &Path) -> PathBuf {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let Some(Component::Prefix(pre)) = abs.components().next() else {
        return abs;
    };
    let head: OsString = match pre.kind() {
        Prefix::Disk(d) => OsString::from(format!(r"\\?\{}:\", d as char)),
        Prefix::UNC(server, share) => {
            let mut s = OsString::from(r"\\?\UNC\");
            s.push(server);
            s.push("\\");
            s.push(share);
            s.push("\\");
            s
        }
        _ => return abs,
    };
    let mut out = PathBuf::from(head);
    for part in abs.components() {
        if let Component::Normal(n) = part {
            out.push(n);
        }
    }
    out
}

/// Case-insensitive comparison that orders "file2" before "file10".
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let run = |s: &[u8], mut k: usize| {
                while k < s.len() && s[k] == b'0' {
                    k += 1;
                }
                let start = k;
                while k < s.len() && s[k].is_ascii_digit() {
                    k += 1;
                }
                (start, k)
            };
            let (sa, ea) = run(a, i);
            let (sb, eb) = run(b, j);
            let ord = (ea - sa)
                .cmp(&(eb - sb))
                .then_with(|| a[sa..ea].cmp(&b[sb..eb]));
            if ord != Ordering::Equal {
                return ord;
            }
            (i, j) = (ea, eb);
        } else if a[i] != b[j] {
            return a[i].cmp(&b[j]);
        } else {
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j)).then_with(|| a.cmp(b))
}

pub fn eq_name(a: &OsStr, b: &OsStr) -> bool {
    a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["file10", "file2", "file1", "a", "file02", "file"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a", "file", "file1", "file02", "file2", "file10"]);
    }

    #[test]
    fn natural_order_is_total() {
        let v = ["", "0", "00", "1", "01", "a0", "a00", "a1b", "a01b", "a", "é1", "é01"];
        for x in v {
            for y in v {
                assert_eq!(natural_cmp(x, y), natural_cmp(y, x).reverse(), "{x} {y}");
                assert_eq!(natural_cmp(x, y) == Ordering::Equal, x == y);
                for z in v {
                    if natural_cmp(x, y).is_lt() && natural_cmp(y, z).is_lt() {
                        assert!(natural_cmp(x, z).is_lt(), "{x} {y} {z}");
                    }
                }
            }
        }
    }

    #[test]
    fn link_targets_stay_in_the_snapshot() {
        let mounts = [PathBuf::from(r"C:\")];
        let m = |t: &str, rel: &str| map_link_target(Path::new(t), Path::new(rel), &mounts);
        assert_eq!(
            m(r"C:\Users\x", "Documents and Settings"),
            Some(PathBuf::from(r"Users\x"))
        );
        assert_eq!(m(r"\\?\c:\Users", "l"), Some(PathBuf::from("Users")));
        assert_eq!(m(r"D:\data", "l"), None);
        assert_eq!(m(r"..\b", r"a\c\l"), Some(PathBuf::from(r"a\b")));
        assert_eq!(m(r"..\..\..\b", r"a\l"), None);
        assert_eq!(m(r"\Windows", r"a\l"), Some(PathBuf::from("Windows")));
    }

    #[test]
    fn verbatim_paths() {
        assert_eq!(verbatim(Path::new(r"C:\a\b")), PathBuf::from(r"\\?\C:\a\b"));
        assert_eq!(
            verbatim(Path::new(r"\\srv\share\b")),
            PathBuf::from(r"\\?\UNC\srv\share\b")
        );
        assert_eq!(verbatim(Path::new(r"\\?\C:\a")), PathBuf::from(r"\\?\C:\a"));
        assert_eq!(strip_verbatim(Path::new(r"\\?\C:\a")), PathBuf::from(r"C:\a"));
    }

    fn junction(link: &Path, target: &Path) {
        let o = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([link, target])
            .output()
            .unwrap();
        assert!(o.status.success());
    }

    #[test]
    fn links_are_followed_only_inside_the_snapshot() {
        let t = tempfile::tempdir().unwrap();
        let (snap, live) = (t.path().join("snap"), t.path().join("live"));
        for d in ["real/sub", "folder"] {
            std::fs::create_dir_all(snap.join(d)).unwrap();
        }
        // `real/sub` exists on the live drive too, with other content.
        std::fs::create_dir_all(live.join("real/sub")).unwrap();
        std::fs::write(live.join("real/sub/LIVE.txt"), "x").unwrap();
        junction(&snap.join("one"), &live.join("two"));
        junction(&snap.join("two"), &live.join("real"));
        junction(&snap.join("loop"), &live.join("loop"));
        junction(&snap.join("away"), t.path());

        // Reading through a link shows live files; that is what must never happen.
        assert_eq!(list_dir(&snap.join("two/sub")).unwrap().entries.len(), 1);
        assert!(is_missing(&list_inside(&snap, Path::new(r"two\sub")).unwrap_err()));
        let (rel, _) = list_or_ancestor(&snap, Path::new(r"two\sub")).unwrap();
        assert_eq!(rel, PathBuf::new());

        let mounts = [live.clone()];
        let to = |p: &str| resolve_link(&snap, Path::new(p), &mounts);
        assert_eq!(to("one").unwrap(), Some(PathBuf::from("real")), "a link to a link");
        assert_eq!(to(r"one\sub").unwrap(), Some(PathBuf::from(r"real\sub")));
        assert_eq!(to("away").unwrap(), None);
        assert!(to("loop").is_err());
        for l in ["one", "two", "loop", "away"] {
            std::fs::remove_dir(snap.join(l)).unwrap();
        }
    }

    #[test]
    fn missing_folder_falls_back_to_parent() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("a/b")).unwrap();
        let (rel, l) = list_or_ancestor(t.path(), Path::new(r"a\b\c\d")).unwrap();
        assert_eq!(rel, PathBuf::from(r"a\b"));
        assert!(l.entries.is_empty());
        let gone = t.path().join("nope");
        assert!(matches!(
            list_or_ancestor(&gone, Path::new("a")),
            Err(ReadError::SnapshotGone)
        ));
    }
}
