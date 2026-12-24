//! The requests of the forge of protocol 1.3 (#1329, EXT-301, EXT-302, EXT-303, EXT-326, EXT-327, ADR-0081): the method names, the params and answers of the reads, the typed
//! `forge/act` for the writes, `forge/act_lookup` for looking on the forge whether a write that was not answered arrived, and the notification `forge/changed`. The model is in `forge`. [`ForgeSupport`] says whether two sides agreed on the feature.
//!
//! A read is answered at once from the add-on's cache when it is warm; `stale` says the data is older than its time to live and a refresh is on its way
//! (the host hears of the result by `forge/changed`), and `fetched_at` says when the data came from the forge. `invoke` is not used for the forge.

use super::forge::*;
use super::hello::{feature, Negotiated, ProtocolVersion};
use crate::validate::{check_id, check_len, fail, Validate, ValidationError, MAX_ENTRIES};
use serde::{Deserialize, Serialize};

/// Host to add-on: the repositories of an account ([`ForgeReposParams`], answered with [`ForgeReposAnswer`]).
pub const FORGE_REPOS: &str = "forge/repos";
/// Host to add-on: a page of issues, pull requests, commits or runs ([`ForgeListParams`], answered with [`ForgeListAnswer`]).
pub const FORGE_LIST: &str = "forge/list";
/// Host to add-on: one item with its first page of comments ([`ForgeItemParams`], answered with [`ForgeItemAnswer`]).
pub const FORGE_ITEM: &str = "forge/item";
/// Host to add-on: another page of comments ([`ForgeCommentsParams`], answered with [`ForgeCommentsAnswer`]).
pub const FORGE_COMMENTS: &str = "forge/comments";
/// Host to add-on: CI runs ([`ForgeRunsParams`], answered with [`ForgeRunsAnswer`]).
pub const FORGE_RUNS: &str = "forge/runs";
/// Host to add-on: one CI run with its jobs ([`ForgeRunParams`], answered with [`ForgeRunAnswer`]; #1337).
pub const FORGE_RUN: &str = "forge/run";
/// Host to add-on: the CI statuses of a commit ([`ForgeStatusesParams`], answered with [`ForgeStatusesAnswer`]).
pub const FORGE_STATUSES: &str = "forge/statuses";
/// Host to add-on: a search on the forge's server ([`ForgeSearchParams`], answered with [`ForgeListAnswer`]).
pub const FORGE_SEARCH: &str = "forge/search";
/// Host to add-on: what is on screen now, so it prefetches that and drops the rest ([`ForgeViewParams`], answered with [`ForgeAck`]).
pub const FORGE_VIEW: &str = "forge/view";
/// Host to add-on: a write ([`ForgeActParams`], answered with [`ForgeActAnswer`]).
pub const FORGE_ACT: &str = "forge/act";
/// Host to add-on: has this write arrived on the forge? ([`ForgeActLookupParams`], answered with [`ForgeActLookupAnswer`]). It sends `GET` requests only, past the cache,
/// and needs no write permission; the host asks it after a write answered [`ForgeActResult::Unsure`] or got no answer, before the person decides to send again.
pub const FORGE_ACT_LOOKUP: &str = "forge/act_lookup";
/// Host to add-on: the end of the log of one CI job ([`ForgeJobLogParams`], answered with [`ForgeJobLogAnswer`]; #1501, EXT-416). Needs the net feature `http-tail`.
pub const FORGE_JOB_LOG: &str = "forge/job_log";
/// Add-on to host, notification: a background refresh changed data the host shows ([`ForgeChanged`]).
pub const FORGE_CHANGED: &str = "forge/changed";

/// The requests of the forge, host to add-on. Their own list: [`methods::ALL`](super::methods::ALL) is frozen. `forge/changed` is a notification and is not in it.
pub const FORGE_BRANCHES: &str = "forge/branches";
pub const FORGE_METHODS: [&str; 13] = [FORGE_BRANCHES, FORGE_REPOS, FORGE_LIST, FORGE_ITEM, FORGE_COMMENTS, FORGE_RUNS, FORGE_RUN, FORGE_STATUSES, FORGE_SEARCH, FORGE_VIEW, FORGE_ACT, FORGE_ACT_LOOKUP, FORGE_JOB_LOG];

