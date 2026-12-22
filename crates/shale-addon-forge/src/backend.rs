//! One `Backend` per kind of forge (FRG-001, FRG-027): it turns the forge's REST answers into the plain types of the protocol. The engine (cache, prefetch, protocol) is
//! the same for every kind; only the wire mapping differs. GitHub (`github`), the Gitea family (`gitea`: Gitea, Forgejo, Codeberg) and GitLab (`gitlab`) are built, and an account
//! of a kind without a backend says so in words (FRG-027): there is no backend that pretends to work. Every backend also writes (`act`, FRG-180, FRG-186) and looks for a
//! write that was not answered (`act_lookup`, FRG-189).
//!
//! A read gets the `ETag` the add-on has of the answer and returns [`Fetch::NotModified`] when the forge says 304 (FRG-107). A list also hands back the details of the items
//! on the page ([`Listed`]) when the list answer holds them, so opening one of them needs no request of its own.

use crate::account::{repo_name_ok, AccountConfig, Checked};
use crate::cache::RepoCounts;
use crate::client::{Client, Reply};
use crate::error::ForgeError;
use crate::net::Net;
use crate::write::{Fail, Wrote};
use serde_json::Value;
use shale_source_protocol::{
    ForgeActResult, ForgeAction, ForgeCommentsAnswer, ForgeCommentsParams, ForgeItemDetail, ForgeItemParams, ForgeJobLogAnswer, ForgeJobLogParams, ForgeKind, ForgeListAnswer, ForgeListParams, ForgeRepo, ForgeRepoMissing, ForgeReposAnswer,
    ForgeReposParams, ForgeRunAnswer, ForgeRunParams, ForgeRunsAnswer, ForgeRunsParams, ForgeSearchParams, ForgeStatusesAnswer, ForgeStatusesParams, MAX_FORGE_MESSAGE,
};
use std::sync::Arc;

/// What a backend gets of the world: the host (for requests), the client (retries, quota) and the account.
pub struct Cx<'a> {
    pub net: &'a dyn Net,
    pub client: &'a Client,
    pub account: &'a AccountConfig,
}

impl Cx<'_> {
    /// `GET target` of the account's API (see [`Client::get`]).
    pub fn get(&self, target: &str, etag: Option<&str>) -> Result<Reply, ForgeError> {
        self.client.get(self.net, self.account, target, etag)
    }

    /// One write to the account's API, sent once and never again (see [`Client::send`]).
    pub fn send(&self, method: &str, target: &str, body: Option<&Value>) -> Wrote<Reply> {
        self.client.send(self.net, self.account, method, target, body)
    }

    /// The end of a log (see [`Client::get_tail`]).
    pub fn get_tail(&self, target: &str, tail: u32) -> Result<crate::client::Tail, ForgeError> {
        self.client.get_tail(self.net, self.account, target, tail)
    }

    /// A `DELETE` whose 404 is handed back to look at (see [`Client::send_delete`]).
    pub fn send_delete(&self, target: &str, body: Option<&Value>) -> Wrote<Result<Reply, Fail>> {
        self.client.send_delete(self.net, self.account, target, body)
    }
}

/// The result of a read: new data with its `ETag`, or "as before" (304).
#[derive(Debug, Clone, PartialEq)]
pub enum Fetch<T> {
    Fresh { value: T, etag: Option<String> },
    NotModified,
}

/// A page of a list with the details of its items, when the forge's list answer holds them.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub answer: ForgeListAnswer,
    pub details: Vec<ForgeItemDetail>,
}

/// The repositories asked by name (EXT-419), one request each through `one`. One that is gone or may not be read is in `missing` with the words why, and the others are
/// answered; what is not about the one repository (the forge does not answer, the token is refused, the quota is used up) ends the request.
pub(crate) fn named_repos(names: &[String], mut one: impl FnMut(&str) -> Result<ForgeRepo, ForgeError>) -> Result<Fetch<ForgeReposAnswer>, ForgeError> {
    let mut answer = ForgeReposAnswer::default();
    for name in names {
        let why = if !repo_name_ok(name) {
            "This is not the name of a repository.".to_string()
        } else {
            match one(name) {
                Ok(repo) if repo.full_name.eq_ignore_ascii_case(name) => {
                    answer.repos.push(repo);
                    continue;
                }
                Ok(repo) => format!("The repository is now called {}.", repo.full_name),
                Err(e) if of_this_repository(&e) => e.to_string(),
                Err(e) => return Err(e),
            }
        };
        answer.missing.push(ForgeRepoMissing { name: name.clone(), why: crate::sanitize::line(&why, MAX_FORGE_MESSAGE) });
    }
    Ok(Fetch::Fresh { value: answer, etag: None })
}

