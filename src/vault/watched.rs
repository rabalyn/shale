//! The window's index with a count of every time it could have changed (VAULT-072, #1429). A move off the window's thread changes a
//! copy of the index; the copy is taken over only when the count is what it was when the copy was made.
//!
//! Reading goes through `Deref`, which gives the value as it is. Every way to change it goes through `DerefMut`, which raises the
//! count: a new caller cannot forget to. Counting too much is harmless (the job tries once more), so no code may borrow it
//! mutably in every frame. The one exception is [`Watched::for_typing`].

use std::collections::BTreeSet;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Watched<T> {
    value: T,
    changes: u64,
    /// The notes whose buffer text went into the index since [`Watched::take_typed`] was last asked.
    typed: BTreeSet<PathBuf>,
}

impl<T> Watched<T> {
    pub fn new(value: T) -> Watched<T> {
        Watched { value, changes: 0, typed: BTreeSet::new() }
    }

    /// How many times the value could have changed, not counting typing. Compared for equality only.
    // the job of a move (VAULT-072) is its first user outside the tests
    #[cfg(test)]
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The value, to put the text of the buffer of `rel` into it and nothing else. It is not counted: whoever takes another copy
    /// over puts the buffers of these notes into it again.
    pub fn for_typing(&mut self, rel: &Path) -> &mut T {
        if !self.typed.contains(rel) {
            self.typed.insert(rel.to_path_buf());
        }
        &mut self.value
    }

    /// The value to change without counting it: the caller reads only, or calls [`Watched::count`] when it did change something.
    pub fn uncounted(&mut self) -> &mut T {
        &mut self.value
    }

    /// Count one change made through [`Watched::uncounted`].
    pub fn count(&mut self) {
        self.changes += 1;
    }

    /// The notes given to [`Watched::for_typing`] since the last call.
    #[cfg(test)]
    pub fn take_typed(&mut self) -> BTreeSet<PathBuf> {
        std::mem::take(&mut self.typed)
    }
}

impl<T> Deref for Watched<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Watched<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.changes += 1;
        &mut self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: VAULT-072
    #[test]
    fn vault_072_every_mutable_borrow_of_the_index_is_counted_except_the_one_for_typing() {
        let mut w = Watched::new(vec![1]);
        assert_eq!((w.len(), w.changes()), (1, 0), "reading counts nothing");
        w.for_typing(Path::new("A.md")).push(2);
        w.for_typing(Path::new("A.md")).push(3);
        assert_eq!(w.changes(), 0);
        assert_eq!(w.take_typed().into_iter().collect::<Vec<_>>(), [PathBuf::from("A.md")]);
        assert!(w.take_typed().is_empty());
        w.push(4);
        *w = Vec::new();
        assert_eq!(w.changes(), 2);
        w.uncounted().push(5);
        assert_eq!(w.changes(), 2);
        w.count();
        assert_eq!(w.changes(), 3);
    }
}
