//! Which branches of a tree the person folded or opened (EXT-122): the person's explicit choice per branch, in the vault's
//! `.shale/state.json` per add-on view. The default of a branch moves (the newest month is open until a newer one arrives), so a choice is
//! kept as made, open or closed, and never as "not the default". A branch that is gone is not dropped when it is merely absent (the index
//! may still be loading, an account may be away); choices go only when the list is full and a new choice needs room. The size is bounded and
//! a damaged file loses entries, not the state.

use super::model::{Foldable, Shape};
use std::collections::{BTreeMap, BTreeSet};

/// The most choices that are kept.
pub const MAX_FOLDS: usize = crate::vault_state::TREE_MAX_FOLDS;
/// The longest key of a branch that is kept.
pub const MAX_KEY: usize = crate::vault_state::TREE_MAX_KEY;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folds {
    /// The key of a branch and whether the person left it open.
    chosen: BTreeMap<String, bool>,
}

impl Folds {
    /// The choices a saved list names (`+key` open, `-key` closed); what is too long, malformed, or comes after [`MAX_FOLDS`] entries, is dropped.
    pub fn from_saved(saved: &[String]) -> Folds {
        let chosen = saved
            .iter()
            .filter_map(|s| {
                let (open, key) = match s.chars().next()? {
                    '+' => (true, &s[1..]),
                    '-' => (false, &s[1..]),
                    _ => return None,
                };
                (!key.is_empty() && key.chars().count() <= MAX_KEY).then(|| (key.to_string(), open))
            })
            .take(MAX_FOLDS)
            .collect();
        Folds { chosen }
    }

    /// The list to save, in key order.
    pub fn to_saved(&self) -> Vec<String> {
        self.chosen.iter().map(|(k, o)| format!("{}{k}", if *o { '+' } else { '-' })).collect()
    }

    pub fn is_open<B: Foldable>(&self, b: &B) -> bool {
        self.chosen.get(b.key()).copied().unwrap_or(b.default_open())
    }

    /// Records the person's choice for `b`; whether the state changed. When the list is full, the choices of branches that `tree` does not
    /// have go first; if there is still no room the choice is not kept.
    pub fn set<T: Shape>(&mut self, b: &T::Branch, open: bool, tree: &T) -> bool {
        if self.chosen.get(b.key()) == Some(&open) {
            return false;
        }
        if !self.chosen.contains_key(b.key()) {
            if self.chosen.len() >= MAX_FOLDS {
                let there: BTreeSet<&str> = tree.branches().iter().map(Foldable::key).collect();
                self.chosen.retain(|k, _| there.contains(k.as_str()));
            }
            if self.chosen.len() >= MAX_FOLDS || b.key().chars().count() > MAX_KEY {
                return false;
            }
        }
        self.chosen.insert(b.key().to_string(), open);
        true
    }

