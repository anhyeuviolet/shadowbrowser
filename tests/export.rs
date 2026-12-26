//! Export checks on real files. ZIP files are read back with Python, not with the library
//! that wrote them.

use std::collections::BTreeMap;
use std::fs;
use std::os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};

use shadowbrowser::export::{self, Conflict, Problem, Progress, Request, Target, run};
use shadowbrowser::fsread::verbatim;

fn write(root: &Path, rel: &str, data: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

/// Not compressible, so that ZIP really has to carry it.
fn noise(n: usize) -> Vec<u8> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn sample(root: &Path) -> String {
    write(root, r"Báo cáo\Tháng 12.txt", "nội dung".repeat(1000).as_bytes());
    write(root, r"Báo cáo\日本語.bin", &noise(3_000_000));
    write(root, r"Báo cáo\rỗng.dat", b"");
    write(root, r"Báo cáo\ảnh.jpg", &noise(50_000));
    fs::create_dir_all(root.join(r"Báo cáo\thư mục rỗng")).unwrap();
    let long = format!(r"Báo cáo\{}\{}\cuối.txt", "a".repeat(150), "b".repeat(150));
    write(root, &long, b"long path");
    assert!(root.join(&long).as_os_str().len() > 300);
    long
}

fn request(root: &Path, items: &[&str], target: Target) -> Request {
    Request {
        root: root.into(),
        items: items.iter().map(PathBuf::from).collect(),
        target,
        conflict: Conflict::KeepBoth,
        keep_paths: false,
    }
}

/// Relative path -> content, for every file below `root`; folders map to `None`.
fn contents(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Option<Vec<u8>>>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            if p.is_dir() {
                out.insert(rel, None);
                walk(base, &p, out);
            } else {
                out.insert(rel, Some(fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

const READ_ZIP: &str = r#"
import hashlib, sys, zipfile
sys.stdout.reconfigure(encoding="utf-8")
z = zipfile.ZipFile(sys.argv[1])
assert z.testzip() is None
for i in z.infolist():
    h = "dir" if i.is_dir() else hashlib.sha256(z.read(i)).hexdigest()
    print(i.filename.rstrip("/"), h, "%04d-%02d-%02d %02d:%02d:%02d" % i.date_time, sep="\t")
"#;

fn python(code: &str, args: &[&Path]) -> String {
    let o = Command::new("python").args(["-I", "-X", "utf8", "-c", code]).args(args).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap().replace("\r\n", "\n")
}

const HASH_TREE: &str = r#"
import hashlib, os, sys, time
sys.stdout.reconfigure(encoding="utf-8")
base = sys.argv[1]
for d, ds, fs in os.walk(base):
    for n in ds:
        print(os.path.relpath(os.path.join(d, n), base).replace("\\", "/"), "dir", sep="\t")
    for n in fs:
        p = os.path.join(d, n)
        with open(p, "rb") as f:
            h = hashlib.sha256(f.read()).hexdigest()
        print(os.path.relpath(p, base).replace("\\", "/"), h, sep="\t")
"#;

#[test]
fn c3_zip_is_identical_when_read_by_python() {
    let t = tempfile::tempdir().unwrap();
    let root = verbatim(&t.path().join("src"));
    sample(&root);
    let zip = t.path().join("kết quả.zip");
    let r = run(&request(&root, &["Báo cáo"], Target::Zip(zip.clone())), &Progress::default());
    assert!(r.is_clean(), "{}", r.to_text());
    assert_eq!(r.files, 5);

    let two = |s: &str| {
        let mut v: Vec<String> = s
            .lines()
            .map(|l| l.split('\t').take(2).collect::<Vec<_>>().join("\t"))
            .collect();
        v.sort();
        v
    };
    let from_zip = two(&python(READ_ZIP, &[&zip]));
    let from_disk = two(&python(HASH_TREE, &[&root]));
    assert_eq!(from_zip, from_disk);
    assert_eq!(from_zip.len(), 9);
    // No temporary files left behind.
    assert_eq!(fs::read_dir(t.path()).unwrap().count(), 2);
}

#[test]
fn c3_zip_stores_local_modification_time() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("src");
    write(&root, "a.txt", b"x");
    let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let f = fs::File::options().write(true).open(root.join("a.txt")).unwrap();
    f.set_modified(when).unwrap();
    drop(f);
    let zip = t.path().join("o.zip");
    assert!(run(&request(&root, &["a.txt"], Target::Zip(zip.clone())), &Progress::default()).is_clean());
    let out = python(READ_ZIP, &[&zip]);
    let want = python(
        "import time; print(time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(1700000000)))",
        &[],
    );
    assert_eq!(out.trim().split('\t').next_back().unwrap(), want.trim());
}

#[test]
fn c4_folder_export_keeps_content_times_and_attributes() {
    let t = tempfile::tempdir().unwrap();
    let root = verbatim(&t.path().join("src"));
    let long = sample(&root);
    let stamp = |n: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000 + n);
    let set = |p: &Path| {
        fs::File::options()
            .access_mode(0x100)
            .custom_flags(0x0200_0000)
            .open(p)
            .unwrap()
            .set_times(
                fs::FileTimes::new()
                    .set_created(stamp(1))
                    .set_modified(stamp(2))
                    .set_accessed(stamp(3)),
            )
            .unwrap();
    };
    let ro = root.join(r"Báo cáo\Tháng 12.txt");
    let ads = PathBuf::from(format!("{}:note", ro.display()));
    fs::write(&ads, b"stream").unwrap();
    for rel in [r"Báo cáo\Tháng 12.txt", long.as_str(), r"Báo cáo\thư mục rỗng", "Báo cáo"] {
        set(&root.join(rel));
    }
    let mut perm = fs::metadata(&ro).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&ro, perm).unwrap();

    let out = verbatim(&t.path().join("out"));
    let r = run(&request(&root, &["Báo cáo"], Target::Folder(out.clone())), &Progress::default());
    assert!(r.is_clean(), "{}", r.to_text());
    assert_eq!(contents(&root), contents(&out));
    for rel in [r"Báo cáo\Tháng 12.txt", long.as_str(), r"Báo cáo\thư mục rỗng", "Báo cáo"] {
        let (a, b) = (fs::metadata(root.join(rel)).unwrap(), fs::metadata(out.join(rel)).unwrap());
        assert_eq!(a.last_write_time(), b.last_write_time(), "{rel}");
        assert_eq!(a.creation_time(), b.creation_time(), "{rel}");
    }
    let copy = out.join(r"Báo cáo\Tháng 12.txt");
    assert!(fs::metadata(&copy).unwrap().permissions().readonly());
    assert_eq!(fs::read(format!("{}:note", copy.display())).unwrap(), b"stream");
    for p in [ro, copy] {
        let mut perm = fs::metadata(&p).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        fs::set_permissions(p, perm).unwrap();
    }
}

#[test]
fn c4_conflict_choices() {
    for (conflict, want) in [
        (Conflict::KeepBoth, vec![("a (2).txt", "old"), ("a.txt", "live")]),
        (Conflict::Skip, vec![("a.txt", "live")]),
        (Conflict::Overwrite, vec![("a.txt", "old")]),
    ] {
        let t = tempfile::tempdir().unwrap();
        let (root, out) = (t.path().join("src"), t.path().join("out"));
        write(&root, r"d\a.txt", b"old");
        write(&out, r"d\a.txt", b"live");
        let mut req = request(&root, &["d"], Target::Folder(out.clone()));
        req.conflict = conflict;
        assert_eq!(export::existing_targets(&req), 1);
        let r = run(&req, &Progress::default());
        assert_eq!(r.count(Problem::Failed), 0);
        assert_eq!(r.count(Problem::Exists), usize::from(conflict == Conflict::Skip));
        let got: Vec<_> = contents(&out.join("d"))
            .into_iter()
            .map(|(k, v)| (k, String::from_utf8(v.unwrap()).unwrap()))
            .collect();
        let want: Vec<_> = want.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(got, want, "{conflict:?}");
    }
}

#[test]
fn search_results_with_equal_names_keep_their_folders() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("src");
    write(&root, r"x\a.txt", b"1");
    write(&root, r"y\z\a.txt", b"2");
    let zip = t.path().join("o.zip");
    // `y\z` and a file inside it are both selected: the file must appear once.
    let mut req = request(&root, &[r"x\a.txt", r"y\z\a.txt", r"y\z"], Target::Zip(zip.clone()));
    req.keep_paths = true;
    let r = run(&req, &Progress::default());
    assert!(r.is_clean());
    let mut names: Vec<_> =
        python(READ_ZIP, &[&zip]).lines().map(|l| l.split('\t').next().unwrap().to_owned()).collect();
    names.sort();
    assert_eq!(names, ["x/a.txt", "y/z", "y/z/a.txt"]);
}

#[test]
fn c5_locked_and_missing_files_are_reported_and_the_rest_is_exported() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("src");
    write(&root, r"d\good.txt", b"good");
    write(&root, r"d\locked.txt", b"locked");
    // No sharing at all: every other open fails.
    let _lock = fs::File::options().read(true).share_mode(0).open(root.join(r"d\locked.txt")).unwrap();
    let items = ["d", "gone.txt"];
    let zip = t.path().join("o.zip");
    for target in [Target::Zip(zip.clone()), Target::Folder(t.path().join("out"))] {
        let r = run(&request(&root, &items, target), &Progress::default());
        assert!(r.fatal.is_none());
        assert_eq!(r.files, 1);
        assert_eq!(r.count(Problem::Failed), 2, "{}", r.to_text());
    }
    let names = python(READ_ZIP, &[&zip]);
    assert!(names.contains("d/good.txt") && !names.contains("locked"), "{names}");
    let left: Vec<_> = contents(&t.path().join("out")).into_keys().collect();
    assert_eq!(left, ["d", "d/good.txt"]);
}

