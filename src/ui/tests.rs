//! Drives the real interface without a window. Ordinary folders stand in for snapshots.
//! Set `SHOTS=<folder>` to also write PNG pictures of the main screens.

use std::fs;
use std::sync::Mutex;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::*;

type Shared = Arc<Mutex<Result<Vec<Volume>, ListError>>>;
type H = Harness<'static, Option<App>>;

struct World {
    dir: tempfile::TempDir,
    list: Shared,
}

fn at(day: u32, hour: u32) -> timefmt::FileTime {
    use chrono::TimeZone;
    let t = chrono::Local.with_ymd_and_hms(2026, 12, day, hour, 0, 0).unwrap();
    timefmt::from_utc(t.to_utc())
}

impl World {
    /// Three days. `Dự án\2026` exists only on the 25th and 26th.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let put = |day: &str, rel: &str, n: usize| {
            let p = dir.path().join(day).join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, vec![b'x'; n]).unwrap();
        };
        for day in ["24", "25", "26"] {
            for (f, n) in [
                ("Báo cáo tháng 12.docx", 48_213),
                ("Bảng lương.xlsx", 1_204_224),
                ("Ghi chú.txt", 312),
                ("Ảnh chụp.png", 2_482_110),
                ("月次報告.pdf", 733_184),
                (r"Hợp đồng\Hợp đồng A.pdf", 90_000),
                (r"Hợp đồng\Hợp đồng B.pdf", 120_000),
                (r"Kế toán\2025\Báo cáo quý 4.xlsx", 64_000),
                (r"Dự án\Kế hoạch.docx", 20_000),
            ] {
                put(day, f, n);
            }
        }
        for day in ["25", "26"] {
            put(day, r"Dự án\2026\Báo cáo tiến độ.docx", 30_000);
        }
        put("26", r"Dự án\2026\Mới.txt", 5);
        let w = Self { dir, list: Arc::new(Mutex::new(Ok(Vec::new()))) };
        let list = vec![
            Volume {
                id: "vol-d".into(),
                label: "STORAGE".into(),
                mounts: vec!["D:\\".into()],
                snapshots: vec![w.snap(26), w.snap(25), w.snap(24)],
            },
            Volume {
                id: "vol-e".into(),
                label: "DATA-2".into(),
                mounts: vec!["E:\\".into()],
                snapshots: vec![],
            },
        ];
        *w.list.lock().unwrap() = Ok(list);
        w
    }

    fn snap(&self, day: u32) -> Snapshot {
        Snapshot {
            id: format!("s{day}"),
            root: self.dir.path().join(day.to_string()),
            created: at(day, 7),
        }
    }

    fn open(&self) -> H {
        self.open_with(Settings { theme: ThemeChoice::Light, ..Settings::default() })
    }

    fn open_with(&self, settings: Settings) -> H {
        self.open_full(settings, true)
    }

    fn open_full(&self, settings: Settings, strict_glyphs: bool) -> H {
        let list = self.list.clone();
        let provider: Provider = Arc::new(move || list.lock().unwrap().clone());
        let builder = Harness::builder()
            .with_size(egui::vec2(1180.0, 740.0))
            // Same source of fallback fonts as eframe uses in the real window.
            .with_context_setup(|c| {
                c.add_font_provider(Arc::new(egui_system_font_provider::SystemFontProvider::new()));
            })
            .wgpu();
        let builder = if strict_glyphs { builder } else { builder.allow_missing_glyphs() };
        let mut h = builder.build_ui_state(
            move |ui, app: &mut Option<App>| {
                app.get_or_insert_with(|| {
                    App::new(ui.ctx(), provider.clone(), settings.clone(), false)
                })
                .show(ui);
            },
            None,
        );
        settle(&mut h);
        h
    }

    /// What Windows does at night: a snapshot goes away.
    fn delete(&self, day: u32) {
        fs::remove_dir_all(self.dir.path().join(day.to_string())).unwrap();
        for v in self.list.lock().unwrap().as_mut().unwrap() {
            v.snapshots.retain(|s| s.id != format!("s{day}"));
        }
    }
}

