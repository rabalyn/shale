//! One `Backend` per kind of forge (FRG-001, FRG-027): it turns the forge's REST answers into the plain types of the protocol. The engine (cache, prefetch, protocol) is
//! the same for every kind; only the wire mapping differs. GitHub (`github`) and the Gitea family (`gitea`: Gitea, Forgejo, Codeberg) are built; GitLab is a later lane, and an account
//! of a kind without a backend says so in words (FRG-027): there is no backend that pretends to work.
//!
//! A read gets the `ETag` the add-on has of the answer and returns [`Fetch::NotModified`] when the forge says 304 (FRG-107). A list also hands back the details of the items
//! on the page ([`Listed`]) when the list answer holds them, so opening one of them needs no request of its own.

use crate::account::{AccountConfig, Checked};
use crate::cache::RepoCounts;
use crate::client::{Client, Reply};
use crate::error::ForgeError;
use crate::net::Net;
use shale_source_protocol::{
    ForgeActResult, ForgeAction, ForgeCommentsAnswer, ForgeCommentsParams, ForgeItemDetail, ForgeItemParams, ForgeKind, ForgeListAnswer, ForgeListParams, ForgeReposAnswer, ForgeReposParams, ForgeRunsAnswer, ForgeRunsParams,
    ForgeSearchParams, ForgeStatusesAnswer, ForgeStatusesParams,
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

pub trait Backend: Send + Sync {
    fn repos(&self, cx: &Cx, params: &ForgeReposParams, etag: Option<&str>) -> Result<Fetch<ForgeReposAnswer>, ForgeError>;
    fn list(&self, cx: &Cx, params: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError>;
    /// The item itself; its comments are [`Backend::comments`].
    fn detail(&self, cx: &Cx, params: &ForgeItemParams, etag: Option<&str>) -> Result<Fetch<ForgeItemDetail>, ForgeError>;
    fn comments(&self, cx: &Cx, params: &ForgeCommentsParams, etag: Option<&str>) -> Result<Fetch<ForgeCommentsAnswer>, ForgeError>;
    fn runs(&self, cx: &Cx, params: &ForgeRunsParams, etag: Option<&str>) -> Result<Fetch<ForgeRunsAnswer>, ForgeError>;
    fn statuses(&self, cx: &Cx, params: &ForgeStatusesParams, etag: Option<&str>) -> Result<Fetch<ForgeStatusesAnswer>, ForgeError>;
    fn search(&self, cx: &Cx, params: &ForgeSearchParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError>;
    /// The open issues and pull requests of one repository the list of repositories did not give (#1417): GitHub and GitLab do not count pull requests in their
    /// repositories, so each has its own few requests. The backend that gives both counts in the list (Gitea, Forgejo) has none to ask for.
    fn counts(&self, _cx: &Cx, _repo: &str) -> Result<RepoCounts, ForgeError> {
        Ok(RepoCounts::default())
    }
    /// A write, after the account's write permission and the shape of the action were checked (`act`).
    fn act(&self, cx: &Cx, action: &ForgeAction) -> Result<ForgeActResult, ForgeError>;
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