/// The most keys of one `forge/view` or one `forge/changed`.
pub const MAX_FORGE_KEYS: usize = 1000;

/// Whether two sides agreed on the forge feature (EXT-300): it counts only when both list it **and** the negotiated version is 1.3 or higher, so a 1.2
/// peer that lists the name by mistake still gets none of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForgeSupport {
    pub forge: bool,
}

impl ForgeSupport {
    pub fn of(negotiated: &Negotiated) -> ForgeSupport {
        ForgeSupport { forge: negotiated.version >= ProtocolVersion::V1_3 && negotiated.has(feature::FORGE) }
    }
}

fn one() -> u32 {
    1
}

fn per_page() -> u32 {
    30
}

fn check_page(field: &str, page: u32) -> Result<(), ValidationError> {
    if page == 0 {
        return Err(fail(field, "is 0 (pages count from 1)"));
    }
    Ok(())
}

fn check_known_kind(field: &str, kind: ForgeItemKind) -> Result<(), ValidationError> {
    if kind == ForgeItemKind::Unknown {
        return Err(fail(field, "is a kind this side does not know"));
    }
    Ok(())
}

fn check_list<T>(field: &str, items: &[T], each: impl Fn(&T) -> Result<(), ValidationError>) -> Result<(), ValidationError> {
    check_len(field, items.len(), MAX_FORGE_PAGE)?;
    items.iter().try_for_each(each)
}

fn check_keys(field: &str, keys: &[String]) -> Result<(), ValidationError> {
    check_len(field, keys.len(), MAX_FORGE_KEYS)?;
    keys.iter().try_for_each(|k| check_forge_line(field, k, MAX_FORGE_LINE * 3, false))
}

/// The empty answer of a request the add-on took (`forge/view`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeAck {}

/// The params of `forge/repos`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeReposParams {
    pub account: String,
    #[serde(default = "one")]
    pub page: u32,
    /// Ask for these repositories by name instead of a page of the list (EXT-419): at most [`MAX_FORGE_NAMED`]. An older add-on does not know the field and answers
    /// page `page` of its list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

/// The most repositories one `forge/repos` asks for by name (EXT-419).
pub const MAX_FORGE_NAMED: usize = 30;

/// A repository that was asked for by name and is not in the answer, and why in words (EXT-419).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRepoMissing {
    pub name: String,
    pub why: String,
}

/// The answer of `forge/repos`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeReposAnswer {
    pub repos: Vec<ForgeRepo>,
    /// The next page, when there is one.
    #[serde(default)]
    pub next_page: Option<u32>,
    /// Of the repositories asked for by name, the ones that are gone or cannot be read (EXT-419). Left out when there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<ForgeRepoMissing>,
}

/// A page of repository branch names for the commit picker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgeBranchesParams {
    pub account: String,
    pub repo: String,
    pub page: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgeBranchesAnswer {
    pub branches: Vec<String>,
    pub next_page: Option<u32>,
}

impl Validate for ForgeBranchesParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.branches.account", &self.account)?;
        check_forge_repo("forge.branches.repo", &self.repo)?;
        check_page("forge.branches.page", self.page)
    }
}

impl Validate for ForgeBranchesAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list("forge.branches", &self.branches, |name| check_forge_line("forge.branch", name, MAX_FORGE_TITLE, false))
    }
}

/// Which state a list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeStateFilter {
    #[default]
    Open,
    Closed,
    All,
    #[serde(other)]
    Unknown,
}

/// How several checked labels are joined: an item shows when it has at least one of them (`or`, the default) or all of them (`and`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeLabelJoin {
    #[default]
    Or,
    And,
    #[serde(other)]
    Unknown,
}

