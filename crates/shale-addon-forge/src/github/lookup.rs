//! The lookup of a write that was not answered, for GitHub and the Gitea family (FRG-189, `forge/act_lookup`): `GET` requests only, past the cache. It looks for what the
//! action would have made, **by the account's own login**, among what was made at or after the time `since`: a comment, an issue or a pull request of the account, or an item
//! that already is in the wanted state. Texts are compared as the forge has them, after both sides were normalised (`write::same_text`): another person's comment with the same
//! words is never a hit. Pages are followed up to a counted limit (`write::LOOKUP_PAGES`); when it is reached without a hit the answer is an error, never "not found".

use super::map::{self as shared, Ctx};
use super::write::{get_item, page_of, reaction_base, reaction_list, reactions_of, repo_path, Dialect};
use crate::backend::Cx;
use crate::client::encode;
use crate::clock::rfc3339;
use crate::error::ForgeError;
use crate::parse::text;
use crate::write::{find_in_pages, is_user, not_before, number, or_setup, own_login, same_text};
use serde_json::Value;
use shale_source_protocol::{ForgeActResult, ForgeAction, ForgeItem, ForgeItemKind, ForgeItemState, ForgeOpenState, ForgeTarget};

/// The item of the forge's JSON.
fn item_of(cx: &Cx, repo: &str, mut v: Value, kind: ForgeItemKind) -> Result<ForgeItem, ForgeError> {
    crate::gitea::map::hoist_pull_request(&mut v);
    shared::item(Ctx { account: &cx.account.id, repo }, &v, kind).map_err(ForgeError::Parse)
}

/// A comment of the account on the item with the text.
fn find_comment(cx: &Cx, d: Dialect, repo: &str, n: u64, wanted: &str, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
    let (path, num) = (or_setup(repo_path(cx, repo))?, or_setup(number(n))?);
    let login = own_login(cx, "login")?;
    let (key, size) = d.per_page();
    let since = encode(&rfc3339(since_ms));
    find_in_pages(
        |page| page_of(d, &cx.get(&format!("/repos/{path}/issues/{num}/comments?{key}={size}&page={page}&since={since}"), None)?, page, |_| false),
        |v| {
            if !(is_user(v, "user", "login", &login) && same_text(text(v, "body"), wanted) && not_before(text(v, "created_at"), since_ms)) {
                return Ok(None);
            }
            Ok(Some(ForgeActResult::Comment { comment: shared::comment(v).map_err(ForgeError::Parse)? }))
        },
    )
}

/// An issue of the account with the title and the body.
fn find_issue(cx: &Cx, d: Dialect, repo: &str, title: &str, body: &str, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
    let path = or_setup(repo_path(cx, repo))?;
    let login = own_login(cx, "login")?;
    let (key, size) = d.per_page();
    let (login_q, since) = (encode(&login), encode(&rfc3339(since_ms)));
    let query = match d {
        Dialect::Github => format!("state=all&creator={login_q}&since={since}&sort=created&direction=desc"),
        Dialect::Gitea => format!("type=issues&state=all&created_by={login_q}&since={since}"),
    };
    find_in_pages(
        |page| page_of(d, &cx.get(&format!("/repos/{path}/issues?{query}&{key}={size}&page={page}"), None)?, page, |_| false),
        |v| {
            let mine = crate::gitea::map::is_plain_issue(v) && is_user(v, "user", "login", &login);
            if !(mine && same_text(text(v, "title"), title) && same_text(text(v, "body"), body) && not_before(text(v, "created_at"), since_ms)) {
                return Ok(None);
            }
            Ok(Some(ForgeActResult::Item { item: item_of(cx, repo, v.clone(), ForgeItemKind::Issue)? }))
        },
    )
}

/// The name of a branch as the forge lists it: `owner:branch` of a fork is the branch.
fn branch_of(head: &str) -> &str {
    head.split_once(':').map_or(head, |(_, branch)| branch)
}

