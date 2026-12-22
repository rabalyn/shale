//! The visible rows of a tree, and the keyboard moves on them (EXT-122). Both are plain functions of the tree and of which branches are
//! open, so a test needs no window.

use super::model::{Child, Shape};

/// One visible row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vis {
    pub node: Child,
    pub depth: u16,
    /// The row of the branch this one is below.
    pub parent: Option<usize>,
}

/// The rows in view, top to bottom: every account, and below an open branch its children. `open` says whether a branch (by its place in
/// [`Shape::branches`]) is open.
pub fn flatten<T: Shape>(tree: &T, open: &dyn Fn(usize) -> bool) -> Vec<Vis> {
    let mut rows = Vec::new();
    // (child, depth, row of its parent), in reverse so that popping gives the first child first
    let mut stack: Vec<(Child, u16, Option<usize>)> = tree.roots().iter().rev().map(|&b| (Child::Branch(b), 0, None)).collect();
    while let Some((node, depth, parent)) = stack.pop() {
        let row = rows.len();
        rows.push(Vis { node, depth, parent });
        if let Child::Branch(b) = node {
            if open(b) {
                stack.extend(T::children(&tree.branches()[b]).iter().rev().map(|&c| (c, depth + 1, Some(row))));
            }
        }
    }
    rows
}

/// A key the tree answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Enter,
}

/// What a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// The row that is selected now.
    Select(usize),
    /// Open or close the branch of this row.
    Fold {
        row: usize,
        open: bool,
    },
    /// The item (its place in the list the tree was built from) was chosen.
    Choose(usize),
}

