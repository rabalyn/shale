//! "Used in" (EDIT-152): where a formula SVG is embedded. [`Used`] is the list of its embeds in the order of the notes and of
//! their text, as the link index of the vault gives it ([`crate::vault::Vault::embeds_of`]); the builder shows its count
//! and the peek goes through it with Previous and Next. Everything here is pure.

use crate::vault::Embed;
use std::collections::HashSet;

/// The embeds of one formula SVG.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Used {
    pub embeds: Vec<Embed>,
}

impl Used {
    pub fn new(embeds: Vec<Embed>) -> Used {
        Used { embeds }
    }

    /// How many uses there are (several embeds in one note count each).
    pub fn count(&self) -> usize {
        self.embeds.len()
    }

    /// In how many different notes.
    pub fn notes(&self) -> usize {
        self.embeds.iter().map(|e| &e.rel).collect::<HashSet<_>>().len()
    }

    /// The line of the builder: "3 uses in 2 notes", or "Not used yet".
    pub fn label(&self) -> String {
        let (n, m) = (self.count(), self.notes());
        match n {
            0 => "Not used yet".to_string(),
            _ => format!("{n} {} in {m} {}", if n == 1 { "use" } else { "uses" }, if m == 1 { "note" } else { "notes" }),
        }
    }

    /// The use `delta` places after (or, negative, before) use `at`, wrapping around at both ends.
    pub fn step(&self, at: usize, delta: isize) -> usize {
        let n = self.count() as isize;
        if n == 0 {
            return 0;
        }
        (at as isize + delta).rem_euclid(n) as usize
    }

    /// The words in the frame of the peek: "Use 2 of 5" (`at` counts from 0).
    pub fn position(&self, at: usize) -> String {
        format!("Use {} of {}", at + 1, self.count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn embed(note: &str, line: usize) -> Embed {
        Embed { rel: PathBuf::from(note), line, col: 0, range: 0..1, text: String::new(), front: 0 }
    }

    // spec: EDIT-152
    #[test]
    fn edit_152_the_label_counts_every_embed_and_every_note() {
        assert_eq!(Used::default().label(), "Not used yet");
        assert_eq!(Used::new(vec![embed("A.md", 1)]).label(), "1 use in 1 note");
        assert_eq!(Used::new(vec![embed("A.md", 1), embed("A.md", 4)]).label(), "2 uses in 1 note", "several in one note count each");
        assert_eq!(Used::new(vec![embed("A.md", 1), embed("A.md", 4), embed("B.md", 0)]).label(), "3 uses in 2 notes");
    }

    // spec: EDIT-152
    #[test]
    fn edit_152_stepping_wraps_in_both_directions_and_the_position_counts_from_one() {
        let u = Used::new((0..5).map(|i| embed("A.md", i)).collect());
        assert_eq!(u.step(0, 1), 1);
        assert_eq!(u.step(4, 1), 0, "Next wraps to the first");
        assert_eq!(u.step(0, -1), 4, "Previous wraps to the last");
        assert_eq!(u.position(1), "Use 2 of 5");
        assert_eq!(Used::default().step(0, 1), 0, "no use: nowhere to go");
    }
}
