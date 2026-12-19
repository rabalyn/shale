//! Forges (GitHub, Gitea, Forgejo, GitLab): the views of the issues, pull requests, commits and CI runs of the accounts of the forge add-on, built against a source
//! that is not the network (FRG-130, #1332, epic #1327, ADR-0081).
//!
//! The module has no add-on types and is always compiled (the Matrix pattern, ADR-0072). What a forge delivers is a [`ForgeSource`]: the window sends it
//! [`ForgeCommand`]s and drains its [`ForgeUpdate`]s every frame, and neither ever waits (FRG-130). The real source (`extension::forge`) talks to the helper
//! `shale-source-forge` over the protocol feature `forge` and maps its answers onto these plain types; [`fake`] is the made-up one that the tests, the demo and the
//! screenshots use (FRG-131). Every string that comes from a forge is untrusted: [`state::ForgeState`] cleans the one-line fields of everything it takes in, and the
//! bodies go through [`text`] before they are drawn (FRG-012, FRG-013).
//!
//! - `mod.rs` (this file): the plain types and the source's interface.
//! - `state`: [`state::ForgeState`], the one sub-state of the window: the accounts, the lists and details that arrived, what was asked, what is shown.
//! - `text`: one-line fields and bodies made safe, relative times.
//! - `sidebar`: the section "Forges" of the sidebar. `view`: the tab (the list and the detail pane); `list`, `detail`: their drawing.
//! - `index`: the typed, immutable snapshot of the index of the add-on (FRG-212); `search`: `g:` offline and the state machine of the server search (FRG-202); `completion`: the
//!   rows of `[[g ` and the Markdown link a pick writes (FRG-204); `chip`: the chips of forge addresses in notes (FRG-206).
//! - `fake`: the made-up source.

pub mod chip;
#[cfg(test)]
mod chip_tests;
pub mod completion;
#[cfg(test)]
mod completion_tests;
pub mod detail;
#[cfg(test)]
mod detail_tests;
pub mod fake;
#[cfg(test)]
mod fake_tests;
pub mod follow;
pub mod index;
#[cfg(test)]
pub(crate) mod index_tests;
pub mod list;
#[cfg(test)]
mod list_tests;
pub mod search;
#[cfg(test)]
mod search_tests;
pub mod sidebar;
#[cfg(test)]
mod sidebar_tests;
#[cfg(test)]
mod source_tests;
pub mod state;
#[cfg(test)]
mod testkit;
pub mod text;
#[cfg(test)]
mod text_tests;
pub mod view;

use std::collections::HashMap;
use std::path::PathBuf;

/// The id of the forge add-on.
pub const ADDON: &str = "forge";

/// How many items a page of a list has (FRG-019).
pub const PER_PAGE: u32 = 30;

/// What a source calls when it has an update ready, so that the window draws a frame and drains it. Cheap to call from any thread.
pub type Waker = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Which software a forge account talks to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Kind {
    Github,
    Gitea,
    Forgejo,
    Gitlab,
    #[default]
    Unknown,
}

impl Kind {
    /// The word the account's `kind` field holds.
    pub fn parse(text: &str) -> Kind {
        match text.trim().to_ascii_lowercase().as_str() {
            "github" => Kind::Github,
            "gitea" => Kind::Gitea,
            "forgejo" | "codeberg" => Kind::Forgejo,
            "gitlab" => Kind::Gitlab,
            _ => Kind::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Github => "GitHub",
            Kind::Gitea => "Gitea",
            Kind::Forgejo => "Forgejo",
            Kind::Gitlab => "GitLab",
            Kind::Unknown => "forge",
        }
    }
}

/// An account as the settings hold it (no secret in it: the keyring has the token and the add-on never hands it out).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountEntry {
    pub id: String,
    pub name: String,
    pub url: String,
    pub kind: Kind,
    /// The repositories the person follows (`owner/name`), shown under the account in the sidebar.
    pub repos: Vec<String>,
}

/// What a list or a key is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub enum ItemKind {
    #[default]
    Issue,
    Pull,
    Commit,
    Run,
}

impl ItemKind {
    pub const ALL: [ItemKind; 4] = [ItemKind::Issue, ItemKind::Pull, ItemKind::Commit, ItemKind::Run];

