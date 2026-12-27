//! The scan can be re-sorted, or a RAF can disappear under its DNG, between
//! two clicks. A row number must never identify a file for a write.

use super::*;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Selection {
    paths: HashSet<PathBuf>,
    anchor: Option<PathBuf>,
    pub focus: Option<PathBuf>,
}

impl Selection {
    pub fn contains(&self, path: &Path) -> bool {
        self.paths.contains(path)
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn replace(&mut self, old: &Path, new: &Path) {
        if self.paths.remove(old) {
            self.paths.insert(new.to_owned());
        }
        for slot in [&mut self.anchor, &mut self.focus] {
            if slot.as_deref() == Some(old) {
                *slot = Some(new.to_owned());
            }
        }
    }

    /// Removing a filter must never silently bring a hidden selection back.
    pub fn restrict(&mut self, visible: &[usize], folder: &Folder) {
        if self.paths.is_empty() {
            return;
        }
        let selected = visible.iter().map(|&i| &folder.entries[i].path).filter(|p| self.contains(p));
        if selected.clone().count() < self.len() {
            self.paths = selected.cloned().collect();
            if !self.anchor.as_ref().is_some_and(|p| self.contains(p)) {
                self.anchor = None;
            }
            if !self.focus.as_ref().is_some_and(|p| self.contains(p)) {
                self.focus = None;
            }
        }
    }

    pub fn select_all(&mut self, visible: &[usize], folder: &Folder) {
        self.paths = visible.iter().map(|&i| folder.entries[i].path.clone()).collect();
        self.anchor = visible.first().map(|&i| folder.entries[i].path.clone());
        self.focus = self.anchor.clone();
    }

    pub fn click(&mut self, visible: &[usize], folder: &Folder, pos: usize, toggle: bool, range: bool) {
        let Some(&index) = visible.get(pos) else { return };
        let path = &folder.entries[index].path;
        let from =
            self.anchor.as_ref().and_then(|a| visible.iter().position(|&i| folder.entries[i].path == *a));
        if !toggle {
            self.paths.clear();
        }
        if let Some(start) = from.filter(|_| range) {
            for &i in &visible[start.min(pos)..=start.max(pos)] {
                self.paths.insert(folder.entries[i].path.clone());
            }
        } else {
            if !self.paths.remove(path) {
                self.paths.insert(path.clone());
            }
            self.anchor = Some(path.clone());
        }
        self.focus = Some(path.clone());
    }

    /// Stable export order, even when the selection was made backwards.
    pub fn indices(&self, visible: &[usize], folder: &Folder) -> Vec<usize> {
        visible.iter().copied().filter(|&i| self.contains(&folder.entries[i].path)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roll() -> Folder {
        let entries = ["a", "b", "c", "d"].map(|name| browser::Entry {
            path: name.into(),
            original: None,
            name: name.into(),
            size: 1,
            modified: SystemTime::UNIX_EPOCH,
            thumb: None,
            meta: None,
            texture: None,
            state: ThumbState::Pending,
            ask: 0,
        });
        Folder { path: "roll".into(), entries: entries.into(), generation: 1, asks: 0, subdirs: vec![] }
    }

    #[test]
    fn conversion_moves_focus_and_range_anchor_without_selecting_twice() {
        let mut f = roll();
        let mut s = Selection::default();
        let order = [0, 1, 2, 3];
        s.click(&order, &f, 1, false, false);
        f.entries[1].path = "b.dng".into();
        s.replace(Path::new("b"), Path::new("b.dng"));
        s.replace(Path::new("b"), Path::new("b.dng"));
        s.restrict(&order, &f);
        assert_eq!(s.focus.as_deref(), Some(Path::new("b.dng")));
        assert_eq!(s.indices(&order, &f), [1]);
        s.click(&order, &f, 3, false, true);
        assert_eq!(s.indices(&order, &f), [1, 2, 3]);
    }

    #[test]
    fn range_and_toggle_follow_the_displayed_order() {
        let f = roll();
        let order = [2, 3, 0, 1];
        let mut s = Selection::default();
        s.click(&order, &f, 2, false, false);
        s.click(&order, &f, 0, false, true);
        assert_eq!(s.indices(&order, &f), [2, 3, 0]);
        s.click(&order, &f, 1, true, false);
        assert_eq!(s.indices(&order, &f), [2, 0]);
        s.click(&order, &f, 3, false, false);
        assert_eq!(s.indices(&order, &f), [1]);
    }

    #[test]
    fn hidden_or_removed_files_are_never_batch_targets() {
        let mut f = roll();
        let mut s = Selection::default();
        s.select_all(&[0, 2, 3], &f);
        f.entries.remove(0);
        f.entries.reverse();
        s.restrict(&[0, 2], &f);
        assert_eq!(s.len(), 1);
        assert_eq!(s.indices(&[0, 1, 2], &f), [0]);
        assert!(s.contains(Path::new("d")));
    }
}
