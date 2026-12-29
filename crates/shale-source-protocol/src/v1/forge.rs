//! The forge model of protocol 1.3 (#1329, EXT-300, ADR-0081): repositories, issues, pull requests, commits and CI runs of GitHub, Gitea, Forgejo and GitLab
//! as plain serde types with no I/O. Ids are strings, times are RFC 3339 strings, and every enum has an `Unknown` arm, so a newer add-on never stops an older
//! host (EXT-004). Every string comes from a forge and is untrusted: each type has a `check` that caps the lengths and refuses control and bidi characters in a
//! one-line field (EXT-301). The requests and answers are in `forge_req`. Belongs to the protocol feature `forge` ([`super::feature::FORGE`]).

use crate::validate::{check_id, check_len, fail, ValidationError};
use serde::{Deserialize, Serialize};

/// The error code of a forge request whose answer is too big for the add-on to take (FRG-280): the forge did answer, so the host says
/// that, and not that it did not.
pub const ANSWER_TOO_BIG: i64 = -32011;

/// The longest title of an issue, a pull request or a milestone, in characters.
pub const MAX_FORGE_TITLE: usize = 512;
/// The longest label, in characters.
pub const MAX_FORGE_LABEL: usize = 64;
/// The longest one-line field that is not a title (a name, a branch, a login, a context), in characters.
pub const MAX_FORGE_LINE: usize = 256;
/// The longest message of a refused or unsure write (`ForgeActResult`), in characters.
pub const MAX_FORGE_MESSAGE: usize = 1000;
/// The longest address, in bytes.
pub const MAX_FORGE_URL: usize = 2048;
/// The longest body of an item or a comment in an answer, in bytes (256 KiB). A longer body is cut and `body_truncated` is set.
pub const MAX_FORGE_BODY: usize = 256 * 1024;
/// The most entries of one list answer (items, repositories, comments, runs, statuses).
pub const MAX_FORGE_PAGE: usize = 100;
/// The most labels of one item.
pub const MAX_FORGE_LABELS: usize = 100;
/// The most assignees of one item.
pub const MAX_FORGE_ASSIGNEES: usize = 32;
/// The most reactions (kinds) of one item or comment.
pub const MAX_FORGE_REACTIONS: usize = 16;
/// The most jobs of one run.
pub const MAX_FORGE_JOBS: usize = 256;
/// The most lines of the answer of `forge/job_log` (EXT-416): the last ones of the log.
pub const MAX_JOB_LOG_LINES: usize = 200;
/// The most characters of one line of the answer of `forge/job_log` (EXT-416).
pub const MAX_JOB_LOG_LINE: usize = 500;
/// The most digits of a job id (EXT-416).
pub const MAX_JOB_ID_DIGITS: usize = 20;

/// The reactions every forge of the add-on takes: GitHub's set (Gitea, Forgejo and GitLab have these as emoji of the same names).
pub const FORGE_REACTIONS: [&str; 8] = ["+1", "-1", "laugh", "hooray", "confused", "heart", "rocket", "eyes"];

/// Which characters a bidirectional override or isolate is (they let a text look like another one).
fn is_bidi(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Whether a character is invisible and does not reorder text by itself: the zero-width characters and the byte order mark. (The bidi characters are [`is_bidi`].)
fn is_zero_width(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}')
}

/// A line of a job log (EXT-416): at most `max` characters, no control, bidi or zero-width character (not even a tab or a carriage return). It may be empty.
/// The error names the field and the rule, never the text.
pub fn check_log_line(field: &str, text: &str, max: usize) -> Result<(), ValidationError> {
    if text.len() > max.saturating_mul(4) || text.chars().count() > max {
        return Err(fail(field, format!("is longer than {max} characters")));
    }
    if text.chars().any(|c| c.is_control() || is_bidi(c) || is_zero_width(c)) {
        return Err(fail(field, "has a control, bidi or zero-width character"));
    }
    Ok(())
}