    /// The word of the cache key (EXT-304).
    pub fn key_word(self) -> &'static str {
        match self {
            ItemKind::Issue => "issue",
            ItemKind::Pull => "pull",
            ItemKind::Commit => "commit",
            ItemKind::Run => "run",
        }
    }

    /// The translated name of the list (the sidebar entry and the tab).
    pub fn title(self) -> String {
        match self {
            ItemKind::Issue => crate::i18n::tr("forge-kind-issues"),
            ItemKind::Pull => crate::i18n::tr("forge-kind-pulls"),
            ItemKind::Commit => crate::i18n::tr("forge-kind-commits"),
            ItemKind::Run => crate::i18n::tr("forge-kind-runs"),
        }
    }
}

/// The state of an issue or a pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ItemState {
    #[default]
    Open,
    Closed,
    Merged,
    Draft,
    Unknown,
}

/// The state of CI. It is always shown as words too, never as a colour alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Ci {
    Passed,
    Failed,
    Pending,
    Running,
    Cancelled,
    Skipped,
    #[default]
    None,
    Unknown,
}

/// A label with its colour as red, green, blue (none when the forge gave no colour).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    pub colour: Option<[u8; 3]>,
}

/// One row of a list: an issue, a pull request, a commit or a CI run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The number of an issue or a pull request, the sha of a commit, the id of a run.
    pub id: String,
    pub title: String,
    pub state: ItemState,
    pub labels: Vec<Label>,
    pub author: String,
    pub assignees: Vec<String>,
    /// Seconds since 1970; 0: not known.
    pub updated: i64,
    pub comments: u32,
    pub ci: Ci,
    pub url: String,
    /// The branch a pull request comes from, or the branch a run was on.
    pub head: String,
}

/// One CI check or job with the address of its run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub ci: Ci,
    pub url: String,
}

/// An item with everything of its first view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    pub item: Item,
    /// Markdown from the forge: untrusted, drawn only through [`text`].
    pub body: String,
    pub body_truncated: bool,
    pub created: i64,
    pub milestone: String,
    /// The whole message of a commit (its first line is the title).
    pub message: String,
    pub checks: Vec<Check>,
}

/// A comment of an issue, a pull request or a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub id: String,
    pub author: String,
    pub body: String,
    pub body_truncated: bool,
    pub created: i64,
}

/// A repository of an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    pub full_name: String,
    pub description: String,
    pub open_issues: u32,
    pub open_pulls: u32,
}

/// Which list: an account's repository and what kind of item.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ForgeRef {
    pub account: String,
    pub repo: String,
    pub kind: ItemKind,
}

impl ForgeRef {
    pub fn new(account: &str, repo: &str, kind: ItemKind) -> ForgeRef {
        ForgeRef { account: account.into(), repo: repo.into(), kind }
    }

    /// The key of the list of this reference (EXT-304): `account/repo/kind/`; it is the prefix of the key of every item of it.
    pub fn list_key(&self) -> String {
        format!("{}/{}/{}/", self.account, self.repo, self.kind.key_word())
    }

    /// The key of one item (EXT-304).
    pub fn item_key(&self, id: &str) -> String {
        format!("{}{id}", self.list_key())
    }
}

/// Which items a list shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum StateFilter {
    #[default]
    Open,
    Closed,
    All,
}

/// How several checked labels are joined: an item shows when it has at least one of them (`Or`, the default) or all of them (`And`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum LabelJoin {
    #[default]
    Or,
    And,
}

/// The filter chips and the server's search text of a list.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Filter {
    pub branch: Option<String>,
    pub state: StateFilter,
    pub mine: bool,
    pub assigned: bool,
    pub review: bool,
    pub labels: Vec<String>,
    /// How `labels` are joined (FRG-133).
    pub label_join: LabelJoin,
    /// What the server searches for (asked with Enter in the filter box).
    pub query: String,
}

/// A list as it was asked for: a page of a filtered list of a repository.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ListKey {
    pub r: ForgeRef,
    pub filter: Filter,
    pub page: u32,
}

/// One item of a list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ItemKey {
    pub r: ForgeRef,
    pub id: String,
}

