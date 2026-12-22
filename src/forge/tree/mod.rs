//! The forge tree as a model without drawing (FRG-295, #1568): favourites, then each account with its owners (on GitLab the group and its subgroups), repositories and the leaves
//! Issues, Pull requests, Actions and Commits. It is made from what [`ForgeState`] holds, and kept until that changes; the folds and the walk over the rows are the ticket
//! tree's ([`crate::addon_ui::tree`]). Step 2 of #1568 draws it; until then the module is built for the tests only (its `mod` line says so).

use super::state::{AccountRt, Favourite, ForgeState};
use super::{ForgeCommand, ItemKind, Repo};
use crate::addon_ui::tree::model::{Child, Foldable, Shape};
use std::collections::BTreeMap;

const SEP: char = '\u{1f}';

/// The leaves below a repository, in their order.
pub const LEAVES: [ItemKind; 4] = [ItemKind::Issue, ItemKind::Pull, ItemKind::Run, ItemKind::Commit];

/// What an account has of its list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Load {
    /// Its list was not asked for.
    NotOpened,
    Loading,
    Failed(String),
    Loaded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BranchKind {
    Favourites,
    Account {
        account: String,
        load: Load,
    },
    /// An owner, or a group of GitLab: `path` is the part of the full names it stands for.
    Owner {
        account: String,
        path: String,
    },
    Repo {
        account: String,
        repo: String,
        favourite: bool,
        open_issues: Option<u32>,
        open_pulls: Option<u32>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub key: String,
    pub kind: BranchKind,
    /// The name of the row; empty for the favourites group, which the view names in the person's language.
    pub label: String,
    pub default_open: bool,
    pub parent: Option<usize>,
    pub children: Vec<Child>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leaf {
    Kind {
        account: String,
        repo: String,
        kind: ItemKind,
    },
    /// A favourite that is gone, renamed or not readable, with why.
    Missing {
        account: String,
        repo: String,
        why: String,
    },
    Loading {
        account: String,
    },
    Failed {
        account: String,
        why: String,
    },
    /// The list has a further page.
    More {
        account: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    pub branches: Vec<Branch>,
    pub leaves: Vec<Leaf>,
    pub roots: Vec<usize>,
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

/// An account with what is on its way for it.
pub struct Source<'a> {
    pub account: &'a AccountRt,
    pub loading: bool,
    pub failed: Option<String>,
}

/// Owners and repositories of one level, by name without case (then exactly).
#[derive(Default)]
struct Level<'a> {
    owners: BTreeMap<(String, &'a str), Level<'a>>,
    repos: BTreeMap<(String, &'a str), &'a Repo>,
}

impl Tree {
    fn branch(&mut self, parent: Option<usize>, key: String, kind: BranchKind, label: &str, default_open: bool) -> usize {
        let at = self.branches.len();
        self.branches.push(Branch { key, kind, label: label.to_string(), default_open, parent, children: Vec::new() });
        match parent {
            Some(p) => self.branches[p].children.push(Child::Branch(at)),
            None => self.roots.push(at),
        }
        at
    }

    fn leaf(&mut self, parent: usize, leaf: Leaf) {
        self.branches[parent].children.push(Child::Item(self.leaves.len()));
        self.leaves.push(leaf);
    }

    fn repo(&mut self, parent: usize, key: String, account: &AccountRt, name: &str, label: &str, repo: Option<&Repo>) {
        let id = &account.entry.id;
        let kind = BranchKind::Repo { account: id.clone(), repo: name.to_string(), favourite: account.is_favourite(name), open_issues: repo.and_then(|r| r.open_issues), open_pulls: repo.and_then(|r| r.open_pulls) };
        let at = self.branch(Some(parent), key, kind, label, false);
        for kind in LEAVES {
            self.leaf(at, Leaf::Kind { account: id.clone(), repo: name.to_string(), kind });
        }
    }

    fn level(&mut self, parent: usize, account: &AccountRt, path: &str, level: &Level) {
        for ((_, name), below) in &level.owners {
            let path = if path.is_empty() { (*name).to_string() } else { format!("{path}/{name}") };
            let id = account.entry.id.clone();
            let key = format!("o{SEP}{id}{SEP}{path}");
            let at = self.branch(Some(parent), key, BranchKind::Owner { account: id, path: path.clone() }, name, true);
            self.level(at, account, &path, below);
        }
        for ((_, name), repo) in &level.repos {
            let key = format!("r{SEP}{}{SEP}{}", account.entry.id, repo.full_name);
            self.repo(parent, key, account, &repo.full_name, name, Some(repo));
        }
    }

    fn favourites(&mut self, sources: &[Source]) {
        // (name without case, the account's place, the name)
        let mut all: Vec<(String, usize, &str)> = sources.iter().enumerate().flat_map(|(i, s)| s.account.entry.repos.iter().map(move |n| (n.to_lowercase(), i, n.as_str()))).collect();
        if all.is_empty() {
            return;
        }
        all.sort();
        let root = self.branch(None, "favourites".to_string(), BranchKind::Favourites, "", true);
        for (_, i, name) in all {
            let account = sources[i].account;
            match account.favourite(name) {
                Some(Favourite::Missing(why)) => self.leaf(root, Leaf::Missing { account: account.entry.id.clone(), repo: name.to_string(), why: why.clone() }),
                _ => {
                    let repo = account.repo(name);
                    let full = repo.map_or(name, |r| r.full_name.as_str());
                    self.repo(root, format!("f{SEP}{}{SEP}{name}", account.entry.id), account, full, full, repo);
                }
            }
        }
    }

    fn account(&mut self, source: &Source) {
        let account = source.account;
        let id = account.entry.id.clone();
        let load = match (&source.failed, source.loading, account.pages) {
            (Some(why), ..) => Load::Failed(why.clone()),
            (None, true, 0) => Load::Loading,
            (None, _, 0) => Load::NotOpened,
            _ => Load::Loaded,
        };
        let at = self.branch(None, format!("a{SEP}{id}"), BranchKind::Account { account: id.clone(), load: load.clone() }, &account.entry.name, false);
        let mut top = Level::default();
        for repo in &account.repos {
            let mut parts: Vec<&str> = repo.full_name.split('/').collect();
            let name = parts.pop().unwrap_or_default();
            let level = parts.into_iter().fold(&mut top, |level, owner| level.owners.entry((owner.to_lowercase(), owner)).or_default());
            level.repos.insert((name.to_lowercase(), name), repo);
        }
        self.level(at, account, "", &top);
        match load {
            Load::Loading => self.leaf(at, Leaf::Loading { account: id }),
            Load::Failed(why) => self.leaf(at, Leaf::Failed { account: id, why }),
            Load::Loaded if account.next_page.is_some() => {
                self.leaf(at, if source.loading { Leaf::Loading { account: id } } else { Leaf::More { account: id } });
            }
            _ => {}
        }
    }
}

/// The tree of `sources`, in their order.
pub fn build(sources: &[Source]) -> Tree {
    let mut tree = Tree::default();
    tree.favourites(sources);
    for source in sources {
        tree.account(source);
    }
    tree
}

/// The tree as it was last made, and the revision of the state it was made of.
#[derive(Default)]
pub struct Cache {
    made: Option<u64>,
    tree: Tree,
    /// How often it was made (a test looks).
    pub builds: usize,
}

impl ForgeState {
    /// The tree of what is held, made again only when that changed (FRG-295).
    pub fn tree(&mut self) -> &Tree {
        if self.tree.made != Some(self.tree_revision) {
            let sources: Vec<Source> = self
                .accounts
                .iter()
                .map(|a| {
                    let first = ForgeCommand::Repos { account: a.entry.id.clone(), page: 1 };
                    let next = a.next_page.map(|page| ForgeCommand::Repos { account: a.entry.id.clone(), page });
                    let loading = self.pending(&first) || next.as_ref().is_some_and(|c| self.pending(c));
                    let failed = self.failure(&first).or_else(|| next.as_ref().and_then(|c| self.failure(c))).map(str::to_string);
                    Source { account: a, loading, failed }
                })
                .collect();
            self.tree.tree = build(&sources);
            self.tree.builds += 1;
            self.tree.made = Some(self.tree_revision);
        }
        &self.tree.tree
    }

    /// The next page of an account's list, when there is one (FRG-291); the first one when the list was not read. A row "More" and the opening of an account call it.
    pub fn want_more_repos(&mut self, account: &str) {
        let Some(a) = self.account(account) else { return };
        match (a.pages, a.next_page) {
            (0, _) => self.ask(ForgeCommand::Repos { account: account.into(), page: 1 }),
            (_, Some(page)) => self.ask(ForgeCommand::Repos { account: account.into(), page }),
            _ => {}
        }
    }

    /// How often [`ForgeState::tree`] made the tree.
    pub fn tree_builds(&self) -> usize {
        self.tree.builds
    }
}

#[cfg(test)]
mod tests;