/// A one-line field: at most `max` characters, no control character, no bidi override or isolate. `empty_ok` lets it be empty.
pub fn check_forge_line(field: &str, text: &str, max: usize, empty_ok: bool) -> Result<(), ValidationError> {
    if text.is_empty() {
        return if empty_ok { Ok(()) } else { Err(fail(field, "is empty")) };
    }
    if text.len() > max.saturating_mul(4) || text.chars().count() > max {
        return Err(fail(field, format!("is longer than {max} characters")));
    }
    if text.chars().any(|c| c.is_control() || is_bidi(c)) {
        return Err(fail(field, "has a control or bidi character"));
    }
    Ok(())
}

/// A body: at most `max` bytes, no control character but the line break, the carriage return and the tab. Bidi characters are the host's `remote_text`.
pub fn check_forge_body(field: &str, text: &str, max: usize) -> Result<(), ValidationError> {
    if text.len() > max {
        return Err(fail(field, format!("is longer than {max} bytes")));
    }
    if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err(fail(field, "has a control character"));
    }
    Ok(())
}

/// Cuts a body to [`MAX_FORGE_BODY`] bytes at a character boundary; the flag says whether it was cut.
pub fn cap_forge_body(text: &str) -> (&str, bool) {
    if text.len() <= MAX_FORGE_BODY {
        return (text, false);
    }
    let mut end = MAX_FORGE_BODY;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

/// An address: empty, or `http` or `https` with no control character. (Whether the host may open it is the host's `check_url`.)
pub fn check_forge_url(field: &str, url: &str) -> Result<(), ValidationError> {
    if url.is_empty() {
        return Ok(());
    }
    if url.len() > MAX_FORGE_URL || url.chars().any(|c| c.is_control() || c.is_whitespace() || is_bidi(c)) {
        return Err(fail(field, "is too long or has a control, space or bidi character"));
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(fail(field, "is not an http or https address"));
    }
    Ok(())
}

/// A time: empty, or an RFC 3339 date and time (`2026-12-14T10:00:00Z`; the shape is checked, not the calendar).
pub fn check_forge_time(field: &str, time: &str) -> Result<(), ValidationError> {
    if time.is_empty() {
        return Ok(());
    }
    let b = time.as_bytes();
    let shape = b.len() >= 20 && b.len() <= 40 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' && b[16] == b':';
    if !shape || !time.is_ascii() || time.bytes().any(|c| c.is_ascii_control()) {
        return Err(fail(field, "is not an RFC 3339 time"));
    }
    Ok(())
}

/// A repository's full name (`owner/name`, or `group/sub/name` on GitLab): no space, no control character.
pub fn check_forge_repo(field: &str, repo: &str) -> Result<(), ValidationError> {
    check_forge_line(field, repo, MAX_FORGE_LINE, false)?;
    if repo.chars().any(char::is_whitespace) {
        return Err(fail(field, "has a space"));
    }
    Ok(())
}

/// A commit id: empty, or 7 to 64 hex digits (a short or a whole sha).
pub fn check_forge_sha(field: &str, sha: &str) -> Result<(), ValidationError> {
    if sha.is_empty() || ((7..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Ok(());
    }
    Err(fail(field, "is not a commit id of 7 to 64 hex digits"))
}

/// A cache key shared by both sides (EXT-304): `account/repo/kind/id`. A list uses the empty id (`a/o/n/issue/`), so that dropping a prefix drops
/// the list and every item of it. The key is only ever compared as a whole or by prefix, never taken apart.
pub fn forge_key(account: &str, repo: &str, kind: ForgeItemKind, id: &str) -> String {
    format!("{account}/{repo}/{}/{id}", kind.as_str())
}

/// Which forge software an account talks to (decided by the add-on's "check the account").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeKind {
    Github,
    Gitea,
    Forgejo,
    Gitlab,
    /// A kind this version does not know.
    #[serde(other)]
    Unknown,
}

/// What a list or a key names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeItemKind {
    Issue,
    Pull,
    Commit,
    Run,
    #[serde(other)]
    Unknown,
}

impl ForgeItemKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ForgeItemKind::Issue => "issue",
            ForgeItemKind::Pull => "pull",
            ForgeItemKind::Commit => "commit",
            ForgeItemKind::Run => "run",
            ForgeItemKind::Unknown => "unknown",
        }
    }
}