/// What `key` does with the row `cur` selected (`None`: no row is selected yet, and the keys start at the first row, End at the last). `open`
/// says whether a branch is open. Up and Down stay at the ends; Left closes an open branch, else goes to the parent; Right opens a closed
/// branch, else goes to the first child; Enter folds a branch and chooses an item.
pub fn step(rows: &[Vis], open: &dyn Fn(usize) -> bool, cur: Option<usize>, key: Key) -> Step {
    let Some(last) = rows.len().checked_sub(1) else { return Step::Nothing };
    let Some(cur) = cur.filter(|&c| c <= last) else { return Step::Select(if key == Key::End { last } else { 0 }) };
    let branch = match rows[cur].node {
        Child::Branch(b) => Some(b),
        Child::Item(_) => None,
    };
    match (key, rows[cur].node) {
        (Key::Up, _) => Step::Select(cur.saturating_sub(1)),
        (Key::Down, _) => Step::Select((cur + 1).min(last)),
        (Key::Home, _) => Step::Select(0),
        (Key::End, _) => Step::Select(last),
        (Key::Left, _) => match branch {
            Some(b) if open(b) => Step::Fold { row: cur, open: false },
            _ => rows[cur].parent.map_or(Step::Nothing, Step::Select),
        },
        (Key::Right, _) => match branch {
            Some(b) if !open(b) => Step::Fold { row: cur, open: true },
            Some(_) if rows.get(cur + 1).is_some_and(|r| r.parent == Some(cur)) => Step::Select(cur + 1),
            _ => Step::Nothing,
        },
        (Key::Enter, Child::Item(i)) => Step::Choose(i),
        (Key::Enter, Child::Branch(b)) => Step::Fold { row: cur, open: !open(b) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon_ui::tree::folds::Folds;
    use crate::addon_ui::tree::item::StateType;
    use crate::addon_ui::tree::model::Tree;
    use crate::addon_ui::tree::model::{build, tests::item};

    /// A has G with 2026 (Nov: a, b) and 2025 (May: c); and B with one item.
    fn tree() -> Tree {
        build(&[
            item("A", &["G"], Some((2026, 11, 20)), StateType::Open, "a"),
            item("A", &["G"], Some((2026, 11, 5)), StateType::Open, "b"),
            item("A", &["G"], Some((2025, 5, 5)), StateType::Open, "c"),
            item("B", &[], None, StateType::Open, "d"),
        ])
    }

    fn rows_of(t: &Tree, f: &Folds) -> Vec<String> {
        let label = |r: &Vis| match r.node {
            Child::Branch(b) => format!("{}{}", r.depth, t.branches[b].label),
            Child::Item(i) => format!("{}#{i}", r.depth),
        };
        flatten(t, &|b| f.is_open(&t.branches[b])).iter().map(label).collect()
    }

    fn walk(t: &Tree, f: &Folds, key: Key, cur: Option<usize>) -> Step {
        let rows = flatten(t, &|b| f.is_open(&t.branches[b]));
        step(&rows, &|b| f.is_open(&t.branches[b]), cur, key)
    }

    fn group(t: &Tree) -> crate::addon_ui::tree::model::Branch {
        t.branches.iter().find(|b| b.label == "G").unwrap().clone()
    }

    // spec: EXT-122
    #[test]
    fn ext_122_the_visible_rows_follow_the_folds_and_the_accounts_open_by_default() {
        let t = tree();
        let mut f = Folds::default();
        assert_eq!(rows_of(&t, &f), ["0A", "1G", "0B", "1No group"]);
        f.set(&group(&t), true, &t);
        assert_eq!(rows_of(&t, &f), ["0A", "1G", "22026", "3November", "4#0", "4#1", "22025", "0B", "1No group"], "the newest year and its newest month are open");
        f.set(&t.branches[t.roots[0]], false, &t);
        assert_eq!(rows_of(&t, &f), ["0A", "0B", "1No group"]);
        assert!(flatten(&build(&[]), &|_| true).is_empty());
    }

    // spec: EXT-122
    #[test]
    fn ext_122_up_down_home_end_walk_the_visible_rows_and_stay_at_the_ends() {
        let t = tree();
        let f = Folds::default(); // rows: A, G, B, No group
        assert_eq!(walk(&t, &f, Key::Down, Some(0)), Step::Select(1));
        assert_eq!(walk(&t, &f, Key::Down, Some(3)), Step::Select(3));
        assert_eq!(walk(&t, &f, Key::Up, Some(0)), Step::Select(0));
        assert_eq!(walk(&t, &f, Key::Up, Some(2)), Step::Select(1));
        assert_eq!(walk(&t, &f, Key::End, Some(0)), Step::Select(3));
        assert_eq!(walk(&t, &f, Key::Home, Some(3)), Step::Select(0));
        // nothing selected: the first row (the last for End); a selection past the end counts as none
        assert_eq!(walk(&t, &f, Key::Down, None), Step::Select(0));
        assert_eq!(walk(&t, &f, Key::End, None), Step::Select(3));
        assert_eq!(walk(&t, &f, Key::Up, Some(99)), Step::Select(0));
        assert_eq!(step(&[], &|_| true, None, Key::Down), Step::Nothing);
    }

    // spec: EXT-122
    #[test]
    fn ext_122_left_and_right_fold_and_move_between_parent_and_first_child_and_enter_folds_or_chooses() {
        let t = tree();
        let mut f = Folds::default();
        f.set(&group(&t), true, &t);
        // rows: 0 A, 1 G, 2 2026, 3 November, 4 #0, 5 #1, 6 2025, 7 B, 8 No group
        assert_eq!(walk(&t, &f, Key::Left, Some(0)), Step::Fold { row: 0, open: false }, "an open branch closes");
        assert_eq!(walk(&t, &f, Key::Right, Some(0)), Step::Select(1), "an open branch: its first child");
        assert_eq!(walk(&t, &f, Key::Left, Some(4)), Step::Select(3), "a leaf: its parent");
        assert_eq!(walk(&t, &f, Key::Left, Some(6)), Step::Select(1), "a closed branch: its parent");
        assert_eq!(walk(&t, &f, Key::Left, Some(8)), Step::Select(7));
        assert_eq!(walk(&t, &f, Key::Right, Some(4)), Step::Nothing, "a leaf has no child");
        assert_eq!(walk(&t, &f, Key::Right, Some(6)), Step::Fold { row: 6, open: true });
        assert_eq!(walk(&t, &f, Key::Enter, Some(4)), Step::Choose(0));
        assert_eq!(walk(&t, &f, Key::Enter, Some(1)), Step::Fold { row: 1, open: false });
        assert_eq!(walk(&t, &f, Key::Enter, Some(6)), Step::Fold { row: 6, open: true });
        // no row has a parent above an account
        let closed = Folds::default();
        let rows = flatten(&t, &|b| closed.is_open(&t.branches[b]));
        assert_eq!(rows.iter().filter(|r| r.parent.is_none()).count(), 2);
        assert_eq!(step(&rows, &|_| false, Some(0), Key::Left), Step::Nothing, "an account that is closed has no parent");
        // a branch with nothing below it (a closed one is not walked into)
        assert_eq!(walk(&t, &closed, Key::Right, Some(1)), Step::Fold { row: 1, open: true });
    }
}