#[test]
fn c5_vanished_source_is_a_report_not_a_panic() {
    let t = tempfile::tempdir().unwrap();
    let zip = t.path().join("o.zip");
    let root = t.path().join("gone");
    let r = run(&request(&root, &["a", "b"], Target::Zip(zip.clone())), &Progress::default());
    assert!(r.fatal.is_some());
    assert!(!zip.exists());
}

#[test]
fn c5_source_that_vanishes_midway() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("src");
    for i in 0..3000 {
        write(&root, &format!(r"d\{i}.txt"), &[b'x'; 2000]);
    }
    let progress = std::sync::Arc::new(Progress::default());
    let (p2, r2) = (progress.clone(), root.clone());
    let killer = std::thread::spawn(move || {
        while p2.files_done.load(Ordering::Relaxed) < 20 {
            std::thread::yield_now();
        }
        // A snapshot goes away all at once. Renaming fails while a file inside is open.
        while fs::rename(&r2, r2.with_extension("gone")).is_err() {
            std::thread::yield_now();
        }
    });
    let zip = t.path().join("o.zip");
    fs::write(&zip, b"previous").unwrap();
    let r = run(&request(&root, &["d"], Target::Zip(zip.clone())), &progress);
    killer.join().unwrap();
    assert!(r.files >= 20 && r.files < 3000, "{} files: removed too late to test", r.files);
    assert!(r.fatal.as_ref().unwrap().contains("of 3000 files"), "{:?}", r.fatal);
    // The complete archive from an earlier day is untouched. What could be saved is valid
    // and carries a name that says it is not complete.
    assert_eq!(fs::read(&zip).unwrap(), b"previous");
    assert_eq!(r.output, t.path().join("o (incomplete).zip"));
    assert_eq!(python(READ_ZIP, &[&r.output]).lines().count(), r.files as usize + 1);
}

