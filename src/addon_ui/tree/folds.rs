//! Which branches of a tree the person folded or opened (EXT-122): only what differs from the default is kept, in the vault's
//! `.shale/state.json` per add-on view. A branch that is gone is dropped, the size is bounded and a damaged file loses entries, not the state.

use super::model::{Branch, Tree};
use std::collections::BTreeSet;

/// The most branches that are kept as different from the default.
pub const MAX_FOLDS: usize = 2000;
/// The longest key of a branch that is kept.
pub const MAX_KEY: usize = 512;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folds {
    /// The keys of the branches that are not as they are by default.
    toggled: BTreeSet<String>,
}

impl Folds {
    /// The folds a saved list names; what is too long, and what comes after [`MAX_FOLDS`] entries, is dropped.
    pub fn from_saved(saved: &[String]) -> Folds {
        Folds { toggled: saved.iter().filter(|k| !k.is_empty() && k.chars().count() <= MAX_KEY).take(MAX_FOLDS).cloned().collect() }
    }

    /// The list to save, in key order.
    pub fn to_saved(&self) -> Vec<String> {
        self.toggled.iter().cloned().collect()
    }

    pub fn is_open(&self, b: &Branch) -> bool {
        b.default_open != self.toggled.contains(&b.key)
    }

    /// Open or close `b`; whether anything changed.
    pub fn set(&mut self, b: &Branch, open: bool) -> bool {
        if self.is_open(b) == open {
            return false;
        }
        if self.toggled.contains(&b.key) {
            return self.toggled.remove(&b.key);
        }
        if self.toggled.len() >= MAX_FOLDS || b.key.chars().count() > MAX_KEY {
            return false;
        }
        self.toggled.insert(b.key.clone())
    }

    /// Forget the branches that `tree` does not have; whether anything was dropped.
    pub fn prune(&mut self, tree: &Tree) -> bool {
        let there: BTreeSet<&String> = tree.branches.iter().map(|b| &b.key).collect();
        let before = self.toggled.len();
        self.toggled.retain(|k| there.contains(k));
        self.toggled.len() != before
    }

    pub fn is_empty(&self) -> bool {
        self.toggled.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon_ui::tree::item::StateType;
    use crate::addon_ui::tree::model::{build, tests::item};

    fn tree() -> Tree {
        build(&[item("A", &["G"], Some((2026, 11, 5)), StateType::Open, "a"), item("A", &["G"], Some((2025, 5, 5)), StateType::Open, "b")])
    }

    fn at<'a>(t: &'a Tree, label: &str) -> &'a Branch {
        t.branches.iter().find(|b| b.label == label).unwrap()
    }

    // spec: EXT-122
    #[test]
    fn ext_122_only_what_differs_from_the_default_is_kept_and_a_branch_that_is_gone_is_dropped() {
        let t = tree();
        let mut f = Folds::default();
        let (g, a) = (at(&t, "G"), at(&t, "A"));
        assert!(!f.is_open(g) && f.is_open(a), "accounts open, groups closed");
        assert!(f.set(g, true) && f.is_open(g));
        assert!(!f.set(g, true), "nothing changed");
        assert!(f.set(a, false) && !f.is_open(a));
        assert_eq!(f.to_saved().len(), 2);
        assert!(f.set(g, false) && f.set(a, true));
        assert!(f.is_empty(), "back to the default: nothing is kept");
        // entries of branches that no longer exist go
        let mut f = Folds::from_saved(&[g.key.clone(), "gone".to_string()]);
        assert!(f.prune(&t) && f.to_saved() == [g.key.clone()]);
        assert!(!f.prune(&t));
    }

    // spec: EXT-122
    #[test]
    fn ext_122_the_saved_list_is_bounded_and_a_damaged_one_is_tolerated() {
        let many: Vec<String> = (0..MAX_FOLDS * 2).map(|i| format!("k{i}")).collect();
        assert_eq!(Folds::from_saved(&many).to_saved().len(), MAX_FOLDS);
        let long = "x".repeat(MAX_KEY + 1);
        assert!(Folds::from_saved(&[long, String::new()]).is_empty());
        let t = tree();
        let mut full = Folds::from_saved(&many);
        assert!(!full.set(at(&t, "G"), true), "no new entry past the bound");
    }
}
