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
//! - `view`: the tab (the tree, the list and the detail pane); `nav`: the drawing of the tree; `tree`: its model; `list`, `detail`: their drawing.
//! - `composer`: the writes (FRG-180 to FRG-187): the boxes for a comment, a new issue and a new pull request, the one-line confirms, the reactions, the preview and
//!   the outcomes. `drafts`: the file of unsent texts. `secret`: the warning for text that looks like a token.
//! - `index`: the typed, immutable snapshot of the index of the add-on (FRG-212); `search`: `g:` offline and the state machine of the server search (FRG-202); `completion`: the
//!   rows of `[[g ` and the Markdown link a pick writes (FRG-204); `chip`: the chips of forge addresses in notes (FRG-206).
//! - `ci`: what the window knows of CI by commit, the rows that are asked for their checks one at a time, and the 10 s clock of what is going on (FRG-230, FRG-232, FRG-235, FRG-236).
//! - `fake`: the made-up source.

pub mod chip;
#[cfg(test)]
mod chip_tests;
pub mod ci;
#[cfg(test)]
mod ci_tests;
pub mod completion;
#[cfg(test)]
mod completion_tests;
pub mod composer;
#[cfg(test)]
mod composer_tests;
pub mod detail;
#[cfg(test)]
mod detail_tests;
pub mod drafts;
#[cfg(test)]
mod drafts_tests;
pub mod fake;
#[cfg(test)]
mod fake_tests;
#[cfg(test)]
mod favourite_tests;
pub mod follow;
#[cfg(test)]
mod follow_tests;
pub mod index;
#[cfg(test)]
pub(crate) mod index_tests;
pub mod job_log;
#[cfg(test)]
mod job_log_tests;
pub mod list;
#[cfg(test)]
mod list_tests;
pub mod nav;
#[cfg(test)]
mod nav_tests;
pub mod search;
#[cfg(test)]
mod search_tests;
pub mod secret;
#[cfg(test)]
mod source_tests;
pub mod state;
#[cfg(test)]
pub(crate) mod testkit;
pub mod text;
#[cfg(test)]
mod text_tests;
pub mod tree;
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
    /// The repositories the person follows (`owner/name`), shown first in the forge tree.
    pub repos: Vec<String>,
    /// The account may write (FRG-007): off by default; without it there is no composer and no write button.
    pub write: bool,
}

/// What a list or a key is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    #[default]
    Issue,
    Pull,
    Commit,
    Run,
}

impl ItemKind {
    /// The word of the cache key (EXT-304).
    pub fn key_word(self) -> &'static str {
        match self {
            ItemKind::Issue => "issue",
            ItemKind::Pull => "pull",
            ItemKind::Commit => "commit",
            ItemKind::Run => "run",
        }
    }

    /// The translated name of the list (the tree's leaf and the tab).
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
    /// The commit of the row whose CI is asked for (FRG-230): a pull request's head, a run's commit; empty when the forge gave none (a commit is its own `id`).
    pub sha: String,
    /// How long a run took, in seconds: none while it is going on or when the forge does not say.
    pub duration_s: Option<u64>,
}

/// One CI check or job with the address of its run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub ci: Ci,
    pub url: String,
    /// The forge's number of the job, in digits, when the check is a job of a run whose log can be asked for (FRG-234); empty for any other check.
    pub job: String,
}

/// The end of the log of one job as the source delivers it (FRG-234): plain lines, at most 200 of at most 500 characters, and whether anything was left out. **A log is
/// untrusted text and can hold a secret:** it is held in memory only, drawn as plain text only, and its `Debug` output names no line, only how many there are.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct JobLog {
    pub lines: Vec<String>,
    /// Anything before the lines, or in them, was left out: the window says that this is only the end.
    pub cut: bool,
    /// The length of the whole log in bytes.
    pub bytes: u64,
}

impl std::fmt::Debug for JobLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JobLog").field("lines", &self.lines.len()).field("cut", &self.cut).field("bytes", &self.bytes).finish()
    }
}

/// How many reacted with one emoji (one of the eight of the forge feature, or one a forge sent), and whether the account's own user did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub content: String,
    pub count: u32,
    pub mine: bool,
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
    /// The files a commit changed; none: not known.
    pub files: Option<u32>,
    pub checks: Vec<Check>,
    pub reactions: Vec<Reaction>,
}