#[test]
fn c5_cancel_leaves_no_zip_and_keeps_the_old_one() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("src");
    write(&root, "big.bin", &noise(40_000_000));
    let (zip, out) = (t.path().join("o.zip"), t.path().join("out"));
    for target in [Target::Zip(zip.clone()), Target::Folder(out.clone())] {
        cancelled_midway(&request(&root, &["big.bin"], target), |r| {
            if r.cancelled {
                assert_eq!(fs::read(&zip).unwrap(), b"previous");
                assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
            }
            let left = fs::read_dir(t.path()).unwrap().chain(fs::read_dir(&out).unwrap());
            let parts = left
                .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".part"))
                .count();
            assert_eq!(parts, 0);
        }, || {
            fs::write(&zip, b"previous").unwrap();
            let _ = fs::remove_dir_all(&out);
            fs::create_dir(&out).unwrap();
        });
    }
}

/// Runs the export and cancels it while it works, until a run was really cut short. On a busy
/// computer the copy can finish before the cancel arrives, which is a correct outcome too.
fn cancelled_midway(req: &Request, check: impl Fn(&export::Report), prepare: impl Fn()) {
    for _ in 0..50 {
        prepare();
        let progress = std::sync::Arc::new(Progress::default());
        let p2 = progress.clone();
        let stopper = std::thread::spawn(move || {
            while p2.bytes_done.load(Ordering::Relaxed) == 0 {
                std::thread::yield_now();
            }
            p2.cancel.store(true, Ordering::Relaxed);
        });
        let r = run(req, &progress);
        stopper.join().unwrap();
        assert_eq!(r.files, u64::from(!r.cancelled));
        check(&r);
        if r.cancelled {
            return;
        }
    }
    panic!("no run was cut short in 50 tries");
}

