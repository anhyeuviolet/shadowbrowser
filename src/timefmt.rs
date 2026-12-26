//! FILETIME helpers. Times are kept as raw FILETIME values (100 ns ticks since 1601, UTC)
//! because that is what NTFS returns, they sort cheaply, and they cannot fail to parse.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, TimeZone, Utc};

use crate::settings::Lang;

pub type FileTime = u64;

const EPOCH_DIFF: i64 = 116_444_736_000_000_000;
pub const TICKS_PER_SEC: u64 = 10_000_000;

pub fn to_utc(ft: FileTime) -> Option<DateTime<Utc>> {
    if ft == 0 {
        return None;
    }
    let ticks = i64::try_from(ft).ok()?.checked_sub(EPOCH_DIFF)?;
    DateTime::from_timestamp(
        ticks.div_euclid(TICKS_PER_SEC as i64),
        (ticks.rem_euclid(TICKS_PER_SEC as i64) * 100) as u32,
    )
}

pub fn from_utc(t: DateTime<Utc>) -> FileTime {
    let ticks = t
        .timestamp()
        .saturating_mul(TICKS_PER_SEC as i64)
        .saturating_add(i64::from(t.timestamp_subsec_nanos()) / 100)
        .saturating_add(EPOCH_DIFF);
    u64::try_from(ticks).unwrap_or(0)
}

pub fn to_local(ft: FileTime) -> Option<DateTime<Local>> {
    to_utc(ft).map(|t| t.with_timezone(&Local))
}

pub fn to_system_time(ft: FileTime) -> Option<SystemTime> {
    if ft == 0 {
        return None;
    }
    let ticks = i64::try_from(ft).ok()?.checked_sub(EPOCH_DIFF)?;
    let abs = ticks.unsigned_abs();
    let d = Duration::new(
        abs / TICKS_PER_SEC,
        ((abs % TICKS_PER_SEC) * 100) as u32,
    );
    if ticks >= 0 {
        UNIX_EPOCH.checked_add(d)
    } else {
        UNIX_EPOCH.checked_sub(d)
    }
}

pub fn format(ft: FileTime, lang: Lang) -> String {
    match to_local(ft) {
        Some(t) => match lang {
            Lang::Vi => t.format("%d/%m/%Y %H:%M").to_string(),
            Lang::En => t.format("%Y-%m-%d %H:%M").to_string(),
        },
        None => String::new(),
    }
}

pub fn format_day(ft: FileTime, lang: Lang) -> String {
    let Some(t) = to_local(ft) else {
        return String::new();
    };
    let wd = t.weekday().num_days_from_monday() as usize;
    match lang {
        Lang::Vi => {
            const D: [&str; 7] = [
                "Thứ Hai", "Thứ Ba", "Thứ Tư", "Thứ Năm", "Thứ Sáu", "Thứ Bảy", "Chủ Nhật",
            ];
            format!("{}, {}", D[wd], t.format("%d/%m/%Y"))
        }
        Lang::En => t.format("%A, %Y-%m-%d").to_string(),
    }
}

/// "3 hours ago" style text, relative to `now`.
pub fn relative(ft: FileTime, now: FileTime, lang: Lang) -> String {
    let secs = now.saturating_sub(ft) / TICKS_PER_SEC;
    let (n, vi, en) = match secs {
        0..=59 => {
            return match lang {
                Lang::Vi => "vừa xong".into(),
                Lang::En => "just now".into(),
            };
        }
        60..=3599 => (secs / 60, "phút", "min"),
        3600..=86_399 => (secs / 3600, "giờ", "h"),
        _ => (secs / 86_400, "ngày", "d"),
    };
    match lang {
        Lang::Vi => format!("{n} {vi} trước"),
        Lang::En => format!("{n} {en} ago"),
    }
}

pub fn now() -> FileTime {
    from_utc(Utc::now())
}