/// What narrows a list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeListFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default)]
    pub state: ForgeStateFilter,
    /// Created by the account's user.
    #[serde(default)]
    pub mine: bool,
    /// Assigned to the account's user.
    #[serde(default)]
    pub assigned: bool,
    /// The account's user is asked to review.
    #[serde(default)]
    pub review_requested: bool,
    #[serde(default)]
    pub labels: Vec<String>,
    /// How `labels` are joined; `or` when left out.
    #[serde(default)]
    pub label_join: ForgeLabelJoin,
    /// Free text, searched on the forge.
    #[serde(default)]
    pub query: String,
}

impl ForgeListFilter {
    pub fn check(&self) -> Result<(), ValidationError> {
        if let Some(branch) = &self.branch {
            check_forge_line("forge.filter.branch", branch, MAX_FORGE_TITLE, false)?;
        }
        if self.state == ForgeStateFilter::Unknown {
            return Err(fail("forge.filter.state", "is a state this side does not know"));
        }
        if self.label_join == ForgeLabelJoin::Unknown {
            return Err(fail("forge.filter.label_join", "is a join this side does not know"));
        }
        check_len("forge.filter.labels", self.labels.len(), MAX_FORGE_LABELS)?;
        self.labels.iter().try_for_each(|l| check_forge_line("forge.filter.labels", l, MAX_FORGE_LABEL, false))?;
        check_forge_line("forge.filter.query", &self.query, MAX_FORGE_TITLE, true)
    }
}

/// The params of `forge/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeListParams {
    pub account: String,
    pub repo: String,
    pub kind: ForgeItemKind,
    #[serde(default)]
    pub filter: ForgeListFilter,
    #[serde(default = "one")]
    pub page: u32,
    /// 1 to [`MAX_FORGE_PAGE`]; 30 when left out.
    #[serde(default = "per_page")]
    pub per_page: u32,
}

/// The answer of `forge/list` and `forge/search`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeListAnswer {
    /// At most [`MAX_FORGE_PAGE`].
    pub items: Vec<ForgeItem>,
    #[serde(default)]
    pub next_page: Option<u32>,
    /// The whole count, when the forge says it.
    #[serde(default)]
    pub total: Option<u64>,
    /// The data is older than its time to live; a refresh is on its way and `forge/changed` follows.
    #[serde(default)]
    pub stale: bool,
    /// RFC 3339: when the data came from the forge.
    #[serde(default)]
    pub fetched_at: String,
    /// The forge could not filter this list itself (a label join it lacks, FRG-141, FRG-142): the add-on did it, so a page may be short and `total` is not exact.
    #[serde(default)]
    pub approximate: bool,
}

/// The params of `forge/item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeItemParams {
    pub account: String,
    pub repo: String,
    pub kind: ForgeItemKind,
    /// The number, the sha or the run id.
    pub id: String,
}

/// The answer of `forge/item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeItemAnswer {
    pub detail: ForgeItemDetail,
    /// The first page of the comments.
    #[serde(default)]
    pub comments: Vec<ForgeComment>,
    #[serde(default)]
    pub comments_next_page: Option<u32>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub fetched_at: String,
}

/// The params of `forge/comments`: the same item as `forge/item`, another page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeCommentsParams {
    pub account: String,
    pub repo: String,
    pub kind: ForgeItemKind,
    pub id: String,
    #[serde(default = "one")]
    pub page: u32,
}

/// The answer of `forge/comments`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeCommentsAnswer {
    pub comments: Vec<ForgeComment>,
    #[serde(default)]
    pub next_page: Option<u32>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub fetched_at: String,
}

/// The params of `forge/runs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRunsParams {
    pub account: String,
    pub repo: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default = "one")]
    pub page: u32,
}

/// The answer of `forge/runs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRunsAnswer {
    pub runs: Vec<ForgeRun>,
    #[serde(default)]
    pub next_page: Option<u32>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub fetched_at: String,
}

/// Whether a page number stands for the first page, which is not written (an older add-on knows none).
fn is_first_page(page: &u32) -> bool {
    *page <= 1
}

/// The params of `forge/run`: one run of a repository by its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRunParams {
    pub account: String,
    pub repo: String,
    pub id: String,
    /// Which page of the jobs or statuses (FRG-237): 0 and 1 are the first one.
    #[serde(default, skip_serializing_if = "is_first_page")]
    pub page: u32,
}