fn app(h: &mut H) -> &mut App {
    h.state_mut().as_mut().unwrap()
}

/// Steps until every background task has answered.
fn settle(h: &mut H) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        h.step();
        let a = app(h);
        let busy = a.refreshing
            || a.view_busy
            || a.loading_since.is_some()
            || a.search.is_some()
            || a.search_due.is_some()
            || a.running_jobs() > 0
            || a.tree.is_loading()
            || a.icons.is_loading();
        if !busy {
            break;
        }
        assert!(Instant::now() < end, "still busy after 20 s");
        std::thread::sleep(Duration::from_millis(2));
    }
    h.step();
    h.step();
}

fn act(h: &mut H, a: Action) {
    app(h).act(a);
    settle(h);
}

fn names(h: &mut H) -> Vec<String> {
    let t = &app(h).table;
    (0..t.view.len()).map(|p| t.row(p).unwrap().1.entry.label.to_string()).collect()
}

fn type_text(h: &mut H, s: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    h.step();
    h.step();
    h.event(egui::Event::Text(s.into()));
    h.step();
    settle(h);
}

fn shot(h: &mut H, name: &str) {
    let Some(dir) = std::env::var_os("SHOTS") else { return };
    h.step();
    let img = h.render().unwrap();
    img.save(PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
}

#[test]
fn opens_the_newest_snapshot() {
    let w = World::new();
    let mut h = w.open();
    assert_eq!(app(&mut h).snap_id.as_deref(), Some("s26"));
    assert_eq!(
        names(&mut h),
        [
            "Dự án",
            "Hợp đồng",
            "Kế toán",
            "Ảnh chụp.png",
            "Bảng lương.xlsx",
            "Báo cáo tháng 12.docx",
            "Ghi chú.txt",
            "月次報告.pdf"
        ]
    );
    // The row really is on screen, not only in the state.
    h.get_by_label("Bảng lương.xlsx");
}

#[test]
fn c6_changing_the_day_keeps_the_folder() {
    let w = World::new();
    let mut h = w.open();
    act(&mut h, Action::Navigate(r"Dự án\2026".into()));
    assert_eq!(names(&mut h), ["Báo cáo tiến độ.docx", "Mới.txt"]);

    act(&mut h, Action::Snapshot("s25".into()));
    assert_eq!(names(&mut h), ["Báo cáo tiến độ.docx"]);

    // The folder did not exist yet on the 24th: show its parent and say so.
    act(&mut h, Action::Snapshot("s24".into()));
    assert_eq!(app(&mut h).cwd, PathBuf::from("Dự án"));
    assert_eq!(names(&mut h), ["Kế hoạch.docx"]);
    assert_eq!(app(&mut h).notice.as_ref().unwrap().level, Level::Info);

    // Going forward again returns to the folder the user wanted.
    act(&mut h, Action::Snapshot("s26".into()));
    assert_eq!(app(&mut h).cwd, PathBuf::from(r"Dự án\2026"));
    assert!(app(&mut h).notice.is_none());
}

#[test]
fn c6_snapshot_deleted_while_it_is_open() {
    let w = World::new();
    let mut h = w.open();
    act(&mut h, Action::Snapshot("s24".into()));
    w.delete(24);
    // This is the click that killed the original program.
    act(&mut h, Action::Navigate("Hợp đồng".into()));
    let a = app(&mut h);
    assert_eq!(a.notice.as_ref().unwrap().level, Level::Warn);
    assert_eq!(a.snap_id, None, "never jump to another date silently");
    assert_eq!(a.volume().unwrap().snapshots.len(), 2);
    assert!(a.table.rows.is_empty());
    shot(&mut h, "snapshot-gone");
    act(&mut h, Action::Snapshot("s25".into()));
    assert_eq!(names(&mut h).len(), 2, "still in the same folder");

    // Also when expanding the tree, and when only the list notices it.
    w.delete(25);
    act(&mut h, Action::ToggleTree("Kế toán".into()));
    act(&mut h, Action::Refresh);
    assert_eq!(app(&mut h).snap_id, None);
    act(&mut h, Action::Snapshot("s26".into()));
    assert_eq!(names(&mut h).len(), 2, "still in the same folder");
}

#[test]
fn c6_new_snapshot_appears_overnight() {
    let w = World::new();
    let mut h = w.open();
    act(&mut h, Action::Navigate("Hợp đồng".into()));
    let mut newer = w.snap(25);
    newer.id = "s27".into();
    newer.created = at(27, 7);
    w.list.lock().unwrap().as_mut().unwrap()[0].snapshots.insert(0, newer);
    app(&mut h).refresh();
    settle(&mut h);
    let a = app(&mut h);
    assert_eq!(a.volume().unwrap().snapshots.len(), 4);
    assert_eq!(a.snap_id.as_deref(), Some("s26"), "the open snapshot stays");
    assert_eq!(a.cwd, PathBuf::from("Hợp đồng"));
    assert_eq!(a.neighbour(1).as_deref(), Some("s27"));
}

#[test]
fn c6_rapid_switching_with_deletions_never_panics() {
    let w = World::new();
    let mut h = w.open();
    let mut x = 7u32;
    for i in 0..400 {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let a = app(&mut h);
        match (x >> 16) % 9 {
            0 => a.act(Action::Snapshot("s24".into())),
            1 => a.act(Action::Snapshot("s25".into())),
            2 => a.act(Action::Snapshot("s26".into())),
            3 => a.act(Action::Navigate(r"Dự án\2026".into())),
            4 => a.act(Action::Up),
            5 => a.act(Action::Back),
            6 => a.act(Action::ToggleTree("Dự án".into())),
            7 => a.act(Action::Open(0)),
            _ => a.act(Action::Volume(if i % 2 == 0 { "vol-e" } else { "vol-d" }.into())),
        }
        // No settling: answers arrive late and out of order on purpose.
        h.step();
        if i == 200 {
            w.delete(24);
        }
    }
    settle(&mut h);
    act(&mut h, Action::Volume("vol-d".into()));
    act(&mut h, Action::Snapshot("s26".into()));
    act(&mut h, Action::Navigate(PathBuf::new()));
    assert_eq!(names(&mut h).len(), 8);
}

#[test]
fn late_answers_are_dropped() {
    let w = World::new();
    let mut h = w.open();
    let before = names(&mut h);
    let a = app(&mut h);
    // Answers to questions asked before the last change of folder, date or filter.
    let (dir, epoch, view) = (a.browse_gen - 1, a.tree_epoch.wrapping_sub(1), a.view_gen - 1);
    let old = || fsread::list_dir(&w.dir.path().join(r"24\Hợp đồng")).unwrap();
    a.on_msg(Msg::Dir { gen_: dir, result: Ok(("Hợp đồng".into(), old(), Vec::new())) });
    a.on_msg(Msg::Dir { gen_: dir, result: Err(ReadError::SnapshotGone) });
    a.on_msg(Msg::TreeDir { epoch, rel: PathBuf::new(), result: Ok(Vec::new()) });
    a.on_msg(Msg::TreeDir { epoch, rel: PathBuf::new(), result: Err(ReadError::SnapshotGone) });
    a.on_msg(Msg::View { gen_: view, view: Vec::new() });
    a.on_msg(Msg::Link { gen_: dir, from: "x".into(), result: Ok(Some("Hợp đồng".into())) });
    h.step();
    assert_eq!(names(&mut h), before);
    let a = app(&mut h);
    assert_eq!(a.snap_id.as_deref(), Some("s26"));
    assert_eq!(a.cwd, PathBuf::new());
    assert_eq!(a.tree.rows().len(), 4);

    let a = app(&mut h);
    a.act(Action::Navigate(r"Dự án\2026".into()));
    a.act(Action::Navigate("Hợp đồng".into()));
    settle(&mut h);
    assert_eq!(names(&mut h), ["Hợp đồng A.pdf", "Hợp đồng B.pdf"]);
}

#[test]
fn typing_filters_the_folder() {
    let w = World::new();
    let mut h = w.open();
    type_text(&mut h, "bao cao");
    assert_eq!(names(&mut h), ["Báo cáo tháng 12.docx"]);
    shot(&mut h, "filter");
    h.key_press(egui::Key::Escape);
    h.step();
    settle(&mut h);
    assert_eq!(names(&mut h).len(), 8);
}

#[test]
fn searching_the_whole_snapshot_and_changing_day() {
    let w = World::new();
    let mut h = w.open();
    app(&mut h).scope = Scope::Snapshot;
    type_text(&mut h, "báo cáo");
    assert_eq!(
        names(&mut h),
        ["Báo cáo quý 4.xlsx", "Báo cáo tháng 12.docx", "Báo cáo tiến độ.docx"]
    );
    shot(&mut h, "search");
    // The same search runs again on the other day.
    act(&mut h, Action::Snapshot("s24".into()));
    assert_eq!(names(&mut h), ["Báo cáo quý 4.xlsx", "Báo cáo tháng 12.docx"]);
    // Opening a containing folder leaves the results.
    act(&mut h, Action::Navigate(r"Kế toán\2025".into()));
    assert!(!app(&mut h).in_results);
    assert_eq!(names(&mut h), ["Báo cáo quý 4.xlsx"]);
}

#[test]
fn mouse_and_keyboard() {
    let w = World::new();
    let mut h = w.open();
    h.get_by_label("Ghi chú.txt").click();
    h.step();
    h.step();
    assert_eq!(app(&mut h).table.selected.len(), 1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    assert_eq!(app(&mut h).table.selected.len(), 8);
    h.key_press(egui::Key::Home);
    h.step();
    h.key_press(egui::Key::Enter);
    h.step();
    settle(&mut h);
    assert_eq!(app(&mut h).cwd, PathBuf::from("Dự án"));
    h.key_press(egui::Key::Backspace);
    h.step();
    settle(&mut h);
    assert_eq!(app(&mut h).cwd, PathBuf::new());
}

#[test]
fn export_job_from_the_window() {
    let w = World::new();
    let mut h = w.open();
    app(&mut h).table.click(0, false, false);
    app(&mut h).table.click(4, true, false);
    h.step();
    let Action::Export { items, keep_paths, zip } = app(&mut h).export_selection(true) else {
        panic!()
    };
    assert_eq!(items, [PathBuf::from("Dự án"), PathBuf::from("Bảng lương.xlsx")]);
    let out = w.dir.path().join("kết quả 26.zip");
    let req = Request {
        root: w.dir.path().join("26"),
        items,
        target: Target::Zip(out.clone()),
        conflict: Conflict::KeepBoth,
        keep_paths,
    };
    assert!(zip);
    act(&mut h, Action::StartJob(req));
    let r = app(&mut h).jobs[0].report.as_ref().unwrap();
    assert!(r.is_clean());
    assert_eq!(r.files, 4);
    assert!(out.exists());
    shot(&mut h, "export-done");
}

#[test]
fn not_administrator() {
    let w = World::new();
    *w.list.lock().unwrap() = Err(ListError::NeedsAdmin);
    let mut h = w.open();
    h.get_by_label("Cần quyền quản trị");
    shot(&mut h, "no-admin");
    // Trying again after the problem is gone works.
    *w.list.lock().unwrap() = Ok(vec![Volume {
        id: "v".into(),
        label: String::new(),
        mounts: vec!["C:\\".into()],
        snapshots: vec![w.snap(26)],
    }]);
    act(&mut h, Action::Refresh);
    assert_eq!(names(&mut h).len(), 8);
}

#[test]
fn odd_names_can_be_shown_and_exported() {
    use std::os::windows::ffi::OsStringExt;
    let w = World::new();
    let dir = fsread::verbatim(&w.dir.path().join(r"26\odd"));
    fs::create_dir(&dir).unwrap();
    let mut odd: Vec<std::ffi::OsString> = vec![
        std::ffi::OsString::from_wide(&[0xD800, 0x41]), // half of a surrogate pair
        "\u{F000}\u{10FFFD}\u{0301}".into(),            // characters no font has
        "ملف عربي \u{202E}txt.exe".into(),              // right-to-left override
        "dấu chấm cuối.".into(),                        // needs the \\?\ prefix
        "con".into(),
        "🙂👨‍👩‍👧.txt".into(),
        "x".repeat(255).into(),
    ];
    odd.sort();
    for n in &odd {
        fs::write(dir.join(n), b"1").unwrap();
    }
    // Real snapshots are read through a verbatim path, so this one is too.
    let root = fsread::verbatim(&w.dir.path().join("26"));
    w.list.lock().unwrap().as_mut().unwrap()[0].snapshots[0].root = root.clone();
    let mut h = w.open_full(Settings::default(), false);
    act(&mut h, Action::Navigate("odd".into()));
    assert_eq!(names(&mut h).len(), odd.len());
    app(&mut h).table.select_all();
    h.step();
    let Action::Export { items, .. } = app(&mut h).export_selection(true) else { panic!() };
    let out = w.dir.path().join("out");
    act(
        &mut h,
        Action::StartJob(Request {
            root,
            items,
            target: Target::Folder(out.clone()),
            conflict: Conflict::KeepBoth,
            keep_paths: false,
        }),
    );
    assert!(app(&mut h).jobs[0].report.as_ref().unwrap().is_clean());
    let mut got: Vec<_> =
        fs::read_dir(fsread::verbatim(&out)).unwrap().map(|e| e.unwrap().file_name()).collect();
    got.sort();
    assert_eq!(got, odd);
    // Plain cleanup cannot delete names like `con`.
    fs::remove_dir_all(fsread::verbatim(&out)).unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_panicking_task_does_not_close_the_program() {
    let w = World::new();
    let mut h = w.open();
    app(&mut h).task(|| panic!("test panic"));
    let end = Instant::now() + Duration::from_secs(5);
    while app(&mut h).notice.is_none() && Instant::now() < end {
        h.step();
    }
    assert_eq!(app(&mut h).notice.as_ref().unwrap().level, Level::Error);
    assert_eq!(names(&mut h).len(), 8);
}

#[test]
fn screens() {
    let w = World::new();
    let mut h = w.open();
    app(&mut h).table.click(3, false, false);
    act(&mut h, Action::ToggleTree("Dự án".into()));
    shot(&mut h, "main-light");
    act(&mut h, Action::Navigate(r"Dự án\2026".into()));
    act(&mut h, Action::Snapshot("s24".into()));
    app(&mut h).show_filters = true;
    app(&mut h).filter.min_size = "abc".into();
    act(&mut h, Action::FilterChanged);
    shot(&mut h, "filters-and-notice");

    let dark = Settings { theme: ThemeChoice::Dark, lang: Lang::En, ..Settings::default() };
    let mut h = w.open_with(dark);
    app(&mut h).table.click(3, false, false);
    app(&mut h).table.click(5, false, true);
    shot(&mut h, "main-dark-en");
    h.get_by_label("Date").click();
    for _ in 0..12 {
        h.step();
    }
    shot(&mut h, "snapshot-list");
    let mut h = w.open();
    let req = Request {
        root: w.dir.path().join("26"),
        items: vec!["Dự án".into()],
        target: Target::Folder(w.dir.path().join("26")),
        conflict: Conflict::KeepBoth,
        keep_paths: false,
    };
    app(&mut h).conflict = Some((req, 1));
    for _ in 0..12 {
        h.step();
    }
    shot(&mut h, "conflict");
    app(&mut h).conflict = None;
    act(&mut h, Action::Volume("vol-e".into()));
    shot(&mut h, "no-snapshots");
}

/// Run with: `cargo test --release --lib c8_ -- --ignored --nocapture`
#[test]
#[ignore = "timing, needs a release build"]
fn c8_hundred_thousand_files() {
    const N: usize = 100_000;
    let w = World::new();
    let big = w.dir.path().join(r"26\big");
    fs::create_dir_all(&big).unwrap();
    std::thread::scope(|s| {
        for t in 0..8 {
            let big = &big;
            s.spawn(move || {
                for i in (t..N).step_by(8) {
                    fs::write(big.join(format!("Báo cáo {i}.txt")), b"").unwrap();
                }
            });
        }
    });
    let mut h = w.open();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;

    // Load: how long until the rows show, and the worst frame meanwhile.
    let start = Instant::now();
    app(&mut h).act(Action::Navigate("big".into()));
    let mut worst = 0f64;
    while app(&mut h).table.view.len() < N {
        let f = Instant::now();
        h.step();
        worst = worst.max(ms(f));
        assert!(start.elapsed() < Duration::from_secs(60));
    }
    println!("load {N} files: {:.0} ms, worst frame {worst:.1} ms", ms(start));
    assert!(worst < 50.0);

    // Scroll: every frame shows other rows.
    let mut frames: Vec<f64> = (0..300)
        .map(|i| {
            app(&mut h).scroll_to = Some(i * 331 % N);
            let f = Instant::now();
            h.step();
            ms(f)
        })
        .collect();
    frames.sort_by(f64::total_cmp);
    println!("scroll: median {:.2} ms, 99% {:.2} ms", frames[150], frames[296]);
    assert!(frames[296] < 16.0);

    // Typing in the filter box.
    app(&mut h).filter.text = "999".into();
    let start = Instant::now();
    app(&mut h).act(Action::FilterChanged);
    let mut worst = 0f64;
    while app(&mut h).view_busy {
        let f = Instant::now();
        h.step();
        worst = worst.max(ms(f));
    }
    println!("filter: {:.0} ms, worst frame {worst:.1} ms", ms(start));
    assert_eq!(names(&mut h).len(), 280);
    assert!(worst < 16.0);
}

#[test]
fn an_idle_window_does_not_repaint() {
    let w = World::new();
    let mut h = w.open();
    for _ in 0..40 {
        h.step();
    }
    let delay = h.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    let causes = app(&mut h).ctx.repaint_causes();
    assert!(delay > Duration::from_secs(60), "{delay:?} {causes:?}");
}

/// The folder on screen is a junction on another day. Its target is the live drive.
#[test]
fn n1_live_files_are_never_shown_as_old_ones() {
    let w = World::new();
    let live = w.dir.path().join("live");
    fs::create_dir_all(live.join("2025")).unwrap();
    fs::write(live.join(r"2025\LIVE.txt"), "now").unwrap();
    let link = w.dir.path().join(r"25\Kế toán");
    fs::remove_dir_all(&link).unwrap();
    let o = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([&link, &live])
        .output()
        .unwrap();
    assert!(o.status.success());

    let mut h = w.open();
    act(&mut h, Action::Navigate(r"Kế toán\2025".into()));
    act(&mut h, Action::Snapshot("s25".into()));
    assert_eq!(app(&mut h).cwd, PathBuf::new());
    assert!(!names(&mut h).contains(&"LIVE.txt".to_owned()));
    assert!(app(&mut h).notice.is_some());
    // Searching below the same folder must not leave the snapshot either.
    act(&mut h, Action::Snapshot("s26".into()));
    app(&mut h).scope = Scope::Below;
    type_text(&mut h, "*");
    assert_eq!(names(&mut h).len(), 1);
    act(&mut h, Action::Snapshot("s25".into()));
    assert!(names(&mut h).is_empty(), "{:?}", names(&mut h));
    fs::remove_dir(link).unwrap();
}

#[test]
fn no_date_is_picked_after_a_snapshot_vanished() {
    let w = World::new();
    let mut h = w.open();
    act(&mut h, Action::Snapshot("s24".into()));
    w.delete(24);
    act(&mut h, Action::Refresh);
    assert!(app(&mut h).notice.is_some());
    app(&mut h).notice = None; // the user closes the message
    app(&mut h).refresh();
    settle(&mut h);
    assert_eq!(app(&mut h).snap_id, None);
}

#[test]
fn expanding_the_tree_of_a_vanished_snapshot_says_so() {
    let w = World::new();
    let mut h = w.open();
    act(&mut h, Action::Snapshot("s24".into()));
    w.delete(24);
    act(&mut h, Action::ToggleTree("Dự án".into()));
    let a = app(&mut h);
    assert_eq!(a.snap_id, None);
    assert_eq!(a.notice.as_ref().unwrap().level, Level::Warn);
}

#[test]
fn half_typed_regex_does_not_pass_for_a_result() {
    let w = World::new();
    let mut h = w.open();
    let a = app(&mut h);
    a.scope = Scope::Snapshot;
    a.filter.regex = true;
    a.filter.text = "a".into();
    a.start_search();
    a.filter.text = "[0-9".into();
    a.start_search();
    assert_eq!(a.search_outcome, Some(Outcome::Cancelled));
    assert!(a.filter_error.is_some());
    act(&mut h, Action::Snapshot("s25".into()));
    h.get_by_label("Bộ lọc chưa hợp lệ");
}

#[test]
fn closing_during_an_export_asks_first() {
    let w = World::new();
    let mut h = w.open();
    let progress = Arc::new(Progress::default());
    app(&mut h).jobs.push(Job {
        id: 99,
        target: Target::Zip("x.zip".into()),
        progress: progress.clone(),
        report: None,
        same_volume: false,
    });
    let sent = |h: &H, want: egui::ViewportCommand| {
        h.output().viewport_output[&egui::ViewportId::ROOT].commands.contains(&want)
    };
    let root = h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default();
    root.events.push(egui::ViewportEvent::Close);
    h.step();
    assert!(sent(&h, egui::ViewportCommand::CancelClose));
    h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT).unwrap().events.clear();
    for _ in 0..12 {
        h.step();
    }
    shot(&mut h, "closing");
    h.get_by_label("Huỷ và đóng").click();
    h.step();
    h.step();
    assert!(progress.cancel.load(Ordering::Relaxed));
    assert!(!sent(&h, egui::ViewportCommand::Close), "waits for the job to clean up");
    app(&mut h).on_msg(Msg::JobDone { id: 99, report: Report::default() });
    h.step();
    assert!(sent(&h, egui::ViewportCommand::Close));
}

/// The pictures in the README files. Only does something when `SHOTS` is set.
#[test]
fn readme_pictures() {
    if std::env::var_os("SHOTS").is_none() {
        return;
    }
    for (lang, l) in [(Lang::Vi, "vi"), (Lang::En, "en")] {
        for (theme, t) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
            let w = World::new();
            let mut h = w.open_with(Settings { lang, theme, ..Settings::default() });
            act(&mut h, Action::ToggleTree("Dự án".into()));
            let a = app(&mut h);
            a.table.click(4, false, false);
            a.table.click(6, false, true);
            let items = a.table.selection().map(Row::rel).collect();
            let req = Request {
                root: w.dir.path().join("26"),
                items,
                target: Target::Zip(w.dir.path().join("Bảng lương 2026-12-26 07h00.zip")),
                conflict: Conflict::KeepBoth,
                keep_paths: false,
            };
            act(&mut h, Action::StartJob(req));
            shot(&mut h, &format!("readme-main-{l}-{t}"));
            app(&mut h).jobs.clear();
            app(&mut h).scope = Scope::Snapshot;
            app(&mut h).show_filters = true;
            type_text(&mut h, "bao cao");
            shot(&mut h, &format!("readme-search-{l}-{t}"));
        }
    }
}
