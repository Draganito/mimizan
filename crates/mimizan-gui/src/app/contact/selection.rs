//! The scan can be re-sorted, or a RAF can disappear under its DNG, between
//! two clicks. A row number must never identify a file for a write.

use super::*;
use sheet_index::Match;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Selection {
    paths: HashSet<PathBuf>,
    // Remember the user's intent, but don't count, highlight or act on it
    // until the current listing confirms the match.
    pending: HashSet<PathBuf>,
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

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn has_selection(&self) -> bool {
        !self.paths.is_empty() || !self.pending.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn replace(&mut self, old: &Path, new: &Path) {
        for paths in [&mut self.paths, &mut self.pending] {
            if paths.remove(old) {
                paths.insert(new.to_owned());
            }
        }
        for slot in [&mut self.anchor, &mut self.focus] {
            if slot.as_deref() == Some(old) {
                *slot = Some(new.to_owned());
            }
        }
    }

    pub fn restrict(&mut self, index: &SheetIndex) {
        self.reconcile(|path| index.matching(path));
    }

    /// Discard definite misses immediately, even during a partial scan.
    /// Otherwise removing a filter could silently restore hidden targets.
    fn reconcile(&mut self, matching: impl Fn(&Path) -> Match) {
        self.paths.retain(|path| match matching(path) {
            Match::Yes => true,
            Match::No => false,
            Match::Pending => {
                self.pending.insert(path.clone());
                false
            }
        });
        self.pending.retain(|path| match matching(path) {
            Match::Pending => true,
            Match::No => false,
            Match::Yes => {
                self.paths.insert(path.clone());
                false
            }
        });
        for slot in [&mut self.anchor, &mut self.focus] {
            if slot.as_ref().is_some_and(|path| matching(path) == Match::No) {
                *slot = None;
            }
        }
    }

    pub fn select_all(&mut self, visible: &[usize], folder: &Folder) {
        self.pending.clear();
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
            self.pending.clear();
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
        s.reconcile(|_| Match::Pending);
        f.entries[1].path = "b.dng".into();
        s.replace(Path::new("b"), Path::new("b.dng"));
        s.replace(Path::new("b"), Path::new("b.dng"));
        let mut index = SheetIndex::default();
        index.update(&f, &egui::Context::default(), &Filter::default());
        s.restrict(&index);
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
    fn partial_results_restore_focus_and_anchor_but_only_matches_are_targets() {
        let f = roll();
        let order = [0, 1, 2, 3];
        let mut s = Selection::default();
        s.click(&order, &f, 1, false, false);
        s.click(&order, &f, 3, false, true);
        s.reconcile(|_| Match::Pending);
        assert!(s.has_selection());
        assert_eq!(s.len(), 0);
        assert_eq!(s.pending_len(), 3);
        assert!(s.indices(&order, &f).is_empty());
        s.reconcile(|p| if p == Path::new("c") { Match::Yes } else { Match::Pending });
        assert_eq!(s.len(), 1);
        assert_eq!(s.pending_len(), 2);
        assert_eq!(s.indices(&order, &f), [2]);
        assert_eq!(s.focus.as_deref(), Some(Path::new("d")));
        s.reconcile(|_| Match::Yes);
        assert_eq!(s.pending_len(), 0);
        assert_eq!(s.indices(&order, &f), [1, 2, 3]);
        s.click(&order, &f, 0, false, true);
        assert_eq!(s.indices(&order, &f), [0, 1]);
    }

    #[test]
    fn replacing_or_clearing_during_scan_cancels_pending_selection() {
        let f = roll();
        let order = [0, 1, 2, 3];
        let partial = || {
            let mut s = Selection::default();
            s.select_all(&order, &f);
            s.reconcile(|p| if p == Path::new("c") { Match::Yes } else { Match::Pending });
            s
        };
        let mut s = partial();
        s.select_all(&[2], &f);
        s.reconcile(|_| Match::Yes);
        assert_eq!(s.indices(&order, &f), [2]);
        let mut s = partial();
        s.click(&[2], &f, 0, false, false);
        s.reconcile(|_| Match::Yes);
        assert_eq!(s.indices(&order, &f), [2]);
        let mut s = partial();
        s.clear();
        assert!(!s.has_selection());
    }

    #[test]
    fn hidden_or_removed_files_are_never_batch_targets() {
        let mut f = roll();
        let ctx = egui::Context::default();
        let mut sheet = Sheet::default();
        sheet.new_listing(&f, None);
        sheet.selection.select_all(&[0, 2, 3], &f);
        f.entries.remove(0);
        f.entries.reverse();
        f.generation += 1;
        sheet.new_listing(&f, None);
        sheet.filter.query = "d".into();
        let start = std::time::Instant::now();
        loop {
            let order = sheet.order(&f, &ctx);
            assert_eq!(sheet.selection.indices(&order, &f), [0]);
            if !sheet.index.scanning() {
                break;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(10));
            std::thread::yield_now();
        }
        sheet.filter = Filter::default();
        let order = sheet.order(&f, &ctx);
        assert!(sheet.selection.focus.is_none() && sheet.selection.anchor.is_none());
        assert_eq!(sheet.selection.len(), 1);
        assert_eq!(sheet.selection.indices(&order, &f), [0]);
        assert!(sheet.selection.contains(Path::new("d")));
    }
}
