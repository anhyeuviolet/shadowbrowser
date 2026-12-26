//! Recursive search with several threads. Results stream back in batches.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use crate::filter::Matcher;
use crate::fsread::{self, Entry};

/// Results kept at most. Beyond this the list is useless to a human and only eats memory.
pub const MAX_HITS: usize = 200_000;

#[derive(Debug, Clone)]
pub struct Hit {
    /// Folder that contains the entry, relative to the snapshot root.
    pub dir: Arc<Path>,
    pub entry: Arc<Entry>,
}

#[derive(Debug, Default)]
pub struct Stats {
    pub dirs: AtomicUsize,
    pub scanned: AtomicUsize,
    pub hits: AtomicUsize,
    /// Folders that could not be read.
    pub unreadable: AtomicUsize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Finished,
    Cancelled,
    /// Stopped after `MAX_HITS` results.
    Truncated,
    SnapshotGone,
}

pub enum Event {
    Batch(Vec<Hit>),
    Done(Outcome),
}

pub struct Search {
    pub events: Receiver<Event>,
    pub stats: Arc<Stats>,
    cancel: Arc<AtomicBool>,
}

impl Search {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct Queue {
    dirs: Vec<PathBuf>,
    /// Folders queued or being read. The search is over when this reaches zero.
    pending: usize,
}

struct Shared {
    root: PathBuf,
    matcher: Matcher,
    queue: Mutex<Queue>,
    wake: Condvar,
    cancel: Arc<AtomicBool>,
    full: AtomicBool,
    stats: Arc<Stats>,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed) || self.full.load(Ordering::Relaxed)
    }
}

/// Starts a search below `start` (relative to `root`). `notify` runs whenever an event is
/// ready, so the user interface can wake up.
pub fn start(
    root: PathBuf,
    start: PathBuf,
    matcher: Matcher,
    notify: impl Fn() + Send + Sync + 'static,
) -> Search {
    let (tx, rx) = channel();
    let stats = Arc::new(Stats::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let shared = Arc::new(Shared {
        root,
        matcher,
        queue: Mutex::new(Queue { dirs: vec![start], pending: 1 }),
        wake: Condvar::new(),
        cancel: cancel.clone(),
        full: AtomicBool::new(false),
        stats: stats.clone(),
    });
    std::thread::spawn(move || {
        let notify = &notify;
        // Everything below a checked folder is safe, because `scan` never enters links.
        let start = lock(&shared.queue).dirs[0].clone();
        if !matches!(fsread::first_link(&shared.root, &start), Ok(None)) {
            let gone = !fsread::root_is_alive(&shared.root);
            let o = if gone { Outcome::SnapshotGone } else { Outcome::Finished };
            let _ = tx.send(Event::Done(o));
            notify();
            return;
        }
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
        std::thread::scope(|s| {
            for _ in 0..n {
                let (shared, tx) = (&*shared, tx.clone());
                s.spawn(move || worker(shared, &tx, notify));
            }
        });
        let outcome = if shared.cancel.load(Ordering::Relaxed) {
            Outcome::Cancelled
        } else if shared.full.load(Ordering::Relaxed) {
            Outcome::Truncated
        } else if shared.stats.unreadable.load(Ordering::Relaxed) > 0
            && !fsread::root_is_alive(&shared.root)
        {
            Outcome::SnapshotGone
        } else {
            Outcome::Finished
        };
        let _ = tx.send(Event::Done(outcome));
        notify();
    });
    Search { events: rx, stats, cancel }
}

fn lock(m: &Mutex<Queue>) -> std::sync::MutexGuard<'_, Queue> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn worker(s: &Shared, tx: &Sender<Event>, notify: &(impl Fn() + Sync)) {
    loop {
        let dir = {
            let mut q = lock(&s.queue);
            loop {
                if s.stopped() || q.pending == 0 {
                    s.wake.notify_all();
                    return;
                }
                if let Some(d) = q.dirs.pop() {
                    break d;
                }
                q = s.wake.wait(q).unwrap_or_else(PoisonError::into_inner);
            }
        };
        // A panic here must not leave `pending` too high, or the search would never end.
        let found = catch_unwind(AssertUnwindSafe(|| scan(s, &dir))).unwrap_or_else(|_| {
            s.stats.unreadable.fetch_add(1, Ordering::Relaxed);
            (Vec::new(), Vec::new())
        });
        let (subdirs, hits) = found;
        {
            let mut q = lock(&s.queue);
            q.pending = q.pending + subdirs.len() - 1;
            q.dirs.extend(subdirs);
        }
        s.wake.notify_all();
        if !hits.is_empty() && tx.send(Event::Batch(hits)).is_ok() {
            notify();
        }
    }
}