/// The state of an issue or a pull request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeItemState {
    #[default]
    Open,
    Closed,
    Merged,
    Draft,
    #[serde(other)]
    Unknown,
}

/// The state of CI: of a commit, a run or a job. Shown as text as well as a colour ([`ForgeCiState::text`]), never as a colour alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeCiState {
    Success,
    Failure,
    Pending,
    Running,
    Cancelled,
    Skipped,
    /// There is no CI result.
    #[default]
    None,
    #[serde(other)]
    Unknown,
}

impl ForgeCiState {
    /// The words for the state, in English as the wire names are; the host translates them.
    pub fn text(&self) -> &'static str {
        match self {
            ForgeCiState::Success => "passed",
            ForgeCiState::Failure => "failed",
            ForgeCiState::Pending => "pending",
            ForgeCiState::Running => "running",
            ForgeCiState::Cancelled => "cancelled",
            ForgeCiState::Skipped => "skipped",
            ForgeCiState::None => "no checks",
            ForgeCiState::Unknown => "unknown",
        }
    }
}

/// A repository of an account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRepo {
    pub account: String,
    /// `owner/name`.
    pub full_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub default_branch: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub url: String,
    /// The open issues, when the add-on knows the number; left out: not known, and a view does not draw a number (#1417).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_issues: Option<u32>,
    /// The open pull requests, with the same meaning of "left out".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_pulls: Option<u32>,
    /// RFC 3339.
    #[serde(default)]
    pub updated: String,
}

impl ForgeRepo {
    pub fn check(&self) -> Result<(), ValidationError> {
        check_id("forge.repo.account", &self.account)?;
        check_forge_repo("forge.repo.full_name", &self.full_name)?;
        check_forge_line("forge.repo.description", &self.description, MAX_FORGE_TITLE, true)?;
        check_forge_line("forge.repo.default_branch", &self.default_branch, MAX_FORGE_LINE, true)?;
        check_forge_url("forge.repo.url", &self.url)?;
        check_forge_time("forge.repo.updated", &self.updated)
    }
}

/// A label with its colour as six hex digits (no `#`), empty when the forge gives none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeLabel {
    pub name: String,
    #[serde(default)]
    pub colour: String,
}

impl ForgeLabel {
    pub fn check(&self) -> Result<(), ValidationError> {
        check_forge_line("forge.label.name", &self.name, MAX_FORGE_LABEL, false)?;
        if !self.colour.is_empty() && (self.colour.len() != 6 || !self.colour.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err(fail("forge.label.colour", "is not six hex digits"));
        }
        Ok(())
    }
}

/// A person on the forge.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeUser {
    pub login: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: String,
}

impl ForgeUser {
    pub fn check(&self) -> Result<(), ValidationError> {
        check_forge_line("forge.user.login", &self.login, MAX_FORGE_LINE, false)?;
        check_forge_line("forge.user.display_name", &self.display_name, MAX_FORGE_LINE, true)?;
        check_forge_url("forge.user.avatar_url", &self.avatar_url)
    }
}

/// How many people reacted with one emoji, and whether the account's own user did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeReaction {
    /// One of [`FORGE_REACTIONS`] (a forge may send others; they are shown as they are).
    pub content: String,
    #[serde(default)]
    pub count: u32,
    #[serde(default)]
    pub mine: bool,
}

impl ForgeReaction {
    pub fn check(&self) -> Result<(), ValidationError> {
        check_forge_line("forge.reaction.content", &self.content, MAX_FORGE_LABEL, false)
    }
}

fn check_reactions(field: &str, reactions: &[ForgeReaction]) -> Result<(), ValidationError> {
    check_len(field, reactions.len(), MAX_FORGE_REACTIONS)?;
    reactions.iter().try_for_each(ForgeReaction::check)
}

