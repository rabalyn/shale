//! The jump list of vim-lite (EDIT-303): the places a jump left, to go back to with Ctrl+O and forward again with Ctrl+I.

use super::motions::line_start;

/// The most places the list keeps.
pub const MAX_JUMPS: usize = 100;

/// Places as char indexes, oldest first, one per line. `at` is the place the cursor went back to with Ctrl+O, or the list's length
/// when it is not going back.
#[derive(Clone, Debug, Default)]
pub(super) struct Jumps {
    list: Vec<usize>,
    at: usize,
}

impl Jumps {
    /// A jump leaves `from`. A new jump after going back drops the places forward of it (Ctrl+I has nothing there any more).
    pub(super) fn record(&mut self, c: &[char], from: usize) {
        self.list.truncate(self.at);
        self.push(c, from);
    }

    /// Ctrl+O: the place before. Going back from the end first puts where the cursor is on the list, so Ctrl+I comes back to it.
    pub(super) fn back(&mut self, c: &[char], now: usize) -> Option<usize> {
        if self.at >= self.list.len() {
            if self.list.is_empty() {
                return None;
            }
            self.push(c, now);
            self.at = self.list.len() - 1;
        }
        self.at = self.at.checked_sub(1)?;
        self.list.get(self.at).copied()
    }

    /// Ctrl+I: the place after.
    pub(super) fn forward(&mut self) -> Option<usize> {
        let next = self.at + 1;
        (next < self.list.len()).then(|| {
            self.at = next;
            self.list[next]
        })
    }

    /// The text moved under the places (the front matter got longer): each place goes where its char went.
    pub(super) fn shift(&mut self, shift: &dyn Fn(usize) -> usize) {
        for p in &mut self.list {
            *p = shift(*p);
        }
    }

    pub(super) fn clear(&mut self) {
        *self = Jumps::default();
    }

    /// A place of the line replaces the older one of the same line.
    fn push(&mut self, c: &[char], pos: usize) {
        let line = line_start(c, pos);
        self.list.retain(|&p| line_start(c, p) != line);
        self.list.push(pos);
        if self.list.len() > MAX_JUMPS {
            self.list.remove(0);
        }
        self.at = self.list.len();
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.list.len()
    }
}