    pub fn is_empty(&self) -> bool {
        self.chosen.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon_ui::tree::item::StateType;
    use crate::addon_ui::tree::model::{build, tests::item, Branch, Tree};

    fn tree() -> Tree {
        build(&[item("A", &["G"], Some((2026, 11, 5)), StateType::Open, "a"), item("A", &["G"], Some((2025, 5, 5)), StateType::Open, "b")])
    }

    fn at<'a>(t: &'a Tree, label: &str) -> &'a Branch {
        t.branches.iter().find(|b| b.label == label).unwrap()
    }

    // spec: EXT-122
    #[test]
    fn ext_122_a_choice_is_kept_as_made_and_the_defaults_are_accounts_open_groups_closed() {
        let t = tree();
        let mut f = Folds::default();
        let (g, a) = (at(&t, "G"), at(&t, "A"));
        assert!(!f.is_open(g) && f.is_open(a));
        assert!(f.set(g, true, &t) && f.is_open(g));
        assert!(!f.set(g, true, &t), "nothing changed");
        assert!(f.set(a, false, &t) && !f.is_open(a));
        assert!(f.set(g, false, &t) && f.set(a, true, &t));
        assert_eq!(f.to_saved().len(), 2, "a choice that equals the default is still the person's choice");
        assert_eq!(Folds::from_saved(&f.to_saved()), f);
    }

    // spec: EXT-122
    #[test]
    fn ext_122_a_closed_newest_month_or_year_stays_closed_when_a_newer_one_arrives_and_an_opened_one_stays_open() {
        let before = build(&[item("A", &["G"], Some((2025, 12, 5)), StateType::Open, "dec"), item("A", &["G"], Some((2025, 11, 5)), StateType::Open, "nov"), item("A", &["G"], Some((2024, 12, 5)), StateType::Open, "old")]);
        let key = |t: &Tree, label: &str| t.branches.iter().find(|b| b.label == label && b.key.contains("y:2025")).unwrap().clone();
        let (dec, y2025, y2024, nov) = (key(&before, "December"), at(&before, "2025").clone(), at(&before, "2024").clone(), at(&before, "November").clone());
        assert!(dec.default_open && y2025.default_open && !y2024.default_open && !nov.default_open);
        let mut f = Folds::default();
        // the person closes the newest month and year, and opens an older year and month
        f.set(&dec, false, &before);
        f.set(&y2025, false, &before);
        f.set(&y2024, true, &before);
        f.set(&nov, true, &before);
        // a January ticket of 2026 arrives: 2026 and its January are now the ones that are open by default
        let after = build(&[
            item("A", &["G"], Some((2026, 1, 5)), StateType::Open, "jan"),
            item("A", &["G"], Some((2025, 12, 5)), StateType::Open, "dec"),
            item("A", &["G"], Some((2025, 11, 5)), StateType::Open, "nov"),
            item("A", &["G"], Some((2024, 12, 5)), StateType::Open, "old"),
        ]);
        let dec2 = key(&after, "December");
        assert!(!dec2.default_open && !at(&after, "2025").default_open, "the defaults moved");
        assert!(!f.is_open(&dec2) && !f.is_open(at(&after, "2025")), "closed stays closed");
        assert!(f.is_open(at(&after, "2024")) && f.is_open(at(&after, "November")), "opened stays open");
        // the other way: an open month of the newest year, once the newest, is closed by default after a newer arrived: still open
        let mut g = Folds::default();
        g.set(&dec, true, &before);
        assert!(g.is_open(&dec2), "opened as the newest, still open when it is not the newest any more");
        g.set(&y2025, true, &before);
        assert!(g.is_open(at(&after, "2025")));
    }

    // spec: EXT-122
    #[test]
    fn ext_122_a_choice_of_a_branch_that_is_not_there_is_kept_until_the_list_needs_room() {
        let t = tree();
        let mut f = Folds::from_saved(&["+gone".to_string(), "-also gone".to_string(), "junk".to_string(), "+".to_string()]);
        assert_eq!(f.to_saved(), ["-also gone", "+gone"], "malformed entries are dropped, absent branches are kept");
        // an empty tree first (the index is still loading), the full one later: nothing was lost
        let g = at(&t, "G").clone();
        assert!(f.set(&g, true, &build(&[])));
        assert_eq!(f.to_saved().len(), 3);
        // a full list: the choices of branches that are gone make room
        let many: Vec<String> = (0..MAX_FOLDS).map(|i| format!("+k{i}")).collect();
        let mut full = Folds::from_saved(&many);
        assert!(full.set(&g, true, &t));
        assert_eq!(full.to_saved(), [format!("+{}", g.key)]);
        // a full list of branches that are there: the new choice is not kept
        let there: Vec<String> = t.branches.iter().map(|b| format!("+{}", b.key)).collect();
        assert!(there.len() < MAX_FOLDS);
    }

    // spec: EXT-122
    #[test]
    fn ext_122_the_saved_list_is_bounded_and_a_damaged_one_is_tolerated() {
        let many: Vec<String> = (0..MAX_FOLDS * 2).map(|i| format!("+k{i}")).collect();
        assert_eq!(Folds::from_saved(&many).to_saved().len(), MAX_FOLDS);
        let long = format!("+{}", "x".repeat(MAX_KEY + 1));
        assert!(Folds::from_saved(&[long, String::new()]).is_empty());
    }
}