/// A comment of an issue, a pull request or a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub id: String,
    pub author: String,
    pub body: String,
    pub body_truncated: bool,
    pub created: i64,
    pub reactions: Vec<Reaction>,
}

/// A repository of an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    pub full_name: String,
    pub description: String,
    /// The open issues; none: the add-on does not know (yet), and nothing is drawn (#1417).
    pub open_issues: Option<u32>,
    /// The open pull requests, with the same meaning of none.
    pub open_pulls: Option<u32>,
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
    /// Repositories of an account by name: its favourites (FRG-292).
    Favourites {
        account: String,
        names: Vec<String>,
    },
    List(ListKey),
    Item(ItemKey),
    /// The next page of the comments of an item.
    Comments {
        key: ItemKey,
        page: u32,
    },
    /// A further page of the jobs of a run (FRG-237).
    Jobs {
        key: ItemKey,
        page: u32,
    },
    /// A further page of the checks of a commit (FRG-237).
    MoreChecks {
        account: String,
        repo: String,
        sha: String,
        page: u32,
    },
    /// The jobs of the runs of a repository (the CI state of the forge tree).
    Runs {
        account: String,
        repo: String,
    },
    /// The checks of a commit (a pull request's head, a commit of a list): its CI state and one entry for each check (FRG-236).
    Checks {
        account: String,
        repo: String,
        sha: String,
    },
    /// The end of the log of one job of a run (FRG-234): only after a click on the job's button, and one request for each click.
    JobLog {
        key: ItemKey,
        job: String,
    },
    /// The keys on screen (EXT-304): what the helper prefetches and keeps fresh. Empty: nothing is shown.
    View {
        visible: Vec<String>,
    },
    /// A write (FRG-180). `send` is the number of this press of Send: its outcome comes back as [`ForgeUpdate::Acted`] with the same number, and it is never sent again
    /// by the source, whatever happens (FRG-183).
    Act {
        send: u64,
        account: String,
        act: Act,
    },
    /// Looks on the forge for what `act` would have made (EXT-327), after an outcome that was not known; `since` is seconds since 1970 (the first press minus ten minutes).
    ActLookup {
        send: u64,
        account: String,
        act: Act,
        since: i64,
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
        page: u32,
        repos: Vec<Repo>,
        next_page: Option<u32>,
    },
    /// The answer to [`ForgeCommand::Favourites`]: the repositories that are there, and the ones that are not, with why (FRG-292). A name in neither was not answered.
    Favourites {
        account: String,
        names: Vec<String>,
        repos: Vec<Repo>,
        missing: Vec<(String, String)>,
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
    /// The checks of a commit and its state as a whole.
    Checks {
        account: String,
        repo: String,
        sha: String,
        state: Ci,
        checks: Vec<Check>,
        /// The next page of the checks, when the forge has more.
        next_page: Option<u32>,
    },
    /// The answer to [`ForgeCommand::Jobs`].
    Jobs {
        key: ItemKey,
        page: u32,
        checks: Vec<Check>,
        next_page: Option<u32>,
    },
    /// The answer to [`ForgeCommand::MoreChecks`].
    MoreChecks {
        account: String,
        repo: String,
        sha: String,
        page: u32,
        checks: Vec<Check>,
        next_page: Option<u32>,
    },
    /// The end of the log of job `job` of the run `key` (FRG-234).
    JobLog {
        key: ItemKey,
        job: String,
        log: JobLog,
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
    /// The forge answered, but with more than Shale takes (FRG-280): `what` names the request.
    TooBig(Failed),
    /// The helper is running, or is not (the views show "not running" with what they have).
    Running(bool),
    /// What became of the write of press `send` (FRG-183, FRG-185): exactly one of done, refused (nothing changed) and not known.
    Acted {
        send: u64,
        outcome: ActOutcome,
    },
    /// What the look of an [`ForgeCommand::ActLookup`] found.
    Looked {
        send: u64,
        found: Lookup,
    },
    /// What became of a [`ForgeCommand::Follow`]: the name the note carries in `forge-id`, or the words of why the note was not made (nothing was written to the forge).
    Followed {
        key: ItemKey,
        update: bool,
        result: Result<String, String>,
    },
}

/// A write the person asked for, in plain types. Its `Debug` names the action and the repository and never the text.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Act {
    Comment {
        repo: String,
        kind: ItemKind,
        number: u64,
        body: String,
    },
    /// A reaction on an item, or (with `comment`) on one of its comments; `remove` takes the account's own back.
    React {
        repo: String,
        kind: ItemKind,
        number: u64,
        comment: Option<String>,
        content: String,
        remove: bool,
    },
    CreateIssue {
        repo: String,
        title: String,
        body: String,
        labels: Vec<String>,
    },
    CreatePull {
        repo: String,
        head: String,
        base: String,
        title: String,
        body: String,
        draft: bool,
    },
    SetState {
        repo: String,
        kind: ItemKind,
        number: u64,
        open: bool,
    },
    SetLabels {
        repo: String,
        kind: ItemKind,
        number: u64,
        labels: Vec<String>,
    },
}