/// The answer of `forge/run`: the run with its jobs (the latest attempt of each).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRunAnswer {
    pub run: ForgeRun,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub fetched_at: String,
    /// The next page of the jobs or statuses, when the forge has more (FRG-237).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_page: Option<u32>,
}

/// The params of `forge/statuses`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeStatusesParams {
    pub account: String,
    pub repo: String,
    pub sha: String,
    /// Which page of the jobs or statuses (FRG-237): 0 and 1 are the first one.
    #[serde(default, skip_serializing_if = "is_first_page")]
    pub page: u32,
}

/// The answer of `forge/statuses`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeStatusesAnswer {
    /// The state of the commit as a whole.
    #[serde(default)]
    pub state: ForgeCiState,
    pub statuses: Vec<ForgeCommitStatus>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub fetched_at: String,
    /// The next page of the jobs or statuses, when the forge has more (FRG-237).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_page: Option<u32>,
}

/// The params of `forge/search`: answered with a [`ForgeListAnswer`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeSearchParams {
    pub account: String,
    pub query: String,
    /// Only this kind, when given.
    #[serde(default)]
    pub kind: Option<ForgeItemKind>,
    #[serde(default = "one")]
    pub page: u32,
}

/// The params of `forge/view`: the keys ([`forge_key`]) of what the window shows now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeViewParams {
    pub visible: Vec<String>,
}

/// The notification `forge/changed`: these keys were refreshed in the background and the host should ask again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeChanged {
    pub account: String,
    pub keys: Vec<String>,
}

/// Which state an issue or a pull request is set to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeOpenState {
    Open,
    Closed,
    #[serde(other)]
    Unknown,
}

/// What a reaction is put on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ForgeTarget {
    /// The issue or pull request itself.
    Item { kind: ForgeItemKind, number: u64 },
    /// A comment of it (`number` is needed by GitLab).
    Comment { kind: ForgeItemKind, number: u64, id: String },
    #[serde(other)]
    Unknown,
}

/// A write (`forge/act`). The host shows what goes out and sends it only after the person confirmed (FRG rows of the host); an account without write
/// permission is refused by the add-on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ForgeAction {
    Comment {
        repo: String,
        kind: ForgeItemKind,
        number: u64,
        body: String,
    },
    React {
        repo: String,
        target: ForgeTarget,
        content: String,
        #[serde(default)]
        remove: bool,
    },
    CreateIssue {
        repo: String,
        title: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        labels: Vec<String>,
    },
    SetState {
        repo: String,
        kind: ForgeItemKind,
        number: u64,
        state: ForgeOpenState,
    },
    CreatePull {
        repo: String,
        head: String,
        base: String,
        title: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        draft: bool,
    },
    SetLabels {
        repo: String,
        kind: ForgeItemKind,
        number: u64,
        labels: Vec<String>,
    },
    #[serde(other)]
    Unknown,
}

/// The params of `forge/act`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeActParams {
    pub account: String,
    pub action: ForgeAction,
}

/// What a write gave back. Exactly one of three things happened, and the host never has to guess which:
///
/// - **done** (`Item`, `Comment`, `Reactions`): the forge took the write and this is what it says is there now;
/// - **`Refused`**: it is certain that the forge changed nothing (the account may not write, the action is not well formed, the forge answered with a 4xx or a
///   redirect, the host refused the request before it left, or a read the write needed first failed). Sending the same write again is safe;
/// - **`Unsure`**: the request may have reached the forge and the add-on does not know whether it changed anything (a network error after the request left, a
///   5xx, an answer of 2xx that cannot be read). The write is never repeated by the add-on; the person decides after `forge/act_lookup`.
///
/// A reader that cannot tell which of these it got (`Unknown`, an answer that does not parse, an error of the request, a timeout, a helper that ended) must treat it as
/// `Unsure`, never as `Refused`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ForgeActResult {
    /// The new or changed issue or pull request (`create_issue`, `create_pull`, `set_state`, `set_labels`), as the forge returned it.
    Item { item: ForgeItem },
    /// The new comment (`comment`), as the forge returned it.
    Comment { comment: ForgeComment },
    /// The reactions that are on the target now (`react`), `mine` set for those of the account's own user.
    Reactions { reactions: Vec<ForgeReaction> },
    /// Nothing was changed on the forge. `message` is the reason in words for the person: one line, at most [`MAX_FORGE_MESSAGE`] characters, with the forge's own
    /// words cleaned.
    Refused { message: String },
    /// The write may have been made. `message` says what is not known, in one line of at most [`MAX_FORGE_MESSAGE`] characters.
    Unsure { message: String },
    #[serde(other)]
    Unknown,
}

