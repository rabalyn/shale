//! What the forge add-on gives the host's index (FRG-200, FRG-201, EXT-021): an item of the protocol for each issue, pull request and commit of a followed repository, and the
//! repository itself, and the token that holds the cursors of the sync.
//!
//! **The shape (fixed with the window's side of the index):** `Changes.account` is the account id, `Changes.collection` and `Item.collection` the repository's `owner/name`,
//! `Item.id` is `issue/1062`, `pull/7`, `commit/<full sha>` or `repo`, `Item.family` is `Family::Generic` and `Item.payload` is `Payload::Other` with the serde JSON of the
//! [`ForgeItem`] (no body, no comment) or, for `repo`, of the [`ForgeRepo`]. The CI state of the default branch's HEAD is the `ci` of the newest commit. `title` is
//! `owner/name#1062 Title` (`owner/name!7 Title` for a GitLab merge request, `owner/name@abc1234 Subject` for a commit, `owner/name` for the repository), `authors` the
//! author, `participants` the assignees, `tags` the label names and `times.updated` the item's time; `snippet` is empty. The collection `*` holds no item, only the token.
//!
//! **The token** holds the repository cursors and where to resume after a run hits its limit. The host gives the token for `*` back with the next `sync`. An index that was
//! lost, damaged or cleared has no token and the next run is a full one (FRG-201). The run is also a full one if the token is too long, unreadable or from a newer version.

use crate::error::ForgeError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shale_source_protocol::validate::MAX_TOKEN;
use shale_source_protocol::{Envelope, Family, ForgeItem, ForgeItemKind, ForgeKind, ForgeRepo, Item, Payload, Person, Times};
use std::collections::BTreeMap;

/// The collection that stands for "everything the account has": it holds the token and no item (the host's scheduler asks for it, EXT-105).
pub const ALL: &str = "*";
/// The id of the repository's own item.
pub const REPO_ID: &str = "repo";
/// The version of the token this add-on writes and reads.
const TOKEN_VERSION: u64 = 1;

/// Where the sync of one repository stands, in milliseconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoCursor {
    /// The newest `updated` the forge gave for an issue or a pull request, minus the overlap: an incremental run asks for what changed since.
    #[serde(rename = "s")]
    pub since_ms: u64,
    /// When the last full sync of the repository was done (by this computer's clock: it only says when to do the next one).
    #[serde(rename = "f")]
    pub full_ms: u64,
    /// When the commits and the CI state of HEAD were fetched last.
    #[serde(rename = "c")]
    pub commits_ms: u64,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    v: u64,
    r: BTreeMap<String, RepoCursor>,
    /// The first repository deferred by the run limit. Earlier v1 tokens omit this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    p: Option<String>,
}

/// The cursors of the repositories of an account, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cursors {
    repos: BTreeMap<String, RepoCursor>,
    resume_at: Option<String>,
}

impl Cursors {
    /// The cursors of a token the host gave back; none (a full sync of every repository) for no token, one that is too long, unreadable or of another version.
    pub fn read(token: Option<&str>) -> Cursors {
        let Some(text) = token.filter(|t| t.len() <= MAX_TOKEN) else { return Cursors::default() };
        match serde_json::from_str::<Stored>(text) {
            Ok(stored) if stored.v == TOKEN_VERSION => Cursors { repos: stored.r, resume_at: stored.p },
            _ => Cursors::default(),
        }
    }

    /// The token for these cursors; none when it would be too long for the protocol (the names are what is long: 200 repositories of 200 bytes are about 50 KB).
    pub fn token(&self) -> Option<String> {
        let text = serde_json::to_string(&Stored { v: TOKEN_VERSION, r: self.repos.clone(), p: self.resume_at.clone() }).ok()?;
        (text.len() <= MAX_TOKEN).then_some(text)
    }

    pub fn get(&self, repo: &str) -> Option<RepoCursor> {
        self.repos.get(repo).copied()
    }