/// One row of a list: an issue, a pull request, a commit or a CI run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeItem {
    pub account: String,
    /// `owner/name`.
    pub repo: String,
    pub kind: ForgeItemKind,
    /// The number of an issue or a pull request, the sha of a commit, the id of a run.
    pub id: String,
    /// The title; for a commit the first line of its message.
    pub title: String,
    #[serde(default)]
    pub state: ForgeItemState,
    #[serde(default)]
    pub labels: Vec<ForgeLabel>,
    #[serde(default)]
    pub author: Option<ForgeUser>,
    #[serde(default)]
    pub assignees: Vec<ForgeUser>,
    /// RFC 3339.
    #[serde(default)]
    pub updated: String,
    #[serde(default)]
    pub comment_count: u32,
    #[serde(default)]
    pub ci: ForgeCiState,
    #[serde(default)]
    pub url: String,
    /// A pull request that is a draft (also `state` is `draft` on a forge that says it so).
    #[serde(default)]
    pub draft: bool,
    /// The branch a pull request comes from.
    #[serde(default)]
    pub head: Option<String>,
    /// The branch a pull request goes into.
    #[serde(default)]
    pub base: Option<String>,
    /// The commit a pull request's branch is at (its head): the host asks for the CI of it (#1337). Left out when the forge says none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_sha: Option<String>,
}

impl ForgeItem {
    pub fn check(&self) -> Result<(), ValidationError> {
        check_id("forge.item.account", &self.account)?;
        check_forge_repo("forge.item.repo", &self.repo)?;
        check_id("forge.item.id", &self.id)?;
        check_forge_line("forge.item.title", &self.title, MAX_FORGE_TITLE, true)?;
        check_len("forge.item.labels", self.labels.len(), MAX_FORGE_LABELS)?;
        self.labels.iter().try_for_each(ForgeLabel::check)?;
        self.author.iter().try_for_each(ForgeUser::check)?;
        check_len("forge.item.assignees", self.assignees.len(), MAX_FORGE_ASSIGNEES)?;
        self.assignees.iter().try_for_each(ForgeUser::check)?;
        check_forge_time("forge.item.updated", &self.updated)?;
        check_forge_url("forge.item.url", &self.url)?;
        for (field, branch) in [("forge.item.head", &self.head), ("forge.item.base", &self.base)] {
            check_forge_line(field, branch.as_deref().unwrap_or(""), MAX_FORGE_LINE, true)?;
        }
        check_forge_sha("forge.item.head_sha", self.head_sha.as_deref().unwrap_or(""))
    }

    /// The cache key of this item (EXT-304).
    pub fn key(&self) -> String {
        forge_key(&self.account, &self.repo, self.kind, &self.id)
    }
}

/// What a commit adds to its row.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeCommitInfo {
    /// The whole message.
    pub message: String,
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    /// How many files the commit changes; none when the forge does not say (it is never a guess, FRG-280).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_changed: Option<u32>,
}

/// One item with everything of its first view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeItemDetail {
    pub item: ForgeItem,
    /// Markdown, at most [`MAX_FORGE_BODY`] bytes.
    #[serde(default)]
    pub body_markdown: String,
    /// The body was cut at [`MAX_FORGE_BODY`].
    #[serde(default)]
    pub body_truncated: bool,
    #[serde(default)]
    pub created: String,
    #[serde(default)]
    pub closed_at: Option<String>,
    #[serde(default)]
    pub merged: bool,
    #[serde(default)]
    pub reactions: Vec<ForgeReaction>,
    #[serde(default)]
    pub milestone: Option<String>,
    /// Only for a commit.
    #[serde(default)]
    pub commit: Option<ForgeCommitInfo>,
}

impl ForgeItemDetail {
    pub fn check(&self) -> Result<(), ValidationError> {
        self.item.check()?;
        check_forge_body("forge.detail.body_markdown", &self.body_markdown, MAX_FORGE_BODY)?;
        check_forge_time("forge.detail.created", &self.created)?;
        check_forge_time("forge.detail.closed_at", self.closed_at.as_deref().unwrap_or(""))?;
        check_reactions("forge.detail.reactions", &self.reactions)?;
        check_forge_line("forge.detail.milestone", self.milestone.as_deref().unwrap_or(""), MAX_FORGE_TITLE, true)?;
        if let Some(c) = &self.commit {
            check_forge_body("forge.detail.commit.message", &c.message, MAX_FORGE_BODY)?;
        }
        Ok(())
    }
}