fn of_this_repository(e: &ForgeError) -> bool {
    match e {
        ForgeError::NotFound(_) | ForgeError::Forbidden(_) | ForgeError::Parse(_) | ForgeError::TooLarge => true,
        ForgeError::Status { code, .. } => (400..500).contains(code) && *code != 429,
        _ => false,
    }
}

pub trait Backend: Send + Sync {
    fn repos(&self, cx: &Cx, params: &ForgeReposParams, etag: Option<&str>) -> Result<Fetch<ForgeReposAnswer>, ForgeError>;
    fn list(&self, cx: &Cx, params: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError>;
    /// The item itself; its comments are [`Backend::comments`].
    fn detail(&self, cx: &Cx, params: &ForgeItemParams, etag: Option<&str>) -> Result<Fetch<ForgeItemDetail>, ForgeError>;
    fn comments(&self, cx: &Cx, params: &ForgeCommentsParams, etag: Option<&str>) -> Result<Fetch<ForgeCommentsAnswer>, ForgeError>;
    fn runs(&self, cx: &Cx, params: &ForgeRunsParams, etag: Option<&str>) -> Result<Fetch<ForgeRunsAnswer>, ForgeError>;
    /// One run with its jobs, the latest attempt of each (#1337, FRG-231): the run, then the jobs of it. A forge that has no jobs to give (a 403 or a 404 of the jobs address) gives the run
    /// without them, and never an error of the view.
    fn run(&self, cx: &Cx, params: &ForgeRunParams, etag: Option<&str>) -> Result<Fetch<ForgeRunAnswer>, ForgeError>;
    fn statuses(&self, cx: &Cx, params: &ForgeStatusesParams, etag: Option<&str>) -> Result<Fetch<ForgeStatusesAnswer>, ForgeError>;
    fn search(&self, cx: &Cx, params: &ForgeSearchParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError>;
    /// The open issues and pull requests of one repository the list of repositories did not give (#1417): GitHub and GitLab do not count pull requests in their
    /// repositories, so each has its own few requests. The backend that gives both counts in the list (Gitea, Forgejo) has none to ask for.
    fn counts(&self, _cx: &Cx, _repo: &str) -> Result<RepoCounts, ForgeError> {
        Ok(RepoCounts::default())
    }
    /// A write, after the account's write permission and the shape of the action were checked (`act`). It sends one request per step and never repeats one (FRG-183), and
    /// answers with the typed outcome of FRG-188: done, refused (certainly nothing was written) or unsure (it may have been).
    fn act(&self, cx: &Cx, action: &ForgeAction) -> ForgeActResult;
    /// Looks for what `action` would have made on the forge, by the account's own login, among what was made at or after `since_ms` (FRG-189). Only `GET` requests. `Some` is
    /// a done result; `None` is "it is not there", and only after everything was looked through; a search that cannot be finished is an error.
    fn act_lookup(&self, cx: &Cx, action: &ForgeAction, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError>;
    /// The end of the log of one job (EXT-416, FRG-234): asked once, never repeated, and kept nowhere. A job the forge has no log of (a 404 or 410) is
    /// [`ForgeError::NoLog`].
    fn job_log(&self, cx: &Cx, params: &ForgeJobLogParams) -> Result<ForgeJobLogAnswer, ForgeError>;
    /// "Check the account" (FRG-006).
    fn check(&self, cx: &Cx) -> Result<Checked, ForgeError>;
}

/// The backend of a kind of forge, or why there is none yet (FRG-027).
pub fn backend_for(kind: ForgeKind) -> Result<Arc<dyn Backend>, ForgeError> {
    match kind {
        ForgeKind::Github => Ok(Arc::new(crate::github::Github)),
        ForgeKind::Gitea | ForgeKind::Forgejo => Ok(Arc::new(crate::gitea::Gitea)),
        ForgeKind::Gitlab => Ok(Arc::new(crate::gitlab::Gitlab)),
        ForgeKind::Unknown => Err(ForgeError::Setup("Say which kind of forge this is: github, gitea, forgejo or gitlab.".into())),
    }
}

#[cfg(test)]
#[path = "backend_tests.rs"]
mod tests;