impl Act {
    pub fn repo(&self) -> &str {
        match self {
            Act::Comment { repo, .. } | Act::React { repo, .. } | Act::CreateIssue { repo, .. } | Act::CreatePull { repo, .. } | Act::SetState { repo, .. } | Act::SetLabels { repo, .. } => repo,
        }
    }

    /// The word of the action (no text of the person in it).
    pub fn name(&self) -> &'static str {
        match self {
            Act::Comment { .. } => "comment",
            Act::React { .. } => "react",
            Act::CreateIssue { .. } => "create_issue",
            Act::CreatePull { .. } => "create_pull",
            Act::SetState { .. } => "set_state",
            Act::SetLabels { .. } => "set_labels",
        }
    }

    /// The item an action is about: its kind and number (none for a new issue or pull request).
    pub fn item(&self) -> Option<(ItemKind, u64)> {
        match self {
            Act::Comment { kind, number, .. } | Act::React { kind, number, .. } | Act::SetState { kind, number, .. } | Act::SetLabels { kind, number, .. } => Some((*kind, *number)),
            Act::CreateIssue { .. } | Act::CreatePull { .. } => None,
        }
    }
}

impl std::fmt::Debug for Act {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Act::{}({})", self.name(), self.repo())
    }
}

/// What the forge returned for a write that was done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    /// The new or changed issue or pull request.
    Item(Item),
    /// The new comment.
    Comment(Comment),
    /// The reactions that are on the target now.
    Reactions(Vec<Reaction>),
}

/// What became of a write. Only a typed refusal is `Refused`; everything that is not known is `Unsure` (FRG-183).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActOutcome {
    Done(Done),
    /// Certain that nothing changed on the forge; the words are the forge's, made safe.
    Refused(String),
    /// The write may have been made; the words say what is not known.
    Unsure(String),
}

/// What the look for a write that was not answered found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Found(Done),
    NotFound,
    /// The look itself failed: it is still not known.
    Failed(String),
}

/// What a failed request was for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    Branches {
        account: String,
        repo: String,
        page: u32,
    },
    Repos {
        account: String,
        page: u32,
    },
    Favourites {
        account: String,
        names: Vec<String>,
    },
    List(ListKey),
    Item(ItemKey),
    Comments(ItemKey),
    /// A further page of the jobs of a run.
    Jobs(ItemKey),
    /// A further page of the checks of a commit.
    MoreChecks {
        account: String,
        repo: String,
        sha: String,
    },
    Runs {
        account: String,
        repo: String,
    },
    Checks {
        account: String,
        repo: String,
        sha: String,
    },
    /// The log of job `job` of the run `key` could not be had.
    JobLog {
        key: ItemKey,
        job: String,
    },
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

/// `2026-12-14T10:00:00Z` for seconds since 1970 (the inverse of [`parse_time`]).
pub fn rfc3339(secs: i64) -> String {
    let (y, m, d) = crate::time::civil_from_days(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s % 3600 / 60, s % 60)
}

/// Puts an entry into a map that holds at most `limit`: when it is full and the key is new, what it holds is dropped first (the views ask again for what they show).
/// A forge cannot make the window hold more than it has room for.
pub(crate) fn put_capped<K: std::hash::Hash + Eq, V>(map: &mut HashMap<K, V>, key: K, value: V, limit: usize) {
    if map.len() >= limit && !map.contains_key(&key) {
        map.clear();
    }
    map.insert(key, value);
}