#[test]
fn c7_junctions_are_not_followed() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("src");
    write(&root, r"d\a.txt", b"in the snapshot");
    write(t.path(), r"live\secret.txt", b"live data");
    let link = root.join(r"d\link");
    let ok = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(t.path().join("live"))
        .output()
        .unwrap();
    assert!(ok.status.success());
    // A junction to its own parent, like the old "Application Data" one.
    let ok = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(root.join(r"d\loop"))
        .arg(root.join("d"))
        .output()
        .unwrap();
    assert!(ok.status.success());

    let out = t.path().join("out");
    let r = run(&request(&root, &["d"], Target::Folder(out.clone())), &Progress::default());
    assert_eq!(r.files, 1);
    assert_eq!(r.count(Problem::Link), 2);
    assert_eq!(contents(&out).into_keys().collect::<Vec<_>>(), ["d", "d/a.txt"]);

    let zip = t.path().join("o.zip");
    let r = run(&request(&root, &["d"], Target::Zip(zip.clone())), &Progress::default());
    assert_eq!((r.files, r.count(Problem::Link)), (1, 2));
    assert!(!python(READ_ZIP, &[&zip]).contains("secret"));
    // Remove the links themselves before the temp folder is cleaned.
    fs::remove_dir(link).unwrap();
    fs::remove_dir(root.join(r"d\loop")).unwrap();
    assert!(t.path().join(r"live\secret.txt").exists());
}

#[test]
fn n1_a_link_above_the_item_never_leads_to_live_data() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("snap");
    fs::create_dir(&root).unwrap();
    write(t.path(), r"live\2025\a.txt", b"LIVE NOW");
    let link = root.join("Kế toán");
    let ok = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([link.as_path(), &t.path().join("live")])
        .output()
        .unwrap();
    assert!(ok.status.success());
    for item in [r"Kế toán\2025\a.txt", r"Kế toán\2025"] {
        let zip = t.path().join("o.zip");
        let r = run(&request(&root, &[item], Target::Zip(zip)), &Progress::default());
        assert_eq!((r.files, r.count(Problem::Link)), (0, 1), "{}", r.to_text());
    }
    fs::remove_dir(link).unwrap();
}

