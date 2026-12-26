//! A small log file, mostly for panics: `%LOCALAPPDATA%\ShadowBrowser\log.txt`.

use std::io::Write;
use std::path::PathBuf;

use crate::settings::data_dir;

const MAX_BYTES: u64 = 512 * 1024;

pub fn path() -> PathBuf {
    data_dir().join("log.txt")
}

pub fn write(msg: &str) {
    let p = path();
    let _ = std::fs::create_dir_all(data_dir());
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(&p, p.with_extension("old.txt"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "{now}  {msg}");
    }
}

/// Records every panic with its location. Background threads catch theirs and carry on.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!(
            "PANIC {info}\n{}",
            std::backtrace::Backtrace::force_capture()
        ));
        previous(info);
    }));
}