/// The answer of `forge/act`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeActAnswer {
    pub result: ForgeActResult,
}

/// The params of `forge/act_lookup` (EXT-327): look on the forge for what `action` would have made, by the account's own login.
///
/// What counts as found, per action: `comment`: a comment of the account's user on that item with the same text; `create_issue`: an issue of the user with the same title
/// and body; `create_pull`: an open pull request of the user with the same head, base and title; `set_state`, `set_labels` and `react`: the item already is in the wanted
/// state (closed or open, exactly these labels, the reaction there or gone). Texts are compared as the forge has them, after both sides had their line ends made `\n` and the
/// white space at the end of a line and of the text taken off. Only what was made at or after `since` counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeActLookupParams {
    pub account: String,
    /// The write that was not answered, exactly as it was sent to `forge/act`.
    pub action: ForgeAction,
    /// RFC 3339, not empty: the earliest time the write can have been made. The host sends the time of the first press of Send minus 10 minutes (clocks differ).
    pub since: String,
}

/// The answer of `forge/act_lookup`: an answer at all means the add-on looked through everything it was meant to. A search that could not be finished (a failed
/// request, more pages than the add-on follows) is an ordinary error of the request, which means "still not known", never `found: null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeActLookupAnswer {
    /// What was found, as `forge/act` would have answered it (`Item`, `Comment` or `Reactions`); `None`: it is not there.
    #[serde(default)]
    pub found: Option<ForgeActResult>,
    /// RFC 3339, not empty: when the add-on looked.
    pub checked_at: String,
}

/// The params of `forge/job_log` (EXT-416): the end of the log of one job of a run. The add-on asks the forge once, keeps nothing and does not retry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeJobLogParams {
    pub account: String,
    pub repo: String,
    /// The job's number, as [`ForgeJob::id`] gave it: digits.
    pub job: String,
}

/// The answer of `forge/job_log` (EXT-416): at most [`MAX_JOB_LOG_LINES`] lines of at most [`MAX_JOB_LOG_LINE`] characters, the last ones of the log, as plain text.
/// A log can hold a secret, so `Debug` shows counts only.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeJobLogAnswer {
    pub lines: Vec<String>,
    /// Anything before the lines, or in them, was left out.
    #[serde(default)]
    pub cut: bool,
    /// The length of the whole log in bytes.
    #[serde(default)]
    pub bytes: u64,
}

impl std::fmt::Debug for ForgeJobLogAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ForgeJobLogAnswer").field("lines", &self.lines.len()).field("cut", &self.cut).field("bytes", &self.bytes).finish()
    }
}

fn check_issue_or_pull(field: &str, kind: ForgeItemKind) -> Result<(), ValidationError> {
    if !matches!(kind, ForgeItemKind::Issue | ForgeItemKind::Pull) {
        return Err(fail(field, "is not an issue or a pull request"));
    }
    Ok(())
}

fn check_label_names(field: &str, labels: &[String]) -> Result<(), ValidationError> {
    check_len(field, labels.len(), MAX_FORGE_LABELS)?;
    labels.iter().try_for_each(|l| check_forge_line(field, l, MAX_FORGE_LABEL, false))
}

fn check_target(target: &ForgeTarget) -> Result<(), ValidationError> {
    match target {
        ForgeTarget::Item { kind, .. } => check_issue_or_pull("forge.act.target.kind", *kind),
        ForgeTarget::Comment { kind, id, .. } => {
            check_issue_or_pull("forge.act.target.kind", *kind)?;
            check_id("forge.act.target.id", id)
        }
        ForgeTarget::Unknown => Err(fail("forge.act.target", "is a target this side does not know")),
    }
}

