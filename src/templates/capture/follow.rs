//! The moves of files that Shale made while a capture was on its way (TPL-098, #1405). The capture window is taken out of the app
//! while it is drawn, so a move cannot edit it: it is recorded here, and the window applies the moves it has not seen, in order,
//! to its target and to the note of its way back.

use crate::vault::moved_path;
use std::path::{Path, PathBuf};

/// A file or folder that moved from `from` to `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
    pub is_dir: bool,
}

impl Move {
    /// Where `p` is after this move; none when it did not move (a path below a moved folder moves with it).
    pub fn of(&self, p: &Path) -> Option<PathBuf> {
        moved_path(p, &self.from, &self.to, self.is_dir)
    }
}

/// The moves since a capture was asked, and the vault it was asked in. Records nothing while no capture is on its way.
#[derive(Default)]
pub struct Follow {
    root: Option<PathBuf>,
    log: Vec<Move>,
}

impl Follow {
    /// A capture is asked in the vault at `root`: the record starts empty.
    pub fn begin(&mut self, root: PathBuf) {
        self.root = Some(root);
        self.log.clear();
    }

    /// Is the capture on its way asked in the vault at `root`? A capture never goes into another vault than the one it was asked in.
    pub fn is_for(&self, root: &Path) -> bool {
        self.root.as_deref() == Some(root)
    }

    /// The questions are answered and the target is looked up now: earlier moves are no concern of the window.
    pub fn restart(&mut self) {
        self.log.clear();
    }

    /// The capture is over (or its vault is gone).
    pub fn end(&mut self) {
        *self = Follow::default();
    }

    /// Shale moved `from` to `to`.
    pub fn record(&mut self, from: &Path, to: &Path, is_dir: bool) {
        if self.root.is_some() {
            self.log.push(Move { from: from.to_path_buf(), to: to.to_path_buf(), is_dir });
        }
    }

    /// The moves, in the order they were made.
    pub fn moves(&self) -> &[Move] {
        &self.log
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: TPL-098
    #[test]
    fn tpl_098_a_move_is_recorded_only_while_a_capture_is_on_its_way_and_a_new_one_starts_empty() {
        let mut f = Follow::default();
        f.record(Path::new("a.md"), Path::new("b.md"), false);
        assert!(f.moves().is_empty(), "no capture, no record");
        f.begin(PathBuf::from("vault"));
        f.record(Path::new("a.md"), Path::new("b.md"), false);
        assert_eq!(f.moves().len(), 1);
        f.begin(PathBuf::from("vault"));
        assert!(f.moves().is_empty(), "a new capture starts empty");
        assert!(f.is_for(Path::new("vault")) && !f.is_for(Path::new("other")));
        f.end();
        assert!(!f.is_for(Path::new("vault")));
    }

    // spec: TPL-098
    #[test]
    fn tpl_098_a_move_takes_a_path_below_a_moved_folder_along_but_not_below_a_moved_file() {
        let dir = Move { from: PathBuf::from("Projects"), to: PathBuf::from("Work"), is_dir: true };
        assert_eq!(dir.of(&Path::new("Projects").join("Tasks.md")), Some(Path::new("Work").join("Tasks.md")));
        assert_eq!(dir.of(Path::new("Other.md")), None);
        let file = Move { from: PathBuf::from("Tasks.md"), to: PathBuf::from("Done.md"), is_dir: false };
        assert_eq!(file.of(Path::new("Tasks.md")), Some(PathBuf::from("Done.md")));
        assert_eq!(file.of(&Path::new("Tasks.md").join("x")), None);
    }
}
