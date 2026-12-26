//! Matching rules shared by the in-folder filter and the recursive search.

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::fsread::Entry;
use crate::timefmt::{self, FileTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Any,
    Files,
    Folders,
}

/// What the user typed. Everything is text so that half-typed input stays editable.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FilterSpec {
    pub text: String,
    pub regex: bool,
    pub kind: Kind,
    /// Extensions separated by spaces, commas or semicolons: `docx; xlsx`.
    pub exts: String,
    pub min_size: String,
    pub max_size: String,
    pub from_day: String,
    pub to_day: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Text,
    MinSize,
    MaxSize,
    FromDay,
    ToDay,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterError {
    pub field: Field,
    pub detail: String,
}

#[derive(Debug, Clone)]
enum TextRule {
    Any,
    /// Every term must appear. Compared with accents when the flag is set.
    Terms { terms: Vec<String>, accents: bool },
    Pattern { re: Regex, accents: bool },
    Regex(Regex),
}

#[derive(Debug, Clone)]
pub struct Matcher {
    text: TextRule,
    kind: Kind,
    exts: Vec<String>,
    min_size: Option<u64>,
    max_size: Option<u64>,
    from: Option<FileTime>,
    to: Option<FileTime>,
}

impl FilterSpec {
    pub fn is_empty(&self) -> bool {
        *self == Self { regex: self.regex, ..Self::default() }
    }

    /// Number of criteria set apart from the search text.
    pub fn extra_count(&self) -> usize {
        usize::from(self.kind != Kind::Any)
            + [&self.exts, &self.min_size, &self.max_size, &self.from_day, &self.to_day]
                .iter()
                .filter(|s| !s.trim().is_empty())
                .count()
    }

    pub fn compile(&self) -> Result<Matcher, FilterError> {
        let err = |field, detail: &str| FilterError { field, detail: detail.to_owned() };
        let text = self.text.trim();
        let rule = if text.is_empty() {
            TextRule::Any
        } else if self.regex {
            let re = regex::RegexBuilder::new(text)
                .case_insensitive(true)
                .size_limit(1 << 22)
                .build()
                .map_err(|e| err(Field::Text, &e.to_string()))?;
            TextRule::Regex(re)
        } else {
            let accents = has_accents(text);
            let folded = fold(text, accents);
            if text.contains(['*', '?']) {
                TextRule::Pattern { re: wildcard(&folded), accents }
            } else {
                TextRule::Terms {
                    terms: folded.split_whitespace().map(str::to_owned).collect(),
                    accents,
                }
            }
        };
        let size = |s: &str, f| match s.trim() {
            "" => Ok(None),
            s => timefmt::parse_size(s).map(Some).ok_or_else(|| err(f, s)),
        };
        let day = |s: &str, end, f| match s.trim() {
            "" => Ok(None),
            s => timefmt::parse_day(s, end).map(Some).ok_or_else(|| err(f, s)),
        };
        Ok(Matcher {
            text: rule,
            kind: self.kind,
            exts: self
                .exts
                .split([' ', ',', ';'])
                .map(|e| e.trim().trim_start_matches(['*', '.']).to_lowercase())
                .filter(|e| !e.is_empty())
                .collect(),
            min_size: size(&self.min_size, Field::MinSize)?,
            max_size: size(&self.max_size, Field::MaxSize)?,
            from: day(&self.from_day, false, Field::FromDay)?,
            to: day(&self.to_day, true, Field::ToDay)?,
        })
    }
}

impl Matcher {
    pub fn matches(&self, e: &Entry) -> bool {
        match self.kind {
            Kind::Any => {}
            Kind::Files if e.is_dir => return false,
            Kind::Folders if !e.is_dir => return false,
            _ => {}
        }
        // Extension and size only make sense for files.
        let files_only =
            !self.exts.is_empty() || self.min_size.is_some() || self.max_size.is_some();
        if files_only && e.is_dir {
            return false;
        }
        if !self.exts.is_empty() && !self.exts.iter().any(|x| **x == *e.ext) {
            return false;
        }
        if self.min_size.is_some_and(|m| e.size < m) || self.max_size.is_some_and(|m| e.size > m) {
            return false;
        }
        if self.from.is_some_and(|t| e.modified < t) || self.to.is_some_and(|t| e.modified >= t) {
            return false;
        }
        match &self.text {
            TextRule::Any => true,
            TextRule::Regex(re) => re.is_match(&e.label),
            TextRule::Pattern { re, accents } => with_folded(e, *accents, |n| re.is_match(n)),
            TextRule::Terms { terms, accents } => {
                with_folded(e, *accents, |n| terms.iter().all(|t| n.contains(t.as_str())))
            }
        }
    }
}

fn with_folded(e: &Entry, accents: bool, f: impl FnOnce(&str) -> bool) -> bool {
    if accents && !e.label.is_ascii() {
        f(&fold(&e.label, true))
    } else {
        f(&e.key)
    }
}

