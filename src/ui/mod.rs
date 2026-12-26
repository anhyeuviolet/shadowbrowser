//! Application state. Drawing lives in `view`.
//!
//! Rule for this module: the interface thread never touches the disk. Every read runs in a
//! background task that answers with a `Msg`. Answers carry the generation they were asked
//! for, so a late answer for an old folder or an old snapshot is dropped.

pub mod table;
pub mod theme;
pub mod tree;
mod view;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::export::{self, Conflict, Progress, Report, Request, Target};
use crate::filter::{FilterError, FilterSpec, Matcher};
use crate::fsread::{self, Listing, ReadError};
use crate::icons::Icons;
use crate::search::{self, Outcome, Search};
use crate::settings::{Lang, Settings, ThemeChoice};
use crate::timefmt;
use crate::vss::{ListError, Provider, Snapshot, Volume};
use table::{Column, Row, Sort, Table, compute_view};
use tree::{Child, Tree};

/// How often the snapshot list is read again while the window stays open.
const REFRESH_EVERY: Duration = Duration::from_secs(300);
/// After this long an unanswered request for the snapshot list no longer blocks a new one.
const REFRESH_STUCK: Duration = Duration::from_secs(60);
const SEARCH_DELAY: Duration = Duration::from_millis(450);
/// Below this many rows, sorting is faster than starting a thread.
const SYNC_ROWS: usize = 2_000;

enum Msg {
    Volumes(Result<Vec<Volume>, ListError>),
    Dir { gen_: u64, result: Result<(PathBuf, Listing, Vec<Child>), ReadError> },
    TreeDir { epoch: u64, rel: PathBuf, result: Result<Vec<Child>, ReadError> },
    Link { gen_: u64, from: PathBuf, result: std::io::Result<Option<PathBuf>> },
    View { gen_: u64, view: Vec<u32> },
    Destination { req: Request, existing: usize },
    PickerClosed,
    JobDone { id: u64, report: Report },
    Panicked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    /// Filter the open folder.
    #[default]
    Folder,
    /// Search the open folder and everything below it.
    Below,
    Snapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

pub struct Notice {
    pub level: Level,
    pub text: String,
}

struct Job {
    id: u64,
    target: Target,
    progress: Arc<Progress>,
    report: Option<Report>,
    /// Writing to the snapshotted volume itself.
    same_volume: bool,
}

enum Action {
    Open(usize),
    Navigate(PathBuf),
    Up,
    Back,
    Forward,
    Sort(Column),
    Export { zip: bool, items: Vec<PathBuf>, keep_paths: bool },
    Volume(String),
    Snapshot(String),
    Refresh,
    FilterChanged,
    SearchNow,
    ClearFilter,
    CancelSearch,
    ToggleTree(PathBuf),
    StartJob(Request),
    CancelJob(u64),
    DismissJob(u64),
    ShowReport(u64),
    ShowInExplorer(PathBuf),
    SaveReport(u64),
}

pub struct App {
    ctx: egui::Context,
    provider: Provider,
    settings: Settings,
    persist: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    volumes: Vec<Volume>,
    list_error: Option<ListError>,
    listed_once: bool,
    refreshing: bool,
    last_refresh: Instant,
    vol_id: Option<String>,
    snap_id: Option<String>,
    /// A snapshot vanished. Until the user picks another date, none is picked for them.
    awaiting_choice: bool,

    /// Folder on screen. `wanted` is the folder the user asked for: it differs when that
    /// folder does not exist in this snapshot, and is tried again in the next one.
    cwd: PathBuf,
    wanted: PathBuf,
    browse_gen: u64,
    loading_since: Option<Instant>,
    browse_error: Option<String>,
    unreadable: usize,
    incomplete: bool,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,

    tree: Tree,
    tree_epoch: u64,
    table: Table,
    view_gen: u64,
    view_busy: bool,
    scroll_to: Option<usize>,