impl ForgeAction {
    pub fn check(&self) -> Result<(), ValidationError> {
        match self {
            ForgeAction::Comment { repo, kind, body, .. } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_issue_or_pull("forge.act.kind", *kind)?;
                check_nonempty_body("forge.act.body", body)
            }
            ForgeAction::React { repo, target, content, .. } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_target(target)?;
                if !FORGE_REACTIONS.contains(&content.as_str()) {
                    return Err(fail("forge.act.content", "is not one of the reactions of the forge feature"));
                }
                Ok(())
            }
            ForgeAction::CreateIssue { repo, title, body, labels } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_forge_line("forge.act.title", title, MAX_FORGE_TITLE, false)?;
                check_forge_body("forge.act.body", body, MAX_FORGE_BODY)?;
                check_label_names("forge.act.labels", labels)
            }
            ForgeAction::SetState { repo, kind, state, .. } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_issue_or_pull("forge.act.kind", *kind)?;
                if *state == ForgeOpenState::Unknown {
                    return Err(fail("forge.act.state", "is a state this side does not know"));
                }
                Ok(())
            }
            ForgeAction::CreatePull { repo, head, base, title, body, .. } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_forge_line("forge.act.head", head, MAX_FORGE_LINE, false)?;
                check_forge_line("forge.act.base", base, MAX_FORGE_LINE, false)?;
                check_forge_line("forge.act.title", title, MAX_FORGE_TITLE, false)?;
                check_forge_body("forge.act.body", body, MAX_FORGE_BODY)
            }
            ForgeAction::SetLabels { repo, kind, labels, .. } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_issue_or_pull("forge.act.kind", *kind)?;
                check_label_names("forge.act.labels", labels)
            }
            ForgeAction::Unknown => Err(fail("forge.act.type", "is an action this side does not know")),
        }
    }
}

fn check_nonempty_body(field: &str, body: &str) -> Result<(), ValidationError> {
    if body.trim().is_empty() {
        return Err(fail(field, "is empty"));
    }
    check_forge_body(field, body, MAX_FORGE_BODY)
}

impl ForgeActResult {
    pub fn check(&self) -> Result<(), ValidationError> {
        match self {
            ForgeActResult::Refused { message } | ForgeActResult::Unsure { message } => check_forge_line("forge.act.message", message, MAX_FORGE_MESSAGE, false),
            ForgeActResult::Item { item } => item.check(),
            ForgeActResult::Comment { comment } => comment.check(),
            ForgeActResult::Reactions { reactions } => {
                check_len("forge.act.reactions", reactions.len(), MAX_FORGE_REACTIONS)?;
                reactions.iter().try_for_each(ForgeReaction::check)
            }
            ForgeActResult::Unknown => Ok(()),
        }
    }
}

impl Validate for ForgeReposParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.repos.account", &self.account)?;
        check_len("forge.repos.names", self.names.len(), MAX_FORGE_NAMED)?;
        self.names.iter().try_for_each(|n| check_forge_repo("forge.repos.names", n))?;
        check_page("forge.repos.page", self.page)
    }
}

impl Validate for ForgeReposAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list("forge.repos", &self.repos, ForgeRepo::check)?;
        check_list("forge.repos.missing", &self.missing, |m| {
            check_forge_repo("forge.repos.missing", &m.name)?;
            check_forge_line("forge.repos.missing.why", &m.why, MAX_FORGE_MESSAGE, false)
        })
    }
}

impl Validate for ForgeListParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.list.account", &self.account)?;
        check_forge_repo("forge.list.repo", &self.repo)?;
        check_known_kind("forge.list.kind", self.kind)?;
        check_page("forge.list.page", self.page)?;
        if self.per_page == 0 || self.per_page as usize > MAX_FORGE_PAGE {
            return Err(fail("forge.list.per_page", format!("is not 1 to {MAX_FORGE_PAGE}")));
        }
        self.filter.check()
    }
}

