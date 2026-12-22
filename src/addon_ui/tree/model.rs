//! The tree of EXT-122, built from a list of items: account, group (and subgroups), year, month, item. No drawing, no fold state (that is
//! [`super::folds`]) and no keys (that is [`super::moves`]). A filter later passes fewer items; the tree and its counts are those of the items
//! it is given.

use super::item::{Item, StateType};
use crate::time::MONTHS;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

/// Between the parts of a branch's key.
const SEP: char = '\u{1f}';

/// What the branches are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Account,
    Group,
    Year,
    Month,
    /// The items without a readable date, last in their group.
    NoDate,
}

/// The count of a branch: the items of the type `open`, and all of them (pending, closed and unknown items are in the total only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub open: usize,
    pub total: usize,
}

impl Counts {
    fn add(&mut self, other: Counts) {
        self.open += other.open;
        self.total += other.total;
    }

    /// `4/31`, or `31` for a family that declares no state type.
    pub fn short(&self, typed: bool) -> String {
        if typed {
            format!("{}/{}", self.open, self.total)
        } else {
            self.total.to_string()
        }
    }

    /// The words of the hover text: "4 open of 31", or "31 in total".
    pub fn words(&self, typed: bool) -> String {
        if typed {
            format!("{} open of {}", self.open, self.total)
        } else {
            format!("{} in total", self.total)
        }
    }
}

/// A child of a branch: another branch (its place in [`Tree::branches`]) or an item (its place in the list the tree was built from).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Child {
    Branch(usize),
    Item(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// Names the branch in the saved fold state: the same for the same branch in every build.
    pub key: String,
    pub kind: Kind,
    pub label: String,
    pub counts: Counts,
    /// Whether it is open when the person has not touched it.
    pub default_open: bool,
    pub parent: Option<usize>,
    /// The path of the group that this branch is, for a filter (EXT-124); the empty path is "No group". None for the other branches.
    pub group: Option<Vec<String>>,
    pub children: Vec<Child>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    pub branches: Vec<Branch>,
    /// The accounts, by name.
    pub roots: Vec<usize>,
}

/// What the folds need of a branch.
pub trait Foldable {
    fn key(&self) -> &str;
    fn default_open(&self) -> bool;
}

/// A tree that [`super::flat`] walks and [`super::folds`] folds: the ticket tree and the forge tree (FRG-295).
pub trait Shape {
    type Branch: Foldable;
    fn roots(&self) -> &[usize];
    fn branches(&self) -> &[Self::Branch];
    fn children(branch: &Self::Branch) -> &[Child];
}

impl Foldable for Branch {
    fn key(&self) -> &str {
        &self.key
    }

    fn default_open(&self) -> bool {
        self.default_open
    }
}

impl Shape for Tree {
    type Branch = Branch;

    fn roots(&self) -> &[usize] {
        &self.roots
    }

    fn branches(&self) -> &[Branch] {
        &self.branches
    }

    fn children(branch: &Branch) -> &[Child] {
        &branch.children
    }
}

/// The items of one group: its subgroups and its own items.
#[derive(Default)]
struct Group {
    subgroups: HashMap<String, Group>,
    items: Vec<usize>,
}

fn token(kind: char, text: &str) -> String {
    format!("{kind}:{}", text.replace(SEP, " "))
}

struct Builder<'a> {
    items: &'a [Item],
    tree: Tree,
}