    filter: FilterSpec,
    filter_error: Option<FilterError>,
    scope: Scope,
    show_filters: bool,
    search: Option<Search>,
    /// True while the table shows search results instead of a folder.
    in_results: bool,
    search_outcome: Option<Outcome>,
    search_due: Option<Instant>,
    focus_search: bool,

    jobs: Vec<Job>,
    next_job: u64,
    picking: bool,
    conflict: Option<(Request, usize)>,
    report_open: Option<u64>,
    about_open: bool,
    /// The user tried to close the window while an export was running.
    confirm_close: bool,
    closing: bool,
    notice: Option<Notice>,
    icons: Icons,
    was_focused: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, provider: Provider, settings: Settings, persist: bool) -> Self {
        theme::install(ctx);
        let (tx, rx) = channel();
        let mut app = Self {
            ctx: ctx.clone(),
            provider,
            settings,
            persist,
            tx,
            rx,
            volumes: Vec::new(),
            list_error: None,
            listed_once: false,
            refreshing: false,
            last_refresh: Instant::now(),
            vol_id: None,
            snap_id: None,
            awaiting_choice: false,
            cwd: PathBuf::new(),
            wanted: PathBuf::new(),
            browse_gen: 0,
            loading_since: None,
            browse_error: None,
            unreadable: 0,
            incomplete: false,
            back: Vec::new(),
            forward: Vec::new(),
            tree: Tree::default(),
            tree_epoch: 0,
            table: Table::default(),
            view_gen: 0,
            view_busy: false,
            scroll_to: None,
            filter: FilterSpec::default(),
            filter_error: None,
            scope: Scope::Folder,
            show_filters: false,
            search: None,
            in_results: false,
            search_outcome: None,
            search_due: None,
            focus_search: false,
            jobs: Vec::new(),
            next_job: 1,
            picking: false,
            conflict: None,
            report_open: None,
            about_open: false,
            confirm_close: false,
            closing: false,
            notice: None,
            icons: Icons::new(ctx),
            was_focused: true,
        };
        app.apply_theme();
        app.refresh();
        app
    }

    fn t<'a>(&self, vi: &'a str, en: &'a str) -> &'a str {
        self.settings.lang.t(vi, en)
    }

    fn apply_theme(&self) {
        self.ctx.set_theme(match self.settings.theme {
            ThemeChoice::System => egui::ThemePreference::System,
            ThemeChoice::Light => egui::ThemePreference::Light,
            ThemeChoice::Dark => egui::ThemePreference::Dark,
        });
    }

    fn settings_changed(&self) {
        self.apply_theme();
        if self.persist {
            self.settings.save();
        }
    }

    fn say(&mut self, level: Level, text: impl Into<String>) {
        self.notice = Some(Notice { level, text: text.into() });
    }