/// Parses a day typed by the user. Accepts `dd/mm/yyyy`, `dd-mm-yyyy`, `dd.mm.yyyy` and
/// `yyyy-mm-dd`. Returns the local midnight that starts the day, or the one that ends it.
pub fn parse_day(s: &str, end_of_day: bool) -> Option<FileTime> {
    let s = s.trim();
    let date = ["%d/%m/%Y", "%d-%m-%Y", "%d.%m.%Y", "%Y-%m-%d", "%Y/%m/%d"]
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(s, f).ok())
        // `%Y` also accepts "26" as the year 26; nobody means that.
        .filter(|d| d.year() >= 1601)?;
    let date = if end_of_day { date.succ_opt()? } else { date };
    let naive = date.and_time(NaiveTime::MIN);
    let local = Local
        .from_local_datetime(&naive)
        .earliest()
        // Midnight does not exist on some DST change days: use the next hour.
        .or_else(|| {
            Local
                .from_local_datetime(&(naive + chrono::Duration::hours(1)))
                .earliest()
        })?;
    Some(from_utc(local.with_timezone(&Utc)))
}

pub fn format_size(bytes: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i + 1 < U.len() {
        v /= 1024.0;
        i += 1;
    }
    if v < 10.0 {
        format!("{v:.2} {}", U[i])
    } else if v < 100.0 {
        format!("{v:.1} {}", U[i])
    } else {
        format!("{v:.0} {}", U[i])
    }
}

/// Parses "10", "10kb", "1.5 MB", "2g". A bare number is bytes.
pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().to_ascii_lowercase().replace(',', ".");
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let n: f64 = s[..split].parse().ok()?;
    let mult: f64 = match s[split..].trim() {
        "" | "b" => 1.0,
        "k" | "kb" => 1024.0,
        "m" | "mb" => 1024.0 * 1024.0,
        "g" | "gb" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" => 1024.0f64.powi(4),
        _ => return None,
    };
    Some((n * mult) as u64)
}

pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filetime_round_trip() {
        let t = Utc.with_ymd_and_hms(2026, 12, 26, 7, 0, 5).unwrap();
        let ft = from_utc(t);
        assert_eq!(to_utc(ft), Some(t));
        // Reference value: 1970-01-01 is 116444736000000000.
        assert_eq!(from_utc(DateTime::UNIX_EPOCH), 116_444_736_000_000_000);
        assert_eq!(to_system_time(116_444_736_000_000_000), Some(UNIX_EPOCH));
    }

    #[test]
    fn odd_times_never_panic() {
        for ft in [0, 1, u64::MAX, i64::MAX as u64, 5_000_000_000] {
            let _ = format(ft, Lang::Vi);
            let _ = format_day(ft, Lang::En);
            let _ = to_system_time(ft);
            let _ = relative(ft, now(), Lang::Vi);
        }
    }

    #[test]
    fn day_parsing() {
        let a = parse_day("26/12/2026", false).unwrap();
        assert_eq!(parse_day("2026-12-26", false), Some(a));
        let b = parse_day("26/12/2026", true).unwrap();
        assert_eq!(Some(b), parse_day("27/12/2026", false));
        assert_eq!(parse_day("31/02/2026", false), None);
        assert_eq!(parse_day("26/12/26", false), None);
        assert_eq!(parse_day("", false), None);
    }

    #[test]
    fn sizes() {
        assert_eq!(parse_size("10"), Some(10));
        assert_eq!(parse_size("1.5 MB"), Some(1_572_864));
        assert_eq!(parse_size("1,5mb"), Some(1_572_864));
        assert_eq!(parse_size("2g"), Some(2 << 30));
        assert_eq!(parse_size("abc"), None);
        assert_eq!(parse_size("5 xx"), None);
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1536), "1.50 KB");
        assert_eq!(group_digits(1_234_567), "1.234.567");
        assert_eq!(group_digits(12), "12");
    }
}