impl Validate for ForgeListAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list("forge.list.items", &self.items, ForgeItem::check)?;
        check_forge_time("forge.list.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeItemParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.item.account", &self.account)?;
        check_forge_repo("forge.item.repo", &self.repo)?;
        check_known_kind("forge.item.kind", self.kind)?;
        check_id("forge.item.id", &self.id)
    }
}

impl Validate for ForgeItemAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        self.detail.check()?;
        check_list("forge.item.comments", &self.comments, ForgeComment::check)?;
        check_forge_time("forge.item.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeCommentsParams {
    fn validate(&self) -> Result<(), ValidationError> {
        ForgeItemParams { account: self.account.clone(), repo: self.repo.clone(), kind: self.kind, id: self.id.clone() }.validate()?;
        check_page("forge.comments.page", self.page)
    }
}

impl Validate for ForgeCommentsAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list("forge.comments", &self.comments, ForgeComment::check)?;
        check_forge_time("forge.comments.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeRunsParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.runs.account", &self.account)?;
        check_forge_repo("forge.runs.repo", &self.repo)?;
        check_forge_line("forge.runs.branch", self.branch.as_deref().unwrap_or(""), MAX_FORGE_LINE, true)?;
        check_page("forge.runs.page", self.page)
    }
}

impl Validate for ForgeRunsAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list("forge.runs", &self.runs, ForgeRun::check)?;
        check_forge_time("forge.runs.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeRunParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.run.account", &self.account)?;
        check_forge_repo("forge.run.repo", &self.repo)?;
        check_id("forge.run.id", &self.id)
    }
}

impl Validate for ForgeRunAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        self.run.check()?;
        check_forge_time("forge.run.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeStatusesParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.statuses.account", &self.account)?;
        check_forge_repo("forge.statuses.repo", &self.repo)?;
        check_id("forge.statuses.sha", &self.sha)
    }
}

impl Validate for ForgeStatusesAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_len("forge.statuses", self.statuses.len(), MAX_ENTRIES)?;
        self.statuses.iter().try_for_each(ForgeCommitStatus::check)?;
        check_forge_time("forge.statuses.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeSearchParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.search.account", &self.account)?;
        check_forge_line("forge.search.query", &self.query, MAX_FORGE_TITLE, false)?;
        if let Some(k) = self.kind {
            check_known_kind("forge.search.kind", k)?;
        }
        check_page("forge.search.page", self.page)
    }
}

impl Validate for ForgeViewParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_keys("forge.view.visible", &self.visible)
    }
}

impl Validate for ForgeChanged {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.changed.account", &self.account)?;
        check_keys("forge.changed.keys", &self.keys)
    }
}

impl Validate for ForgeActParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.act.account", &self.account)?;
        self.action.check()
    }
}

impl Validate for ForgeActAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        self.result.check()
    }
}

impl Validate for ForgeActLookupParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.act_lookup.account", &self.account)?;
        self.action.check()?;
        if self.since.is_empty() {
            return Err(fail("forge.act_lookup.since", "is empty"));
        }
        check_forge_time("forge.act_lookup.since", &self.since)
    }
}

impl Validate for ForgeJobLogParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.job_log.account", &self.account)?;
        check_forge_repo("forge.job_log.repo", &self.repo)?;
        check_job_id("forge.job_log.job", &self.job, false)
    }
}

impl Validate for ForgeJobLogAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_len("forge.job_log.lines", self.lines.len(), MAX_JOB_LOG_LINES)?;
        self.lines.iter().try_for_each(|l| check_log_line("forge.job_log.lines", l, MAX_JOB_LOG_LINE))
    }
}

impl Validate for ForgeActLookupAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        if let Some(found) = &self.found {
            if matches!(found, ForgeActResult::Refused { .. } | ForgeActResult::Unsure { .. }) {
                return Err(fail("forge.act_lookup.found", "is a refusal or an unsure write, not something that was found"));
            }
            found.check()?;
        }
        if self.checked_at.is_empty() {
            return Err(fail("forge.act_lookup.checked_at", "is empty"));
        }
        check_forge_time("forge.act_lookup.checked_at", &self.checked_at)
    }
}

#[cfg(test)]
#[path = "forge_tests.rs"]
mod tests;