/// What the window asks of the source. Every command names its account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForgeCommand {
    Branches {
        account: String,
        repo: String,
        page: u32,
    },
    /// The repositories of an account (a page).
    Repos {
        account: String,
        page: u32,
    },
    List(ListKey),
    Item(ItemKey),
    /// The next page of the comments of an item.
    Comments {
        key: ItemKey,
        page: u32,
    },
    /// The jobs of the runs of a repository (the CI state of the sidebar).
    Runs {
        account: String,
        repo: String,
    },
    /// The keys on screen (EXT-304): what the helper prefetches and keeps fresh. Empty: nothing is shown.
    View {
        visible: Vec<String>,
    },
    /// The note of an issue or a pull request (FRG-203): only after a click of Follow (`update` false), or to bring a note that is there up to date (`update` true, which
    /// never makes a note). The helper reads the item and proposes the note; the host's layout merge writes it.
    Follow {
        key: ItemKey,
        update: bool,
        /// The folder of the vault the click was made in: the note goes there or nowhere (EXT-324). None for an update.
        vault: Option<PathBuf>,
    },
}

/// What a source delivers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForgeUpdate {
    Branches {
        account: String,
        repo: String,
        page: u32,
        branches: Vec<String>,
        next_page: Option<u32>,
    },
    Repos {
        account: String,
        repos: Vec<Repo>,
    },
    List {
        key: ListKey,
        items: Vec<Item>,
        next_page: Option<u32>,
        total: Option<u64>,
        /// The forge could not filter the list itself: pages may be short and the count is not exact (FRG-141, FRG-142).
        approximate: bool,
        stale: bool,
        fetched: i64,
    },
    Item {
        key: ItemKey,
        detail: Box<Detail>,
        comments: Vec<Comment>,
        next_page: Option<u32>,
        stale: bool,
        fetched: i64,
    },
    Comments {
        key: ItemKey,
        comments: Vec<Comment>,
        next_page: Option<u32>,
    },
    /// The CI state of the latest run of a repository.
    Runs {
        account: String,
        repo: String,
        items: Vec<Item>,
    },
    /// The helper refreshed what it holds under these keys: what is shown of them is asked for again.
    Changed {
        account: String,
        keys: Vec<String>,
    },
    /// A request failed: `what` names it, `why` is one line of words.
    Failed {
        what: Failed,
        why: String,
    },
    /// The helper is running, or is not (the views show "not running" with what they have).
    Running(bool),
    /// What became of a [`ForgeCommand::Follow`]: the name the note carries in `forge-id`, or the words of why the note was not made (nothing was written to the forge).
    Followed {
        key: ItemKey,
        update: bool,
        result: Result<String, String>,
    },
}

/// What a failed request was for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    Branches { account: String, repo: String, page: u32 },
    Repos(String),
    List(ListKey),
    Item(ItemKey),
    Comments(ItemKey),
    Runs { account: String, repo: String },
}

/// A connection to the forge accounts. Both methods return at once (FRG-130): the window calls them on its drawing thread. The real source hands the command to
/// the helper and collects the answers; it calls the [`Waker`] it was made with when it has something.
pub trait ForgeSource: Send {
    fn command(&mut self, cmd: ForgeCommand);
    /// What arrived since the last call, in order.
    fn poll(&mut self) -> Vec<ForgeUpdate>;
}

/// A note under the views when the forge add-on cannot be used, with the button that opens its page (the Matrix precedent, EXT-186).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonNote {
    pub note: String,
    pub button: String,
    pub addon: String,
}

/// Seconds since 1970 of an RFC 3339 time (`2026-12-14T10:00:00Z`, also with an offset); none for a text that is not one. The source maps the protocol's times with it.
pub fn parse_time(text: &str) -> Option<i64> {
    let t = text.trim();
    let b = t.as_bytes();
    if b.len() < 20 || !t.is_ascii() || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |a: usize, z: usize| t[a..z].parse::<i64>().ok();
    let (y, m, d, h, mi, s) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    let mut rest = &t[19..];
    if rest.starts_with('.') {
        rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ if rest.len() == 6 && (rest.starts_with('+') || rest.starts_with('-')) && &rest[3..4] == ":" => {
            let sign = if rest.starts_with('-') { -1 } else { 1 };
            sign * (rest[1..3].parse::<i64>().ok()? * 3600 + rest[4..6].parse::<i64>().ok()? * 60)
        }
        _ => return None,
    };
    // days from the civil date (the proleptic Gregorian calendar)
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + s - offset)
}

/// Puts an entry into a map that holds at most `limit`: when it is full and the key is new, what it holds is dropped first (the views ask again for what they show).
/// A forge cannot make the window hold more than it has room for.
pub(crate) fn put_capped<K: std::hash::Hash + Eq, V>(map: &mut HashMap<K, V>, key: K, value: V, limit: usize) {
    if map.len() >= limit && !map.contains_key(&key) {
        map.clear();
    }
    map.insert(key, value);
}