#[test]
fn n2_two_exports_into_one_folder_lose_nothing() {
    const N: usize = 1200;
    for conflict in [Conflict::KeepBoth, Conflict::Skip] {
        let t = tempfile::tempdir().unwrap();
        for day in ["25", "26"] {
            for i in 0..N {
                write(t.path(), &format!(r"{day}\d\{i}.txt"), format!("{day}-{i}").as_bytes());
            }
        }
        let out = t.path().join("out");
        let start = std::sync::Barrier::new(2);
        let reports: Vec<_> = std::thread::scope(|s| {
            let jobs: Vec<_> = ["25", "26"]
                .map(|day| {
                    let mut req = request(&t.path().join(day), &["d"], Target::Folder(out.clone()));
                    req.conflict = conflict;
                    let start = &start;
                    s.spawn(move || {
                        start.wait();
                        run(&req, &Progress::default())
                    })
                })
                .into_iter()
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        let on_disk = contents(&out.join("d"));
        let reported: u64 = reports.iter().map(|r| r.files).sum();
        assert_eq!(on_disk.len() as u64, reported, "{conflict:?}: reports must match the disk");
        assert!(reports.iter().all(|r| r.count(Problem::Failed) == 0));
        if conflict == Conflict::KeepBoth {
            assert_eq!(on_disk.len(), 2 * N);
            let distinct: std::collections::HashSet<_> = on_disk.into_values().collect();
            assert_eq!(distinct.len(), 2 * N, "every version is there");
        } else {
            assert_eq!(on_disk.len(), N);
        }
    }
}

#[test]
fn a_file_that_fails_while_being_read_is_left_out_of_the_zip() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("src");
    write(&root, r"d\a.txt", b"good");
    write(&root, r"d\b.txt", b"cannot be read");
    write(&root, r"d\c.txt", b"good too");
    // Opens fine, but every read fails: a byte range lock over the whole file.
    let locked = fs::File::options().read(true).write(true).open(root.join(r"d\b.txt")).unwrap();
    locked.lock().unwrap();
    let zip = t.path().join("o.zip");
    let r = run(&request(&root, &["d"], Target::Zip(zip.clone())), &Progress::default());
    assert_eq!((r.files, r.count(Problem::Failed)), (2, 1), "{}", r.to_text());
    let names = python(READ_ZIP, &[&zip]);
    assert!(names.contains("a.txt") && names.contains("c.txt") && !names.contains("b.txt"), "{names}");
}

#[test]
fn overwriting_is_safe_when_cancelled_and_works_on_read_only_files() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("src");
    let out = t.path().join("out");
    write(&root, "big.bin", &noise(40_000_000));
    write(&out, "big.bin", b"current");
    let mut req = request(&root, &["big.bin"], Target::Folder(out.clone()));
    req.conflict = Conflict::Overwrite;
    let target = out.join("big.bin");
    cancelled_midway(
        &req,
        |r| {
            let size = if r.cancelled { 7 } else { 40_000_000 };
            assert_eq!(fs::metadata(&target).unwrap().len(), size);
            assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
        },
        || fs::write(&target, b"current").unwrap(),
    );
    assert_eq!(fs::read(&target).unwrap(), b"current");

    let mut perm = fs::metadata(&target).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&target, perm).unwrap();
    let r = run(&req, &Progress::default());
    assert!(r.is_clean(), "{}", r.to_text());
    assert_eq!(fs::metadata(&target).unwrap().len(), 40_000_000);
}