    pub fn set(&mut self, repo: &str, cursor: RepoCursor) {
        self.repos.insert(repo.to_string(), cursor);
    }

    pub fn resume_at(&self) -> Option<&str> {
        self.resume_at.as_deref()
    }

    pub fn set_resume_at(&mut self, repo: Option<&str>) {
        self.resume_at = repo.map(str::to_owned);
    }

    /// The repositories the token knows.
    pub fn names(&self) -> Vec<String> {
        self.repos.keys().cloned().collect()
    }

    pub fn remove(&mut self, repo: &str) {
        self.repos.remove(repo);
    }
}

/// `issue/1062`, `pull/7`, `commit/<sha>`: the item's id in the index; none for a kind that is not indexed.
pub fn item_id(item: &ForgeItem) -> Option<String> {
    let kind = match item.kind {
        ForgeItemKind::Issue => "issue",
        ForgeItemKind::Pull => "pull",
        ForgeItemKind::Commit => "commit",
        ForgeItemKind::Run | ForgeItemKind::Unknown => return None,
    };
    Some(format!("{kind}/{}", item.id))
}

/// The title of an item in the index: `owner/name#1062 Title`, `owner/name!7 Title` for a GitLab merge request, `owner/name@abc1234 Subject` for a commit.
pub fn title_of(kind: ForgeKind, item: &ForgeItem) -> String {
    match item.kind {
        ForgeItemKind::Commit => format!("{}@{} {}", item.repo, item.id.chars().take(7).collect::<String>(), item.title),
        ForgeItemKind::Pull if kind == ForgeKind::Gitlab => format!("{}!{} {}", item.repo, item.id, item.title),
        _ => format!("{}#{} {}", item.repo, item.id, item.title),
    }
}

fn person(login: &str) -> Person {
    Person { name: Some(login.to_string()), address: None }
}

/// The item of the index for a row of a list; an error says why this row is left out (it holds nothing the protocol takes, or it is no kind that is indexed).
pub fn item_of(kind: ForgeKind, item: &ForgeItem) -> Result<Item, ForgeError> {
    item.check().map_err(|e| ForgeError::Parse(format!("an item of the forge is not taken: {e}")))?;
    let id = item_id(item).ok_or_else(|| ForgeError::Parse("an item of a kind that is not indexed".into()))?;
    let payload = serde_json::to_value(item).map_err(|e| ForgeError::Parse(e.to_string()))?;
    let updated = crate::clock::parse_rfc3339(&item.updated).and_then(|ms| i64::try_from(ms).ok());
    Ok(Item {
        id,
        collection: item.repo.clone(),
        family: Family::Generic,
        envelope: Envelope {
            title: title_of(kind, item),
            authors: item.author.iter().map(|u| person(&u.login)).collect(),
            participants: item.assignees.iter().map(|u| person(&u.login)).collect(),
            snippet: String::new(),
            times: Times { updated, ..Times::default() },
            tags: item.labels.iter().map(|l| l.name.clone()).collect(),
            ..Envelope::default()
        },
        body: None,
        attachments: vec![],
        payload: Some(Payload::Other(payload)),
    })
}

/// The item of the repository itself.
pub fn repo_item(repo: &ForgeRepo, updated_ms: Option<u64>) -> Result<Item, ForgeError> {
    repo.check().map_err(|e| ForgeError::Parse(format!("a repository of the forge is not taken: {e}")))?;
    let payload: Value = serde_json::to_value(repo).map_err(|e| ForgeError::Parse(e.to_string()))?;
    Ok(Item {
        id: REPO_ID.to_string(),
        collection: repo.full_name.clone(),
        family: Family::Generic,
        envelope: Envelope { title: repo.full_name.clone(), times: Times { updated: updated_ms.and_then(|ms| i64::try_from(ms).ok()), ..Times::default() }, ..Envelope::default() },
        body: None,
        attachments: vec![],
        payload: Some(Payload::Other(payload)),
    })
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