    /// Runs `f` on its own thread. A panic there becomes a message, never a crash.
    fn task(&self, f: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let msg = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
                .unwrap_or(Msg::Panicked);
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    // ------------------------------------------------------------ snapshots

    fn volume(&self) -> Option<&Volume> {
        let id = self.vol_id.as_ref()?;
        self.volumes.iter().find(|v| v.id == *id)
    }

    fn snapshot(&self) -> Option<&Snapshot> {
        let id = self.snap_id.as_ref()?;
        self.volume()?.snapshots.iter().find(|s| s.id == *id)
    }

    fn root(&self) -> Option<PathBuf> {
        self.snapshot().map(|s| s.root.clone())
    }

    fn refresh(&mut self) {
        if self.refreshing && self.last_refresh.elapsed() < REFRESH_STUCK {
            return;
        }
        self.refreshing = true;
        self.last_refresh = Instant::now();
        let p = self.provider.clone();
        self.task(move || Msg::Volumes(p()));
    }

    fn on_volumes(&mut self, r: Result<Vec<Volume>, ListError>) {
        self.refreshing = false;
        let first = !std::mem::replace(&mut self.listed_once, true);
        let volumes = match r {
            Ok(v) => v,
            Err(e) => {
                if first {
                    self.list_error = Some(e);
                } else {
                    // Keep the list we have; it may still work.
                    let text = self.t(
                        "Không đọc lại được danh sách snapshot. Đang dùng danh sách cũ.",
                        "Could not read the snapshot list again. Using the previous one.",
                    );
                    self.say(Level::Warn, text);
                }
                return;
            }
        };
        self.list_error = None;
        let selected_before = self.snapshot().cloned();
        self.volumes = volumes;

        if self.volume().is_none() {
            let best = self
                .volumes
                .iter()
                .find(|v| !v.snapshots.is_empty())
                .or(self.volumes.first())
                .map(|v| v.id.clone());
            match best {
                Some(id) => self.select_volume(&id),
                None => self.vol_id = None,
            }
        } else if let Some(old) = selected_before
            && self.snapshot().is_none()
        {
            self.snapshot_vanished(&old);
        } else if self.snap_id.is_none()
            && let Some(id) = self.newest()
            && !self.awaiting_choice
        {
            self.select_snapshot(&id);
        }
    }

    fn newest(&self) -> Option<String> {
        self.volume()?.snapshots.first().map(|s| s.id.clone())
    }

    fn snapshot_vanished(&mut self, old: &Snapshot) {
        let when = timefmt::format(old.created, self.settings.lang);
        let text = match self.settings.lang {
            Lang::Vi => format!(
                "Snapshot {when} không còn nữa (Windows tự xoá bản cũ khi hết chỗ). Hãy chọn ngày khác."
            ),
            Lang::En => format!(
                "Snapshot {when} no longer exists (Windows deletes old ones when space runs out). Pick another date."
            ),
        };
        self.say(Level::Warn, text);
        self.snap_id = None;
        self.awaiting_choice = true;
        self.stop_search();
        self.in_results = false;
        self.leave_folder();
        self.tree.reset();
    }

    /// Forgets rows and pending answers.
    fn leave_folder(&mut self) {
        self.browse_gen += 1;
        self.view_gen += 1;
        self.view_busy = false;
        self.tree_epoch += 1;
        self.loading_since = None;
        self.browse_error = None;
        self.unreadable = 0;
        self.incomplete = false;
        self.table.clear();
    }

    fn select_volume(&mut self, id: &str) {
        if self.vol_id.as_deref() == Some(id) {
            return;
        }
        self.vol_id = Some(id.to_owned());
        self.snap_id = None;
        self.awaiting_choice = false;
        self.stop_search();
        self.in_results = false;
        self.leave_folder();
        self.cwd = PathBuf::new();
        self.wanted = PathBuf::new();
        self.back.clear();
        self.forward.clear();
        self.tree.reset();
        if let Some(s) = self.newest() {
            self.select_snapshot(&s);
        }
    }

    fn select_snapshot(&mut self, id: &str) {
        if self.snap_id.as_deref() == Some(id) {
            return;
        }
        self.snap_id = Some(id.to_owned());
        self.awaiting_choice = false;
        self.notice = None;
        self.leave_folder();
        self.tree.snapshot_changed();
        if self.in_results {
            // Same question, other day.
            self.start_search();
        } else {
            self.load(self.wanted.clone());
        }
    }

    /// Neighbour in time: -1 is older, +1 is newer.
    fn neighbour(&self, step: isize) -> Option<String> {
        let v = self.volume()?;
        let pos = v.snapshots.iter().position(|s| Some(&s.id) == self.snap_id.as_ref())?;
        let i = pos.checked_add_signed(-step)?;
        v.snapshots.get(i).map(|s| s.id.clone())
    }

    // ------------------------------------------------------------ browsing

    fn load(&mut self, rel: PathBuf) {
        let Some(root) = self.root() else { return };
        self.browse_gen += 1;
        self.view_gen += 1;
        self.view_busy = false;
        self.loading_since = Some(Instant::now());
        self.browse_error = None;
        self.unreadable = 0;
        self.incomplete = false;
        self.table.clear();
        self.cwd = rel.clone();
        let gen_ = self.browse_gen;
        self.task(move || {
            let result = fsread::list_or_ancestor(&root, &rel).map(|(rel, list)| {
                let kids = Tree::prepare(&list.entries);
                (rel, list, kids)
            });
            Msg::Dir { gen_, result }
        });
    }

    fn navigate(&mut self, rel: PathBuf) {
        if rel != self.cwd || self.in_results {
            self.back.push(self.cwd.clone());
            self.forward.clear();
        }
        self.go(rel);
    }

    fn go(&mut self, rel: PathBuf) {
        self.leave_results();
        self.notice = None;
        self.wanted = rel.clone();
        self.scroll_to = Some(0);
        self.tree.reveal(&rel);
        self.load(rel);
    }

    /// Back to normal browsing. The filter text belonged to the search, so it goes too.
    fn leave_results(&mut self) {
        self.stop_search();
        if self.in_results || self.scope == Scope::Folder {
            self.filter = FilterSpec { regex: self.filter.regex, ..FilterSpec::default() };
            self.filter_error = None;
        }
        self.in_results = false;
        self.search_outcome = None;
        self.search_due = None;
    }

    fn on_dir(&mut self, result: Result<(PathBuf, Listing, Vec<Child>), ReadError>) {
        self.loading_since = None;
        match result {
            Ok((rel, list, kids)) => {
                if rel != self.wanted {
                    let shown = |p: &Path| {
                        if p.as_os_str().is_empty() { "\\".into() } else { p.display().to_string() }
                    };
                    let text = match self.settings.lang {
                        Lang::Vi => format!(
                            "Thư mục {} chưa có ở thời điểm này. Đang xem {}.",
                            shown(&self.wanted),
                            shown(&rel)
                        ),
                        Lang::En => format!(
                            "Folder {} does not exist at this point in time. Showing {}.",
                            shown(&self.wanted),
                            shown(&rel)
                        ),
                    };
                    self.say(Level::Info, text);
                }
                self.tree.set_children(&rel, kids);
                self.tree.reveal(&rel);
                let dir: Arc<Path> = rel.as_path().into();
                self.cwd = rel;
                self.unreadable = list.unreadable;
                self.incomplete = list.incomplete;
                self.table.rows = Arc::new(
                    list.entries.into_iter().map(|entry| Row { entry, dir: dir.clone() }).collect(),
                );
                self.refresh_view();
            }
            Err(ReadError::SnapshotGone) => self.on_snapshot_gone(),
            Err(ReadError::Io(e)) => {
                self.browse_error = Some(if e.kind() == std::io::ErrorKind::PermissionDenied {
                    self.t(
                        "Không có quyền đọc thư mục này.",
                        "You do not have permission to read this folder.",
                    )
                    .to_owned()
                } else {
                    e.to_string()
                });
            }
        }
    }

    fn on_snapshot_gone(&mut self) {
        if let Some(old) = self.snapshot().cloned() {
            if let Some(v) = self.volumes.iter_mut().find(|v| Some(&v.id) == self.vol_id.as_ref()) {
                v.snapshots.retain(|s| s.id != old.id);
            }
            self.snapshot_vanished(&old);
        }
        self.refresh();
    }

    fn matcher(&mut self) -> Option<Matcher> {
        match self.filter.compile() {
            Ok(m) => {
                self.filter_error = None;
                Some(m)
            }
            Err(e) => {
                self.filter_error = Some(e);
                None
            }
        }
    }

    /// Filters and sorts the rows we have.
    fn refresh_view(&mut self) {
        self.view_gen += 1;
        self.view_busy = false;
        if self.search.is_some() {
            return; // results are appended as they come and sorted at the end
        }
        let matcher = if self.in_results || self.scope != Scope::Folder {
            None
        } else {
            match self.matcher() {
                Some(m) => Some(m),
                None => return, // half-typed input: keep what is on screen
            }
        };
        let rows = self.table.rows.clone();
        let hidden = self.settings.show_hidden || self.in_results;
        let sort = self.table.sort;
        if rows.len() <= SYNC_ROWS {
            self.table.set_view(compute_view(&rows, matcher.as_ref(), hidden, sort));
        } else {
            let gen_ = self.view_gen;
            self.view_busy = true;
            self.task(move || Msg::View {
                gen_,
                view: compute_view(&rows, matcher.as_ref(), hidden, sort),
            });
        }
    }

    fn open_row(&mut self, pos: usize) {
        let Some((_, row)) = self.table.row(pos) else { return };
        let rel = row.rel();
        if row.entry.is_link {
            let Some(root) = self.root() else { return };
            let mounts = self.volume().map(|v| v.mounts.clone()).unwrap_or_default();
            let gen_ = self.browse_gen;
            self.task(move || Msg::Link {
                gen_,
                result: fsread::resolve_link(&root, &rel, &mounts).map(|to| {
                    // A link to a file opens the folder that holds the file.
                    to.map(|t| match t.parent() {
                        Some(p) if root.join(&t).is_file() => p.to_path_buf(),
                        _ => t,
                    })
                }),
                from: rel,
            });
        } else if row.entry.is_dir {
            self.navigate(rel);
        }
    }

    // ------------------------------------------------------------ search

    fn stop_search(&mut self) {
        self.search = None; // dropping it cancels the threads
        self.search_due = None;
    }

    fn start_search(&mut self) {
        let was_running = self.search.is_some();
        self.stop_search();
        let Some(root) = self.root() else { return };
        let Some(m) = self.matcher() else {
            // Half-typed input. The rows on screen are from a search that never finished.
            if was_running {
                self.search_outcome = Some(Outcome::Cancelled);
            }
            return;
        };
        let base = if self.scope == Scope::Snapshot { PathBuf::new() } else { self.cwd.clone() };
        self.browse_gen += 1;
        self.view_gen += 1;
        self.view_busy = false;
        self.loading_since = None;
        self.browse_error = None;
        self.unreadable = 0;
        self.incomplete = false;
        self.table.clear();
        self.in_results = true;
        self.search_outcome = None;
        self.scroll_to = Some(0);
        let ctx = self.ctx.clone();
        // Batches can arrive thousands of times per second; the screen needs far fewer.
        self.search = Some(search::start(root, base, m, move || {
            ctx.request_repaint_after(Duration::from_millis(60));
        }));
    }

    fn poll_search(&mut self) {
        let Some(s) = &self.search else { return };
        let mut done = None;
        let deadline = Instant::now() + Duration::from_millis(4);
        let rows = Arc::make_mut(&mut self.table.rows);
        while Instant::now() < deadline {
            match s.events.try_recv() {
                Ok(search::Event::Batch(b)) => {
                    let n = rows.len() as u32;
                    self.table.view.extend(n..n + b.len() as u32);
                    rows.extend(b.into_iter().map(|h| Row { entry: h.entry, dir: h.dir }));
                }
                Ok(search::Event::Done(o)) => {
                    done = Some(o);
                    break;
                }
                Err(_) => break,
            }
        }
        let Some(outcome) = done else {
            self.ctx.request_repaint_after(Duration::from_millis(60));
            return;
        };
        self.unreadable = s.stats.unreadable.load(Ordering::Relaxed);
        self.search = None;
        if outcome == Outcome::SnapshotGone {
            self.on_snapshot_gone();
            return;
        }
        self.search_outcome = Some(outcome);
        self.refresh_view();
    }

    fn filter_changed(&mut self) {
        match self.scope {
            Scope::Folder => {
                if self.in_results {
                    self.stop_search();
                    self.in_results = false;
                    self.load(self.cwd.clone());
                } else {
                    self.refresh_view();
                }
            }
            _ if self.filter.is_empty() => {
                self.stop_search();
                if self.in_results {
                    self.in_results = false;
                    self.load(self.cwd.clone());
                } else {
                    self.filter_error = None;
                    self.refresh_view();
                }
            }
            _ => {
                self.search_due = Some(Instant::now() + SEARCH_DELAY);
                self.ctx.request_repaint_after(SEARCH_DELAY);
            }
        }
    }

    // ------------------------------------------------------------ export

    fn pick_destination(&mut self, zip: bool, items: Vec<PathBuf>, keep_paths: bool) {
        let Some(snap) = self.snapshot().cloned() else { return };
        if items.is_empty() || self.picking {
            return;
        }
        self.picking = true;
        let title = if zip {
            self.t("Lưu thành tệp ZIP", "Save as a ZIP file")
        } else {
            self.t("Chọn thư mục để xuất ra", "Choose the folder to export to")
        }
        .to_owned();
        let name = suggested_name(&items, &snap, self.volume());
        self.task(move || {
            let dlg = rfd::FileDialog::new().set_title(title);
            let target = if zip {
                dlg.add_filter("ZIP", &["zip"]).set_file_name(name).save_file().map(Target::Zip)
            } else {
                dlg.pick_folder().map(Target::Folder)
            };
            let Some(target) = target else { return Msg::PickerClosed };
            let req = Request {
                root: snap.root,
                items,
                target,
                conflict: Conflict::KeepBoth,
                keep_paths,
            };
            Msg::Destination { existing: export::existing_targets(&req), req }
        });
    }

    fn start_job(&mut self, req: Request) {
        let id = self.next_job;
        self.next_job += 1;
        let progress = Arc::new(Progress::default());
        let (Target::Folder(out) | Target::Zip(out)) = &req.target;
        let same_volume = self
            .volume()
            .is_some_and(|v| v.mounts.iter().any(|m| fsread::strip_verbatim(out).starts_with(m)));
        self.jobs.push(Job {
            id,
            target: req.target.clone(),
            progress: progress.clone(),
            report: None,
            same_volume,
        });
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        export::spawn(req, progress, move |report| {
            let _ = tx.send(Msg::JobDone { id, report });
            ctx.request_repaint();
        });
    }

    fn running_jobs(&self) -> usize {
        self.jobs.iter().filter(|j| j.report.is_none()).count()
    }

    // ------------------------------------------------------------ events

    fn on_msg(&mut self, m: Msg) {
        match m {
            Msg::Volumes(r) => self.on_volumes(r),
            Msg::Dir { gen_, result } if gen_ == self.browse_gen => self.on_dir(result),
            Msg::TreeDir { epoch, rel, result } if epoch == self.tree_epoch => match result {
                Ok(kids) => self.tree.set_children(&rel, kids),
                Err(ReadError::SnapshotGone) => self.on_snapshot_gone(),
                Err(ReadError::Io(e)) => {
                    self.tree.set_children(&rel, Vec::new());
                    // An open folder that is absent on this date is normal, not an error.
                    if !fsread::is_missing(&e) {
                        let what = self.t("Không đọc được thư mục", "Could not read folder");
                        self.say(Level::Warn, format!("{what} {}: {e}", rel.display()));
                    }
                }
            },
            Msg::View { gen_, view } if gen_ == self.view_gen => {
                self.view_busy = false;
                self.table.set_view(view);
            }
            Msg::Link { gen_, from, result } if gen_ == self.browse_gen => match result {
                Ok(Some(rel)) => self.navigate(rel),
                Ok(None) => {
                    let text = match self.settings.lang {
                        Lang::Vi => format!(
                            "{} là liên kết sang ổ đĩa khác, không nằm trong snapshot này.",
                            from.display()
                        ),
                        Lang::En => format!(
                            "{} links to another volume, which is not part of this snapshot.",
                            from.display()
                        ),
                    };
                    self.say(Level::Info, text);
                }
                Err(e) => self.say(Level::Error, format!("{}: {e}", from.display())),
            },
            Msg::Destination { req, existing } => {
                self.picking = false;
                if existing > 0 {
                    self.conflict = Some((req, existing));
                } else {
                    self.start_job(req);
                }
            }
            Msg::PickerClosed => self.picking = false,
            Msg::JobDone { id, report } => {
                if let Some(f) = &report.fatal {
                    crate::logging::write(&format!("export stopped: {f}"));
                }
                if let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) {
                    j.report = Some(report);
                }
            }
            Msg::Panicked => {
                self.refreshing = false;
                self.picking = false;
                self.view_busy = false;
                self.loading_since = None;
                let text = match self.settings.lang {
                    Lang::Vi => format!(
                        "Có lỗi bất ngờ ở một việc chạy nền. Chi tiết: {}",
                        crate::logging::path().display()
                    ),
                    Lang::En => format!(
                        "A background task failed unexpectedly. Details: {}",
                        crate::logging::path().display()
                    ),
                };
                self.say(Level::Error, text);
            }
            // Late answers for a folder or snapshot that is no longer on screen.
            Msg::Dir { .. } | Msg::TreeDir { .. } | Msg::View { .. } | Msg::Link { .. } => {}
        }
    }

    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            self.on_msg(m);
        }
        self.poll_search();
        self.icons.poll(&self.ctx.clone());
        if self.search_due.is_some_and(|t| Instant::now() >= t) {
            self.search_due = None;
            self.start_search();
        }
        // New snapshots appear and old ones go while the window stays open for days.
        let focused = self.ctx.input(|i| i.focused);
        let came_back = focused && !self.was_focused;
        self.was_focused = focused;
        let age = self.last_refresh.elapsed();
        if age >= REFRESH_EVERY || (came_back && age > Duration::from_secs(30)) {
            self.refresh();
        }
        // While a refresh is under way its answer wakes the window up.
        let next = if self.refreshing { REFRESH_STUCK } else { REFRESH_EVERY };
        self.ctx.request_repaint_after(next.saturating_sub(age).max(Duration::from_secs(1)));
        if self.running_jobs() > 0 {
            self.ctx.request_repaint_after(Duration::from_millis(100));
        }

        let label = self.volume().map(Volume::title).unwrap_or_default();
        if let Some(root) = self.root() {
            for rel in self.tree.update(&label) {
                let (epoch, root) = (self.tree_epoch, root.clone());
                self.task(move || {
                    let result = match fsread::list_inside(&root, &rel) {
                        Ok(l) => Ok(Tree::prepare(&l.entries)),
                        Err(_) if !fsread::root_is_alive(&root) => Err(ReadError::SnapshotGone),
                        Err(e) => Err(ReadError::Io(e)),
                    };
                    Msg::TreeDir { epoch, rel, result }
                });
            }
        }
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::Open(pos) => self.open_row(pos),
            Action::Navigate(p) => self.navigate(p),
            Action::Up => {
                let mut p = self.cwd.clone();
                // From search results, the first step is back to the folder itself.
                if self.in_results || p.pop() {
                    self.navigate(p);
                }
            }
            Action::Back => {
                if let Some(p) = self.back.pop() {
                    self.forward.push(self.cwd.clone());
                    self.go(p);
                }
            }
            Action::Forward => {
                if let Some(p) = self.forward.pop() {
                    self.back.push(self.cwd.clone());
                    self.go(p);
                }
            }
            Action::Sort(c) => {
                let s = &mut self.table.sort;
                *s = Sort { column: c, ascending: if s.column == c { !s.ascending } else { true } };
                self.refresh_view();
            }
            Action::Export { zip, items, keep_paths } => {
                self.pick_destination(zip, items, keep_paths);
            }
            Action::Volume(id) => {
                self.notice = None;
                self.select_volume(&id);
            }
            Action::Snapshot(id) => self.select_snapshot(&id),
            Action::Refresh => {
                self.refresh();
                if self.in_results {
                    self.start_search();
                } else {
                    self.load(self.wanted.clone());
                }
            }
            Action::FilterChanged => self.filter_changed(),
            Action::SearchNow => {
                if self.scope != Scope::Folder && !self.filter.is_empty() {
                    self.start_search();
                }
            }
            Action::ClearFilter => {
                self.filter = FilterSpec { regex: self.filter.regex, ..FilterSpec::default() };
                self.filter_error = None;
                self.filter_changed();
            }
            Action::CancelSearch => {
                if let Some(s) = &self.search {
                    s.cancel();
                }
            }
            Action::ToggleTree(p) => self.tree.toggle(&p),
            Action::StartJob(r) => self.start_job(r),
            Action::CancelJob(id) => {
                if let Some(j) = self.jobs.iter().find(|j| j.id == id) {
                    j.progress.cancel.store(true, Ordering::Relaxed);
                }
            }
            Action::DismissJob(id) => {
                self.jobs.retain(|j| j.id != id);
                if self.report_open == Some(id) {
                    self.report_open = None;
                }
            }
            Action::ShowReport(id) => self.report_open = Some(id),
            Action::ShowInExplorer(p) => {
                // `/select,` must stay outside the quotes, which `arg` would not do.
                use std::os::windows::process::CommandExt;
                let _ = std::process::Command::new(crate::vss::windows_dir().join("explorer.exe"))
                    .raw_arg(format!("/select,\"{}\"", p.display()))
                    .spawn();
            }
            Action::SaveReport(id) => {
                if let Some(text) =
                    self.jobs.iter().find(|j| j.id == id).and_then(|j| j.report.as_ref())
                {
                    // The BOM makes Notepad and Excel read Vietnamese correctly.
                    let text = format!("\u{feff}{}", text.to_text());
                    self.picking = true;
                    self.task(move || {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Text", &["txt"])
                            .set_file_name("shadowbrowser-report.txt")
                            .save_file()
                        {
                            let _ = std::fs::write(p, text);
                        }
                        Msg::PickerClosed
                    });
                }
            }
        }
    }

    /// Closing the window ends the process, and with it any running export.
    fn guard_close(&mut self) {
        let busy = self.running_jobs() > 0;
        if self.ctx.input(|i| i.viewport().close_requested()) && busy {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close = !self.closing;
        }
        if !busy {
            self.confirm_close = false;
            if self.closing {
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Cancels every export; the window closes once they have cleaned up.
    fn cancel_and_close(&mut self) {
        for j in &self.jobs {
            j.progress.cancel.store(true, Ordering::Relaxed);
        }
        self.confirm_close = false;
        self.closing = true;
    }

    /// One frame: take in answers, draw, then carry out what the user asked for.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.poll();
        self.guard_close();
        let mut actions = Vec::new();
        self.keyboard(ui, &mut actions);
        self.draw(ui, &mut actions);
        for a in actions {
            self.act(a);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

fn suggested_name(items: &[PathBuf], snap: &Snapshot, vol: Option<&Volume>) -> String {
    let stem = match items {
        [one] if !one.as_os_str().is_empty() => {
            one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        }
        _ => {
            let drive = vol
                .and_then(|v| v.mounts.first())
                .map(|m| m.display().to_string())
                .unwrap_or_default();
            let drive: String = drive.chars().filter(char::is_ascii_alphanumeric).collect();
            format!("snapshot {drive}").trim_end().to_owned()
        }
    };
    let when = timefmt::to_local(snap.created)
        .map(|t| t.format(" %Y-%m-%d %Hh%M").to_string())
        .unwrap_or_default();
    format!("{stem}{when}.zip")
}

#[cfg(test)]
mod tests;
