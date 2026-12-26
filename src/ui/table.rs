//! Rows, sorting and selection. No drawing here.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::filter::Matcher;
use crate::fsread::{Entry, natural_cmp};

#[derive(Debug, Clone)]
pub struct Row {
    pub entry: Arc<Entry>,
    /// Containing folder, relative to the snapshot root.
    pub dir: Arc<Path>,
}

impl Row {
    pub fn rel(&self) -> PathBuf {
        self.dir.join(&self.entry.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Location,
    Modified,
    Type,
    Size,
    Created,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub ascending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self { column: Column::Name, ascending: true }
    }
}

/// Indices of the rows to show, in order. Pure, so it can run on any thread.
pub fn compute_view(
    rows: &[Row],
    matcher: Option<&Matcher>,
    show_hidden: bool,
    sort: Sort,
) -> Vec<u32> {
    let mut v: Vec<u32> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            (show_hidden || !r.entry.is_hidden()) && matcher.is_none_or(|m| m.matches(&r.entry))
        })
        .map(|(i, _)| i as u32)
        .collect();
    v.sort_unstable_by(|a, b| {
        let (x, y) = (&rows[*a as usize], &rows[*b as usize]);
        compare(x, y, sort).then(a.cmp(b))
    });
    v
}

fn compare(x: &Row, y: &Row, sort: Sort) -> Ordering {
    let (a, b) = (&*x.entry, &*y.entry);
    // Folders stay on top in both directions, as in Explorer's default grouping.
    let by_name = || natural_cmp(&a.key, &b.key).then_with(|| natural_cmp(&a.label, &b.label));
    let main = match sort.column {
        Column::Name => by_name(),
        Column::Location => x.dir.cmp(&y.dir),
        Column::Modified => a.modified.cmp(&b.modified),
        Column::Type => a.ext.cmp(&b.ext),
        Column::Size => a.size.cmp(&b.size),
        Column::Created => a.created.cmp(&b.created),
    };
    let main = if sort.ascending { main } else { main.reverse() };
    b.is_dir.cmp(&a.is_dir).then(main).then_with(by_name)
}

#[derive(Default)]
pub struct Table {
    pub rows: Arc<Vec<Row>>,
    pub view: Vec<u32>,
    pub sort: Sort,
    pub selected: HashSet<u32>,
    /// Row where a Shift selection starts, and the row that has the keyboard.
    anchor: Option<u32>,
    pub cursor: Option<u32>,
}

impl Table {
    pub fn clear(&mut self) {
        let rows = std::mem::take(&mut self.rows);
        if rows.len() > 10_000 {
            // Freeing that many rows takes longer than a frame.
            std::thread::spawn(move || drop(rows));
        }
        self.view.clear();
        self.clear_selection();
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.cursor = None;
    }

    /// Rows that the filter hides are also deselected: an export must never contain
    /// something the user cannot see.
    pub fn set_view(&mut self, view: Vec<u32>) {
        if !self.selected.is_empty() {
            let visible: HashSet<u32> = view.iter().copied().collect();
            self.selected.retain(|i| visible.contains(i));
            self.anchor = self.anchor.filter(|i| visible.contains(i));
            self.cursor = self.cursor.filter(|i| visible.contains(i));
        }
        self.view = view;
    }

    pub fn row(&self, pos: usize) -> Option<(u32, &Row)> {
        let i = *self.view.get(pos)?;
        self.rows.get(i as usize).map(|r| (i, r))
    }

    fn pos_of(&self, row: Option<u32>) -> Option<usize> {
        let r = row?;
        self.view.iter().position(|i| *i == r)
    }

    pub fn click(&mut self, pos: usize, ctrl: bool, shift: bool) {
        let Some(&row) = self.view.get(pos) else { return };
        if shift {
            let from = self.pos_of(self.anchor).unwrap_or(pos);
            if !ctrl {
                self.selected.clear();
            }
            let range = from.min(pos)..=from.max(pos);
            self.selected.extend(&self.view[range]);
            self.anchor.get_or_insert(row);
        } else if ctrl {
            if !self.selected.remove(&row) {
                self.selected.insert(row);
            }
            self.anchor = Some(row);
        } else {
            self.selected.clear();
            self.selected.insert(row);
            self.anchor = Some(row);
        }
        self.cursor = Some(row);
    }