impl Builder<'_> {
    fn push(&mut self, parent: Option<usize>, key: String, kind: Kind, label: String, default_open: bool) -> usize {
        self.tree.branches.push(Branch { key, kind, label, counts: Counts::default(), default_open, parent, group: None, children: Vec::new() });
        self.tree.branches.len() - 1
    }

    fn attach(&mut self, parent: usize, child: Child, counts: Counts) {
        let b = &mut self.tree.branches[parent];
        b.children.push(child);
        b.counts.add(counts);
    }

    fn counts_of(&self, i: usize) -> Counts {
        Counts { open: usize::from(self.items[i].fields.state_type == StateType::Open), total: 1 }
    }

    /// The years of `items` below `parent`, newest first, then the items without a date.
    fn dated(&mut self, parent: usize, items: &[usize]) {
        let mut years: BTreeMap<Reverse<i32>, BTreeMap<Reverse<u32>, Vec<usize>>> = BTreeMap::new();
        let mut undated: Vec<usize> = Vec::new();
        for &i in items {
            match &self.items[i].fields.date {
                Some(d) => years.entry(Reverse(d.year)).or_default().entry(Reverse(d.month)).or_default().push(i),
                None => undated.push(i),
            }
        }
        let parent_key = self.tree.branches[parent].key.clone();
        for (y, (Reverse(year), months)) in years.into_iter().enumerate() {
            let ykey = format!("{parent_key}{SEP}{}", token('y', &year.to_string()));
            let yb = self.push(Some(parent), ykey.clone(), Kind::Year, year.to_string(), y == 0);
            for (m, (Reverse(month), mut list)) in months.into_iter().enumerate() {
                let items = self.items;
                list.sort_by(|&a, &b| items[b].fields.date.map(|d| d.utc).cmp(&items[a].fields.date.map(|d| d.utc)).then_with(|| items[a].title.cmp(&items[b].title)).then_with(|| items[a].rel.cmp(&items[b].rel)));
                let label = MONTHS.get(month as usize - 1).copied().unwrap_or("?").to_string();
                let mb = self.push(Some(yb), format!("{ykey}{SEP}{}", token('m', &month.to_string())), Kind::Month, label, y == 0 && m == 0);
                let mut counts = Counts::default();
                for i in list {
                    let c = self.counts_of(i);
                    counts.add(c);
                    self.attach(mb, Child::Item(i), c);
                }
                self.attach(yb, Child::Branch(mb), counts);
            }
            let counts = self.tree.branches[yb].counts;
            self.attach(parent, Child::Branch(yb), counts);
        }
        if !undated.is_empty() {
            let items = self.items;
            undated.sort_by(|&a, &b| items[b].modified.cmp(&items[a].modified).then_with(|| items[a].title.cmp(&items[b].title)).then_with(|| items[a].rel.cmp(&items[b].rel)));
            let only = self.tree.branches[parent].children.is_empty();
            let nb = self.push(Some(parent), format!("{parent_key}{SEP}n:"), Kind::NoDate, "No date".to_string(), only);
            let mut counts = Counts::default();
            for i in undated {
                let c = self.counts_of(i);
                counts.add(c);
                self.attach(nb, Child::Item(i), c);
            }
            self.attach(parent, Child::Branch(nb), counts);
        }
    }

    /// The branch of `group` below `parent`: its subgroups by name, then its own items by year.
    fn group(&mut self, parent: usize, key: String, label: String, path: Vec<String>, group: Group) -> usize {
        let gb = self.push(Some(parent), key.clone(), Kind::Group, label, false);
        self.tree.branches[gb].group = Some(path.clone());
        let mut subs: Vec<(String, Group)> = group.subgroups.into_iter().collect();
        subs.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then_with(|| a.0.cmp(&b.0)));
        for (name, sub) in subs {
            let sub_path = path.iter().cloned().chain(std::iter::once(name.clone())).collect();
            let sb = self.group(gb, format!("{key}{SEP}{}", token('g', &name)), name, sub_path, sub);
            let counts = self.tree.branches[sb].counts;
            self.attach(gb, Child::Branch(sb), counts);
        }
        self.dated(gb, &group.items);
        gb
    }
}

/// The tree of `items`: each account (by name) with its groups by name (case does not matter; an item without a group is under "No
/// group", after the named ones), below a group its subgroups, then its years and months newest first, then the items without a date.
pub fn build(items: &[Item]) -> Tree {
    let mut accounts: HashMap<&str, (&str, Group)> = HashMap::new();
    for (i, item) in items.iter().enumerate() {
        let (_, root) = accounts.entry(item.account_id.as_str()).or_insert_with(|| (item.account.as_str(), Group::default()));
        let mut at = &mut *root;
        for part in &item.fields.group {
            at = at.subgroups.entry(part.clone()).or_default();
        }
        // an item without a group is kept apart from a group of the name "No group"
        if item.fields.group.is_empty() {
            at.subgroups.entry(String::new()).or_default().items.push(i);
        } else {
            at.items.push(i);
        }
    }
    let mut accounts: Vec<(String, String, Group)> = accounts.into_iter().map(|(id, (name, g))| (id.to_string(), name.to_string(), g)).collect();
    accounts.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then_with(|| a.1.cmp(&b.1)).then_with(|| a.0.cmp(&b.0)));
    let mut b = Builder { items, tree: Tree::default() };
    for (id, name, mut root) in accounts {
        let ab = b.push(None, token('a', &id), Kind::Account, name, true);
        let none = root.subgroups.remove("");
        let mut named: Vec<(String, Group)> = root.subgroups.into_iter().collect();
        named.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then_with(|| a.0.cmp(&b.0)));
        for (gname, g) in named {
            let key = format!("{}{SEP}{}", b.tree.branches[ab].key, token('g', &gname));
            let path = vec![gname.clone()];
            let gb = b.group(ab, key, gname, path, g);
            let counts = b.tree.branches[gb].counts;
            b.attach(ab, Child::Branch(gb), counts);
        }
        if let Some(g) = none {
            let key = format!("{}{SEP}n:", b.tree.branches[ab].key);
            let gb = b.group(ab, key, "No group".to_string(), Vec::new(), g);
            let counts = b.tree.branches[gb].counts;
            b.attach(ab, Child::Branch(gb), counts);
        }
        b.tree.roots.push(ab);
    }
    b.tree
}