/// An open pull request of the account with the head, the base and the title. The list is sorted by the time of the last change, so it ends at the first pull request that
/// is older than the lookup.
fn find_pull(cx: &Cx, d: Dialect, repo: &str, pull: &crate::write::NewPull, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
    let path = or_setup(repo_path(cx, repo))?;
    let login = own_login(cx, "login")?;
    let (key, size) = d.per_page();
    let order = if d == Dialect::Github { "sort=updated&direction=desc" } else { "sort=recentupdate" };
    find_in_pages(
        |page| page_of(d, &cx.get(&format!("/repos/{path}/pulls?state=open&{order}&{key}={size}&page={page}"), None)?, page, |items| items.iter().any(|v| !not_before(text(v, "updated_at"), since_ms))),
        |v| {
            let branch = |side: &str| text(v.get(side).unwrap_or(&Value::Null), "ref").to_string();
            let same = is_user(v, "user", "login", &login) && same_text(text(v, "title"), pull.title) && branch("head") == branch_of(pull.head) && branch("base") == pull.base;
            if !(same && not_before(text(v, "created_at"), since_ms)) {
                return Ok(None);
            }
            Ok(Some(ForgeActResult::Item { item: item_of(cx, repo, v.clone(), ForgeItemKind::Pull)? }))
        },
    )
}

/// The item when it already is in the wanted state (closed or open).
fn find_state(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64, state: ForgeOpenState) -> Result<Option<ForgeActResult>, ForgeError> {
    or_setup(number(n))?;
    or_setup(repo_path(cx, repo))?;
    let item = item_of(cx, repo, get_item(cx, repo, kind, n)?, kind)?;
    let closed = matches!(item.state, ForgeItemState::Closed | ForgeItemState::Merged);
    let wanted = match state {
        ForgeOpenState::Closed => closed,
        ForgeOpenState::Open => matches!(item.state, ForgeItemState::Open | ForgeItemState::Draft),
        ForgeOpenState::Unknown => false,
    };
    Ok(wanted.then_some(ForgeActResult::Item { item }))
}

/// The item when it has exactly these labels.
fn find_labels(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64, names: &[String]) -> Result<Option<ForgeActResult>, ForgeError> {
    or_setup(number(n))?;
    or_setup(repo_path(cx, repo))?;
    let item = item_of(cx, repo, get_item(cx, repo, kind, n)?, kind)?;
    let mut have: Vec<&str> = item.labels.iter().map(|l| l.name.as_str()).collect();
    let mut want: Vec<&str> = names.iter().map(String::as_str).collect();
    have.sort_unstable();
    have.dedup();
    want.sort_unstable();
    want.dedup();
    Ok((have == want).then_some(ForgeActResult::Item { item }))
}

/// The reactions of the target when the account's own reaction is there (put on) or gone (taken back).
fn find_reaction(cx: &Cx, d: Dialect, repo: &str, target: &ForgeTarget, content: &str, remove: bool) -> Result<Option<ForgeActResult>, ForgeError> {
    let base = or_setup(reaction_base(cx, repo, target))?;
    let login = own_login(cx, "login")?;
    let list = reaction_list(cx, d, &base)?;
    let present = list.iter().any(|r| text(r, "content") == content && is_user(r, "user", "login", &login));
    Ok((present != remove).then(|| ForgeActResult::Reactions { reactions: reactions_of(&list, &login) }))
}

/// `forge/act_lookup` of GitHub and the Gitea family.
pub(crate) fn lookup(cx: &Cx, d: Dialect, action: &ForgeAction, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
    match action {
        ForgeAction::Comment { repo, number, body, .. } => find_comment(cx, d, repo, *number, body, since_ms),
        ForgeAction::React { repo, target, content, remove } => find_reaction(cx, d, repo, target, content, *remove),
        ForgeAction::CreateIssue { repo, title, body, .. } => find_issue(cx, d, repo, title, body, since_ms),
        ForgeAction::SetState { repo, kind, number, state } => find_state(cx, repo, *kind, *number, *state),
        ForgeAction::CreatePull { repo, head, base, title, body, draft } => find_pull(cx, d, repo, &crate::write::NewPull { head, base, title, body, draft: *draft }, since_ms),
        ForgeAction::SetLabels { repo, kind, number, labels } => find_labels(cx, repo, *kind, *number, labels),
        ForgeAction::Unknown => Err(ForgeError::Setup("This kind of write is not known to this version of Shale.".into())),
    }
}