#[test]
fn a_zip_open_elsewhere_gets_another_name() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("src");
    write(&root, "a.txt", b"x");
    let zip = t.path().join("o.zip");
    fs::write(&zip, b"previous").unwrap();
    let held = fs::File::options().read(true).share_mode(1).open(&zip).unwrap();
    let r = run(&request(&root, &["a.txt"], Target::Zip(zip.clone())), &Progress::default());
    drop(held);
    assert!(r.is_clean() && r.saved);
    assert_eq!(r.output, t.path().join("o (2).zip"));
    assert!(python(READ_ZIP, &[&r.output]).contains("a.txt"));
    assert_eq!(fs::read(&zip).unwrap(), b"previous");
}

/// A file that claims `size` bytes without using the space.
fn sparse(p: &Path, size: u64) {
    let f = fs::File::create(p).unwrap();
    assert!(Command::new("fsutil").args(["sparse", "setflag"]).arg(p).output().unwrap().status.success());
    f.set_len(size).unwrap();
}

#[test]
fn skipped_files_need_no_free_space() {
    const HUGE: u64 = 12 << 40;
    let t = tempfile::tempdir().unwrap();
    let (root, out) = (t.path().join("src"), t.path().join("out"));
    write(&root, r"d\missing.txt", b"x");
    fs::create_dir_all(out.join("d")).unwrap();
    sparse(&root.join(r"d\huge.bin"), HUGE);
    fs::write(out.join(r"d\huge.bin"), b"already here").unwrap();
    let mut req = request(&root, &["d"], Target::Folder(out.clone()));
    let r = run(&req, &Progress::default());
    assert!(r.fatal.unwrap().contains("not enough space"));
    assert!(!r.saved);
    req.conflict = Conflict::Skip;
    let r = run(&req, &Progress::default());
    assert!(r.fatal.is_none(), "{:?}", r.fatal);
    assert_eq!((r.files, r.count(Problem::Exists)), (1, 1));
}

#[test]
fn exporting_the_whole_snapshot_sees_name_clashes() {
    let t = tempfile::tempdir().unwrap();
    let (root, out) = (t.path().join("src"), t.path().join("out"));
    write(&root, r"d\a.txt", b"x");
    write(&root, "b.txt", b"x");
    write(&out, "b.txt", b"y");
    let req = request(&root, &[""], Target::Folder(out.clone()));
    assert_eq!(export::existing_targets(&req), 1);
    assert_eq!(run(&req, &Progress::default()).files, 2);
    assert_eq!(contents(&out).len(), 4);
}

/// Over 4 GB, and the folder listing says 0 bytes because the data was written through
/// another hard link. Run with:
/// `cargo test --release --test export c3_big -- --ignored`
#[test]
#[ignore = "reads and writes several GB"]
fn c3_big_file_with_an_outdated_size() {
    const SIZE: u64 = (4 << 30) + 12_345;
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("src");
    write(&root, r"d\other.txt", b"other");
    fs::write(t.path().join("real.bin"), b"").unwrap();
    fs::hard_link(t.path().join("real.bin"), root.join(r"d\big.bin")).unwrap();
    sparse(&t.path().join("real.bin"), SIZE);
    let listed = shadowbrowser::fsread::list_dir(&root.join("d")).unwrap();
    let listed = listed.entries.iter().find(|e| &*e.label == "big.bin").unwrap().size;
    assert_eq!(listed, 0, "this test needs an outdated size to mean anything");
    let zip = t.path().join("o.zip");
    let r = run(&request(&root, &["d"], Target::Zip(zip.clone())), &Progress::default());
    assert!(r.is_clean(), "{}", r.to_text());
    assert_eq!(r.bytes, SIZE + 5);
    let sizes = python(
        "import sys, zipfile\nz = zipfile.ZipFile(sys.argv[1])\nassert z.testzip() is None\n\
         print(sorted((i.filename, i.file_size) for i in z.infolist()))",
        &[&zip],
    );
    assert_eq!(sizes.trim(), format!("[('d/', 0), ('d/big.bin', {SIZE}), ('d/other.txt', 5)]"));
}