impl Tree {
    /// The items below branch `b`, in the order the tree shows them.
    #[cfg(test)]
    pub fn items_below(&self, b: usize) -> Vec<usize> {
        self.branches[b]
            .children
            .iter()
            .flat_map(|c| match *c {
                Child::Item(i) => vec![i],
                Child::Branch(s) => self.items_below(s),
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::addon_ui::tree::item::{Date, Fields};
    use crate::time::days_from_civil;
    use std::path::PathBuf;

    /// An item of account `acc`, group `group` (parts), dated `date` (y, m, d at noon UTC), of the type `ty`.
    pub(crate) fn item(acc: &str, group: &[&str], date: Option<(i32, u32, u32)>, ty: StateType, title: &str) -> Item {
        let date = date.map(|(y, m, d)| Date { utc: days_from_civil(y, m, d) * 86_400 + 43_200, year: y, month: m, day: d });
        Item {
            rel: PathBuf::from(format!("{acc}/{title}.md")),
            title: title.to_string(),
            account_id: acc.to_string(),
            account: acc.to_string(),
            fields: Fields { group: group.iter().map(|g| g.to_string()).collect(), date, state: "x".into(), state_type: ty, declared: Vec::new(), source_url: None },
            modified: None,
        }
    }

    fn labels(t: &Tree, parent: Option<usize>) -> Vec<String> {
        let list = match parent {
            None => t.roots.clone(),
            Some(p) => t.branches[p].children.iter().filter_map(|c| if let Child::Branch(b) = c { Some(*b) } else { None }).collect(),
        };
        list.into_iter().map(|b| t.branches[b].label.clone()).collect()
    }

    fn find(t: &Tree, path: &[&str]) -> usize {
        let mut at: Option<usize> = None;
        for p in path {
            let list: Vec<usize> = match at {
                None => t.roots.clone(),
                Some(a) => t.branches[a].children.iter().filter_map(|c| if let Child::Branch(b) = c { Some(*b) } else { None }).collect(),
            };
            at = Some(*list.iter().find(|&&b| t.branches[b].label == *p).unwrap_or_else(|| panic!("{p} in {:?}", labels(t, at))));
        }
        at.unwrap()
    }

    // spec: EXT-122
    #[test]
    fn ext_122_the_tree_has_account_group_year_month_item_newest_first() {
        use StateType::*;
        let items = vec![
            item("A", &["Support"], Some((2026, 11, 5)), Open, "a"),
            item("A", &["Support"], Some((2026, 11, 20)), Closed, "b"),
            item("A", &["Support"], Some((2026, 3, 1)), Pending, "c"),
            item("A", &["Support"], Some((2025, 12, 1)), Unknown, "d"),
            item("A", &["Support"], None, Open, "e"),
            item("A", &[], Some((2026, 1, 1)), Open, "f"),
        ];
        let t = build(&items);
        assert_eq!(labels(&t, None), ["A"]);
        assert_eq!(labels(&t, Some(0)), ["Support", "No group"], "the groups, and no group last");
        let support = find(&t, &["A", "Support"]);
        assert_eq!(labels(&t, Some(support)), ["2026", "2025", "No date"], "years newest first, the undated last");
        let y26 = find(&t, &["A", "Support", "2026"]);
        assert_eq!(labels(&t, Some(y26)), ["November", "March"], "months newest first");
        let nov = find(&t, &["A", "Support", "2026", "November"]);
        assert_eq!(t.items_below(nov), [1, 0], "items newest first");
        assert_eq!(labels(&t, Some(find(&t, &["A", "No group"]))), ["2026"]);
    }

    // spec: EXT-122
    #[test]
    fn ext_122_a_branch_counts_open_of_total_and_an_item_of_another_type_is_in_the_total_only() {
        use StateType::*;
        let items = vec![
            item("A", &["G"], Some((2026, 11, 5)), Open, "a"),
            item("A", &["G"], Some((2026, 11, 6)), Open, "b"),
            item("A", &["G"], Some((2026, 10, 6)), Pending, "c"),
            item("A", &["G", "Sub"], Some((2026, 10, 6)), Closed, "d"),
            item("B", &[], None, Unknown, "e"),
        ];
        let t = build(&items);
        let c = |p: &[&str]| t.branches[find(&t, p)].counts;
        assert_eq!(c(&["A"]), Counts { open: 2, total: 4 });
        assert_eq!(c(&["A", "G"]), Counts { open: 2, total: 4 }, "a group counts the subgroups");
        assert_eq!(c(&["A", "G", "Sub"]), Counts { open: 0, total: 1 });
        assert_eq!(c(&["A", "G", "2026", "November"]), Counts { open: 2, total: 2 });
        assert_eq!(c(&["A", "G", "2026"]), Counts { open: 2, total: 3 });
        assert_eq!(c(&["B", "No group", "No date"]), Counts { open: 0, total: 1 });
        assert_eq!(c(&["A"]).short(true), "2/4");
        assert_eq!(c(&["A"]).words(true), "2 open of 4");
        assert_eq!((c(&["A"]).short(false), c(&["A"]).words(false)), ("4".to_string(), "4 in total".to_string()), "no state type: the total only");
        // a tree of fewer items counts those
        let t = build(&items[..2]);
        assert_eq!(t.branches[t.roots[0]].counts, Counts { open: 2, total: 2 });
    }

    // spec: EXT-122
    #[test]
    fn ext_122_groups_are_sorted_by_name_in_any_case_and_a_subgroup_comes_before_the_years_of_its_group() {
        use StateType::*;
        let items = vec![
            item("A", &["banana"], None, Open, "1"),
            item("A", &["Apple"], None, Open, "2"),
            item("A", &["cherry"], None, Open, "3"),
            item("A", &["Apple", "Z"], Some((2026, 1, 1)), Open, "4"),
            item("A", &["Apple"], Some((2026, 1, 1)), Open, "5"),
            item("A", &["Apple", "b"], None, Open, "6"),
            item("A", &["No group"], None, Open, "7"),
            item("A", &[], None, Open, "8"),
            item("a", &[], None, Open, "9"),
        ];
        let t = build(&items);
        assert_eq!(labels(&t, Some(find(&t, &["A"]))), ["Apple", "banana", "cherry", "No group", "No group"], "a group that is named like the empty one stays apart and before it");
        assert_eq!(labels(&t, Some(find(&t, &["A", "Apple"]))), ["b", "Z", "2026", "No date"], "subgroups first, then the years, then no date");
        // a second account with the same name in another case is another account, sorted by name
        assert_eq!(labels(&t, None), ["A", "a"]);
    }

    // spec: EXT-122
    #[test]
    fn ext_122_the_default_open_branches_are_the_accounts_and_the_newest_year_and_its_newest_month_of_an_opened_group() {
        use StateType::*;
        let items = vec![item("A", &["G"], Some((2026, 11, 5)), Open, "a"), item("A", &["G"], Some((2026, 5, 5)), Open, "b"), item("A", &["G"], Some((2025, 5, 5)), Open, "c"), item("A", &["H"], None, Open, "d")];
        let t = build(&items);
        let open = |p: &[&str]| t.branches[find(&t, p)].default_open;
        assert!(open(&["A"]) && !open(&["A", "G"]));
        assert!(open(&["A", "G", "2026"]) && open(&["A", "G", "2026", "November"]));
        assert!(!open(&["A", "G", "2026", "May"]) && !open(&["A", "G", "2025"]) && !open(&["A", "G", "2025", "May"]));
        assert!(open(&["A", "H", "No date"]), "a group with nothing dated shows its items");
    }

    // spec: EXT-122
    #[test]
    fn ext_122_the_keys_of_branches_are_stable_unique_and_free_of_the_separator_of_a_hostile_name() {
        use StateType::*;
        let items = vec![item("A\u{1f}x", &["G\u{1f}y", "G"], Some((2026, 11, 5)), Open, "a"), item("A", &["G"], Some((2026, 11, 5)), Open, "b")];
        let t = build(&items);
        let keys: Vec<&String> = t.branches.iter().map(|b| &b.key).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len(), "{keys:?}");
        assert_eq!(build(&items), t, "the same items give the same tree");
    }

    // spec: EXT-122
    #[test]
    fn ext_122_an_empty_list_has_no_tree_and_a_single_account_still_has_its_row() {
        assert!(build(&[]).roots.is_empty());
        let t = build(&[item("A", &[], Some((2026, 1, 1)), StateType::Open, "a")]);
        assert_eq!((t.roots.len(), labels(&t, None)), (1, vec!["A".to_string()]));
    }
}