    /// A right click keeps a multi-selection when it lands inside it.
    pub fn right_click(&mut self, pos: usize) {
        if let Some(row) = self.view.get(pos)
            && !self.selected.contains(row)
        {
            self.click(pos, false, false);
        }
    }

    pub fn select_all(&mut self) {
        self.selected = self.view.iter().copied().collect();
    }

    /// Moves the keyboard row. Returns the new position, to scroll to it.
    pub fn move_cursor(&mut self, delta: isize, extend: bool) -> Option<usize> {
        let last = self.view.len().checked_sub(1)?;
        let pos = match self.pos_of(self.cursor) {
            Some(p) => p.saturating_add_signed(delta).min(last),
            None if delta < 0 => last,
            None => 0,
        };
        self.click(pos, false, extend);
        Some(pos)
    }

    /// Selected rows in the order shown on screen.
    pub fn selection(&self) -> impl Iterator<Item = &Row> {
        self.view
            .iter()
            .filter(|i| self.selected.contains(i))
            .filter_map(|i| self.rows.get(*i as usize))
    }

    pub fn selected_bytes(&self) -> u64 {
        self.selected
            .iter()
            .filter_map(|i| self.rows.get(*i as usize))
            .map(|r| r.entry.size)
            .sum()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn row(name: &str, size: u64, dir: bool) -> Row {
        let key = crate::filter::fold(name, false);
        let ext = if dir { "" } else { key.rsplit_once('.').map_or("", |x| x.1) };
        Row {
            entry: Arc::new(Entry {
                name: name.into(),
                label: name.into(),
                ext: ext.into(),
                key: key.clone().into(),
                is_dir: dir,
                is_link: false,
                attributes: 0,
                size,
                modified: size,
                created: 0,
                accessed: 0,
            }),
            dir: Path::new("").into(),
        }
    }

    fn names(t: &Table) -> Vec<&str> {
        t.view.iter().map(|i| &*t.rows[*i as usize].entry.label).collect()
    }

    fn table() -> Table {
        let mut t = Table {
            rows: Arc::new(vec![
                row("b10.txt", 5, false),
                row("Ánh.txt", 9, false),
                row("b2.txt", 7, false),
                row("zeta", 0, true),
                row("Alpha", 0, true),
            ]),
            ..Default::default()
        };
        t.set_view(compute_view(&t.rows, None, true, t.sort));
        t
    }

    #[test]
    fn sorting() {
        let mut t = table();
        // Vietnamese letters sort next to their plain forms, numbers by value.
        assert_eq!(names(&t), ["Alpha", "zeta", "Ánh.txt", "b2.txt", "b10.txt"]);
        t.sort = Sort { column: Column::Size, ascending: false };
        t.set_view(compute_view(&t.rows, None, true, t.sort));
        assert_eq!(names(&t), ["Alpha", "zeta", "Ánh.txt", "b2.txt", "b10.txt"]);
        t.sort.ascending = true;
        t.set_view(compute_view(&t.rows, None, true, t.sort));
        assert_eq!(names(&t), ["Alpha", "zeta", "b10.txt", "b2.txt", "Ánh.txt"]);
    }

    #[test]
    fn selection_rules() {
        let mut t = table();
        t.click(1, false, false);
        t.click(3, false, true);
        assert_eq!(t.selected.len(), 3);
        t.click(3, true, false);
        assert_eq!(t.selected.len(), 2);
        t.right_click(1);
        assert_eq!(t.selected.len(), 2, "right click inside keeps the selection");
        t.right_click(4);
        assert_eq!(t.selected.len(), 1);
        t.select_all();
        assert_eq!(t.selection().count(), 5);

        let m = crate::filter::FilterSpec { text: "b".into(), ..Default::default() };
        let v = compute_view(&t.rows, Some(&m.compile().unwrap()), true, t.sort);
        t.set_view(v);
        assert_eq!(t.selection().count(), 2, "hidden rows are deselected");
    }

    #[test]
    fn keyboard() {
        let mut t = table();
        assert_eq!(t.move_cursor(1, false), Some(0));
        assert_eq!(t.move_cursor(2, true), Some(2));
        assert_eq!(t.selected.len(), 3);
        assert_eq!(t.move_cursor(isize::MAX, false), Some(4));
        assert_eq!(t.move_cursor(isize::MIN, false), Some(0));
        t.clear();
        assert_eq!(t.move_cursor(1, false), None);
    }
}