/// `*` and `?` match against the whole name, as in Explorer and `dir`.
fn wildcard(folded: &str) -> Regex {
    let mut p = String::from("(?s)^");
    for c in folded.chars() {
        match c {
            '*' => p.push_str(".*"),
            '?' => p.push('.'),
            c => p.push_str(&regex::escape(c.encode_utf8(&mut [0; 4]))),
        }
    }
    p.push('$');
    Regex::new(&p).unwrap_or_else(|_| Regex::new("$^").expect("constant pattern"))
}

fn is_mark(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

fn has_accents(s: &str) -> bool {
    s.nfd().any(is_mark) || s.contains(['đ', 'Đ'])
}

/// Lower-cases and normalises. Without `accents`, "Báo cáo" becomes "bao cao", so typing
/// plain letters finds accented names. Typing an accent makes the search exact.
pub fn fold(s: &str, accents: bool) -> String {
    let lower = s.to_lowercase();
    if lower.is_ascii() {
        return lower;
    }
    if accents {
        lower.nfc().collect()
    } else {
        lower
            .nfd()
            .filter(|c| !is_mark(*c))
            .map(|c| if c == 'đ' { 'd' } else { c })
            .nfc()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, size: u64, modified: FileTime, dir: bool) -> Entry {
        let key = fold(name, false);
        let ext = if dir { "" } else { key.rsplit_once('.').map_or("", |x| x.1) };
        Entry {
            name: name.into(),
            label: name.into(),
            ext: ext.into(),
            key: key.clone().into(),
            is_dir: dir,
            is_link: false,
            attributes: 0,
            size,
            modified,
            created: 0,
            accessed: 0,
        }
    }

    fn text(t: &str, name: &str) -> bool {
        FilterSpec { text: t.into(), ..Default::default() }
            .compile()
            .unwrap()
            .matches(&entry(name, 1, 1, false))
    }

    #[test]
    fn accents() {
        assert!(text("bao cao", "Báo cáo tháng 12.docx"));
        assert!(text("BÁO", "Báo cáo.docx"));
        assert!(!text("báo", "Bao cao.docx"));
        assert!(text("duong", "Đường.txt"));
        assert!(text("đường", "ĐƯỜNG.txt"));
        // Decomposed (macOS style) names match composed input.
        assert!(text("báo", "Ba\u{301}o.txt"));
        assert!(text("報告", "月次報告.xlsx"));
        // Japanese voicing marks are not accents.
        assert!(!text("か", "が.txt"));
    }

    #[test]
    fn terms_and_wildcards() {
        assert!(text("2026 bao", "Báo cáo 2026.docx"));
        assert!(!text("2025 bao", "Báo cáo 2026.docx"));
        assert!(text("*.docx", "a.docx"));
        assert!(!text("*.doc", "a.docx"));
        assert!(text("a?c*", "abcd"));
        assert!(!text("a?c", "abcd"));
        assert!(text("(1)", "copy (1).txt"));
        assert!(text("*[x]*", "a[x]b"));
    }

    #[test]
    fn regex_mode() {
        let mut f = FilterSpec { text: r"^inv-\d{3}\.pdf$".into(), regex: true, ..Default::default() };
        let m = f.compile().unwrap();
        assert!(m.matches(&entry("INV-123.pdf", 1, 1, false)));
        assert!(!m.matches(&entry("inv-12.pdf", 1, 1, false)));
        f.text = "(".into();
        assert_eq!(f.compile().unwrap_err().field, Field::Text);
    }

    #[test]
    fn criteria() {
        let day = timefmt::parse_day("26/12/2026", false).unwrap();
        let hour = 3600 * timefmt::TICKS_PER_SEC;
        let f = FilterSpec {
            exts: ".docx; *.xlsx".into(),
            min_size: "1kb".into(),
            max_size: "2kb".into(),
            from_day: "26/12/2026".into(),
            to_day: "26/12/2026".into(),
            ..Default::default()
        };
        assert_eq!(f.extra_count(), 5);
        let m = f.compile().unwrap();
        assert!(m.matches(&entry("a.docx", 1024, day, false)));
        assert!(m.matches(&entry("a.XLSX", 2048, day + 23 * hour, false)));
        assert!(!m.matches(&entry("a.xls", 1024, day, false)));
        assert!(!m.matches(&entry("a.docx", 1023, day, false)));
        assert!(!m.matches(&entry("a.docx", 2049, day, false)));
        assert!(!m.matches(&entry("a.docx", 1024, day - 1, false)));
        assert!(!m.matches(&entry("a.docx", 1024, day + 24 * hour, false)));
        assert!(!m.matches(&entry("a.docx", 1024, day, true)));

        let bad = FilterSpec { min_size: "x".into(), ..Default::default() };
        assert_eq!(bad.compile().unwrap_err().field, Field::MinSize);
        let bad = FilterSpec { to_day: "99/99/2026".into(), ..Default::default() };
        assert_eq!(bad.compile().unwrap_err().field, Field::ToDay);
        assert!(FilterSpec { regex: true, ..Default::default() }.is_empty());
    }
}