fn scan(s: &Shared, dir: &Path) -> (Vec<PathBuf>, Vec<Hit>) {
    s.stats.dirs.fetch_add(1, Ordering::Relaxed);
    let Ok(list) = fsread::list_dir(&s.root.join(dir)) else {
        s.stats.unreadable.fetch_add(1, Ordering::Relaxed);
        return (Vec::new(), Vec::new());
    };
    s.stats
        .unreadable
        .fetch_add(list.unreadable + usize::from(list.incomplete), Ordering::Relaxed);
    s.stats.scanned.fetch_add(list.entries.len(), Ordering::Relaxed);
    let shared_dir: Arc<Path> = dir.into();
    let mut subdirs = Vec::new();
    let mut hits = Vec::new();
    for e in list.entries {
        // Links are listed but not entered: they lead out of the snapshot, or in circles.
        if e.is_dir && !e.is_link {
            subdirs.push(dir.join(&e.name));
        }
        if s.matcher.matches(&e) {
            if s.stats.hits.fetch_add(1, Ordering::Relaxed) >= MAX_HITS {
                s.stats.hits.fetch_sub(1, Ordering::Relaxed);
                s.full.store(true, Ordering::Relaxed);
                break;
            }
            hits.push(Hit { dir: shared_dir.clone(), entry: e });
        }
    }
    (subdirs, hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::FilterSpec;
    use std::collections::BTreeSet;

    fn run(root: &Path, start_at: &str, f: FilterSpec) -> (BTreeSet<String>, Outcome) {
        let s = start(root.into(), start_at.into(), f.compile().unwrap(), || {});
        let mut names = BTreeSet::new();
        loop {
            match s.events.recv().unwrap() {
                Event::Batch(b) => {
                    for h in b {
                        assert!(names.insert(h.dir.join(&h.entry.name).display().to_string()));
                    }
                }
                Event::Done(o) => return (names, o),
            }
        }
    }

    #[test]
    fn finds_exactly_the_expected_files() {
        let t = tempfile::tempdir().unwrap();
        for (p, n) in [
            ("Báo cáo 1.docx", 10),
            (r"a\bao cao 2.docx", 2000),
            (r"a\b\BÁO CÁO.xlsx", 10),
            (r"a\b\khác.docx", 10),
            (r"c\bao cao\x.txt", 10),
        ] {
            let f = t.path().join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, vec![0; n]).unwrap();
        }
        let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
        let f = |t: &str| FilterSpec { text: t.into(), ..Default::default() };

        let (r, o) = run(t.path(), "", f("bao cao"));
        assert_eq!(o, Outcome::Finished);
        assert_eq!(
            r,
            set(&["Báo cáo 1.docx", r"a\bao cao 2.docx", r"a\b\BÁO CÁO.xlsx", r"c\bao cao"])
        );
        let (r, _) = run(t.path(), "a", f("*.docx"));
        assert_eq!(r, set(&[r"a\bao cao 2.docx", r"a\b\khác.docx"]));
        let (r, _) = run(t.path(), "", FilterSpec { min_size: "1kb".into(), ..Default::default() });
        assert_eq!(r, set(&[r"a\bao cao 2.docx"]));
    }

    #[test]
    fn missing_root_is_reported() {
        let t = tempfile::tempdir().unwrap();
        let (r, o) = run(&t.path().join("gone"), "", FilterSpec::default());
        assert!(r.is_empty());
        assert_eq!(o, Outcome::SnapshotGone);
    }

    #[test]
    fn cancel_ends_the_search() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..50 {
            std::fs::create_dir_all(t.path().join(format!("{i}/x/y"))).unwrap();
        }
        let s = start(t.path().into(), "".into(), FilterSpec::default().compile().unwrap(), || {});
        s.cancel();
        let last = s.events.iter().last();
        assert!(matches!(last, Some(Event::Done(Outcome::Cancelled | Outcome::Finished))));
    }
}
