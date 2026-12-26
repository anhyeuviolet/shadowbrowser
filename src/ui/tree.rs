//! State of the folder tree. Folders are read only when they become visible and expanded.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::fsread::{Entry, natural_cmp};

#[derive(Clone)]
pub struct Child {
    name: OsString,
    label: Box<str>,
    key: Box<str>,
}

#[derive(Default)]
pub struct Tree {
    nodes: HashMap<PathBuf, Vec<Child>>,
    /// Loaded from another snapshot: still shown, but read again when reached.
    stale: HashSet<PathBuf>,
    loading: HashSet<PathBuf>,
    expanded: HashSet<PathBuf>,
    flat: Vec<Flat>,
    dirty: bool,
}

#[derive(Clone)]
pub struct Flat {
    pub rel: PathBuf,
    pub label: Box<str>,
    pub depth: usize,
    /// False only when the folder is known to have no subfolders.
    pub can_expand: bool,
    pub expanded: bool,
}

impl Tree {
    pub fn reset(&mut self) {
        *self = Self { dirty: true, ..Self::default() };
        self.expanded.insert(PathBuf::new());
    }

    /// Call when another snapshot of the same volume is chosen. Expanded folders stay open.
    pub fn snapshot_changed(&mut self) {
        self.stale = self.nodes.keys().cloned().collect();
        self.loading.clear();
        self.dirty = true;
    }

    /// Picks and sorts the subfolders. Slow for huge folders, so call it in the background.
    pub fn prepare(entries: &[Arc<Entry>]) -> Vec<Child> {
        let mut kids: Vec<Child> = entries
            .iter()
            .filter(|e| e.is_dir && !e.is_link)
            .map(|e| Child { name: e.name.clone(), label: e.label.clone(), key: e.key.clone() })
            .collect();
        kids.sort_unstable_by(|a, b| {
            natural_cmp(&a.key, &b.key).then_with(|| natural_cmp(&a.label, &b.label))
        });
        kids
    }

    pub fn set_children(&mut self, rel: &Path, kids: Vec<Child>) {
        self.nodes.insert(rel.to_path_buf(), kids);
        self.stale.remove(rel);
        self.loading.remove(rel);
        self.dirty = true;
    }

    pub fn toggle(&mut self, rel: &Path) {
        if !self.expanded.remove(rel) {
            self.expanded.insert(rel.to_path_buf());
        }
        self.dirty = true;
    }

    /// Opens every ancestor of `rel` so that it is visible.
    pub fn reveal(&mut self, rel: &Path) {
        for a in rel.ancestors().skip(1) {
            self.dirty |= self.expanded.insert(a.to_path_buf());
        }
    }

    /// Rebuilds the visible rows when needed. Returns folders that must be read.
    pub fn update(&mut self, root_label: &str) -> Vec<PathBuf> {
        if !self.dirty {
            return Vec::new();
        }
        self.dirty = false;
        self.flat.clear();
        let mut wanted = Vec::new();
        let mut stack = vec![(PathBuf::new(), root_label.into(), 0usize)];
        while let Some((rel, label, depth)) = stack.pop() {
            let expanded = self.expanded.contains(&rel);
            let kids = self.nodes.get(&rel);
            if expanded
                && (kids.is_none() || self.stale.contains(&rel))
                && !self.loading.contains(&rel)
            {
                wanted.push(rel.clone());
            }
            if expanded && let Some(k) = kids {
                stack.extend(
                    k.iter().rev().map(|c| (rel.join(&c.name), c.label.clone(), depth + 1)),
                );
            }
            self.flat.push(Flat {
                can_expand: kids.is_none_or(|k| !k.is_empty()),
                rel,
                label,
                depth,
                expanded,
            });
        }
        self.loading.extend(wanted.iter().cloned());
        wanted
    }

    #[cfg(test)]
    pub fn is_loading(&self) -> bool {
        !self.loading.is_empty()
    }

    pub fn rows(&self) -> &[Flat] {
        &self.flat
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::table::tests::row;

    fn dirs(names: &[&str]) -> Vec<Arc<Entry>> {
        names.iter().map(|n| row(n, 0, true).entry).collect()
    }
    fn shown(t: &Tree) -> Vec<String> {
        t.rows().iter().map(|r| format!("{}{}", "-".repeat(r.depth), r.label)).collect()
    }

    #[test]
    fn loads_only_what_is_visible() {
        let mut t = Tree::default();
        t.reset();
        assert_eq!(t.update("C:"), [PathBuf::new()]);
        t.set_children(Path::new(""), Tree::prepare(&dirs(&["b", "a10", "a2"])));
        assert!(t.update("C:").is_empty(), "children are not read before they are opened");
        assert_eq!(shown(&t), ["C:", "-a2", "-a10", "-b"]);
        t.toggle(Path::new("b"));
        assert_eq!(t.update("C:"), [PathBuf::from("b")]);
        t.set_children(Path::new("b"), Tree::prepare(&dirs(&["x"])));
        t.update("C:");
        assert_eq!(shown(&t), ["C:", "-a2", "-a10", "-b", "--x"]);

        t.snapshot_changed();
        // Old rows stay visible while the new ones are read.
        assert_eq!(t.update("C:").len(), 2);
        assert_eq!(shown(&t).len(), 5);
        t.set_children(Path::new(""), Tree::prepare(&dirs(&["a2"])));
        t.update("C:");
        assert_eq!(shown(&t), ["C:", "-a2"]);
    }
}
