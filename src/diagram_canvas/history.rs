//! Undo and redo as snapshots of whatever state the view edits.

/// How many steps are kept (DRAW-006).
const LIMIT: usize = 200;

/// The undo and redo stacks of states of type `T`.
pub struct History<T> {
    undo: Vec<T>,
    redo: Vec<T>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        History { undo: Vec::new(), redo: Vec::new() }
    }
}

impl<T> History<T> {
    /// Remember `state` (the one before a change) as an undo step. The oldest step beyond 200 is
    /// dropped, and what could be redone is gone.
    pub fn snapshot(&mut self, state: T) {
        self.undo.push(state);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Take the last step back out when `current` is still what it remembered: nothing was done after all.
    pub fn forget_if_unchanged(&mut self, current: &T)
    where
        T: PartialEq,
    {
        if self.undo.last() == Some(current) {
            self.undo.pop();
        }
    }

    /// What the last step remembered.
    pub fn last(&self) -> Option<&T> {
        self.undo.last()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Put the last undo step into `current`, keeping what was there for redo. False when there is none.
    pub fn undo(&mut self, current: &mut T) -> bool {
        match self.undo.pop() {
            Some(prev) => {
                self.redo.push(std::mem::replace(current, prev));
                true
            }
            None => false,
        }
    }

    /// Put the last undone state back into `current`, keeping what was there for undo. False when there is none.
    pub fn redo(&mut self, current: &mut T) -> bool {
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(std::mem::replace(current, next));
                true
            }
            None => false,
        }
    }

    /// How many undo steps are kept.
    #[cfg(test)]
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }
}