/// A comment of an issue, a pull request or a commit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeComment {
    pub id: String,
    #[serde(default)]
    pub author: Option<ForgeUser>,
    #[serde(default)]
    pub body_markdown: String,
    #[serde(default)]
    pub body_truncated: bool,
    #[serde(default)]
    pub created: String,
    #[serde(default)]
    pub updated: String,
    #[serde(default)]
    pub reactions: Vec<ForgeReaction>,
    #[serde(default)]
    pub url: String,
}

impl ForgeComment {
    pub fn check(&self) -> Result<(), ValidationError> {
        check_id("forge.comment.id", &self.id)?;
        self.author.iter().try_for_each(ForgeUser::check)?;
        check_forge_body("forge.comment.body_markdown", &self.body_markdown, MAX_FORGE_BODY)?;
        check_forge_time("forge.comment.created", &self.created)?;
        check_forge_time("forge.comment.updated", &self.updated)?;
        check_reactions("forge.comment.reactions", &self.reactions)?;
        check_forge_url("forge.comment.url", &self.url)
    }
}

/// A job id (EXT-416): digits only, at most [`MAX_JOB_ID_DIGITS`]. `empty_ok` lets it be empty (a job the forge gives no number for).
pub fn check_job_id(field: &str, id: &str, empty_ok: bool) -> Result<(), ValidationError> {
    if id.is_empty() {
        return if empty_ok { Ok(()) } else { Err(fail(field, "is empty")) };
    }
    if id.len() > MAX_JOB_ID_DIGITS || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(fail(field, "is not a number of at most 20 digits"));
    }
    Ok(())
}

/// One job of a CI run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeJob {
    /// The forge's number of the job, in digits (EXT-416); empty when the forge gives none (then the job has no log to ask for).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub ci: ForgeCiState,
    #[serde(default)]
    pub url: String,
}

/// A CI run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRun {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub branch: String,
    /// What started it (`push`, `pull_request`, `schedule`, ...), as the forge says.
    #[serde(default)]
    pub event: String,
    #[serde(default)]
    pub status: ForgeCiState,
    #[serde(default)]
    pub started: String,
    #[serde(default)]
    pub duration_s: Option<u64>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub jobs: Vec<ForgeJob>,
    /// The commit the run is for (#1337): the host puts the state of a run on the pull request and the commit rows of that sha. Empty when the forge says none.
    #[serde(default)]
    pub sha: String,
}

impl ForgeRun {
    pub fn check(&self) -> Result<(), ValidationError> {
        check_id("forge.run.id", &self.id)?;
        check_forge_line("forge.run.name", &self.name, MAX_FORGE_TITLE, true)?;
        check_forge_line("forge.run.branch", &self.branch, MAX_FORGE_LINE, true)?;
        check_forge_line("forge.run.event", &self.event, MAX_FORGE_LINE, true)?;
        check_forge_time("forge.run.started", &self.started)?;
        check_forge_url("forge.run.url", &self.url)?;
        check_forge_sha("forge.run.sha", &self.sha)?;
        check_len("forge.run.jobs", self.jobs.len(), MAX_FORGE_JOBS)?;
        for j in &self.jobs {
            check_job_id("forge.run.jobs.id", &j.id, true)?;
            check_forge_line("forge.run.jobs.name", &j.name, MAX_FORGE_TITLE, true)?;
            check_forge_url("forge.run.jobs.url", &j.url)?;
        }
        Ok(())
    }
}

/// One status of a commit (a CI context).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeCommitStatus {
    pub context: String,
    #[serde(default)]
    pub ci: ForgeCiState,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub url: String,
}

impl ForgeCommitStatus {
    pub fn check(&self) -> Result<(), ValidationError> {
        check_forge_line("forge.status.context", &self.context, MAX_FORGE_TITLE, false)?;
        check_forge_line("forge.status.description", &self.description, MAX_FORGE_TITLE, true)?;
        check_forge_url("forge.status.url", &self.url)
    }
}
