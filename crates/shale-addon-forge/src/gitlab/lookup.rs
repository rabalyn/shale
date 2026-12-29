//! The lookup of a write that was not answered, for GitLab (FRG-189, `forge/act_lookup`): `GET` requests only, past the cache. It looks for what the action would have made,
//! **by the account's own login** (`username`), among what was made at or after the time `since`: a note, an issue or a merge request of the account, or an item that already
//! is in the wanted state. Texts are compared as GitLab has them, after both sides were normalised (`write::same_text`): another person's note with the same words is never a
//! hit. The lists are sorted by time, newest first, and end at the first thing that is older than the lookup; pages are followed up to a counted limit
//! (`write::LOOKUP_PAGES`), and when it is reached without a hit the answer is an error, never "not found".

use super::map::{self, Ctx};
use super::write::{award_base, award_list, item_path, page_of, pull_title};
use super::{project, web_base};
use crate::backend::Cx;
use crate::client::encode;
use crate::clock::rfc3339;
use crate::error::ForgeError;
use crate::parse::text;
use crate::write::{find_in_pages, is_user, not_before, or_setup, own_login, repo_ok, same_text, NewPull};
use serde_json::Value;
use shale_source_protocol::{ForgeActResult, ForgeAction, ForgeItem, ForgeItemKind, ForgeItemState, ForgeOpenState, ForgeTarget};

/// The item of GitLab's JSON.
fn item_of(cx: &Cx, repo: &str, v: &Value, kind: ForgeItemKind) -> Result<ForgeItem, ForgeError> {
    map::item(Ctx { account: &cx.account.id, repo }, v, kind).map_err(ForgeError::Parse)
}

/// The item as GitLab has it now.
fn get_item(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64) -> Result<ForgeItem, ForgeError> {
    let path = or_setup(item_path(repo, kind, n))?;
    item_of(cx, repo, &cx.get(&path, None)?.json()?, kind)
}

/// A note of the account on the item with the text. The notes are newest first, so the list ends at the first one older than the lookup.
fn find_comment(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64, wanted: &str, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
    let path = or_setup(item_path(repo, kind, n))?;
    let login = own_login(cx, "username")?;
    let web = format!("{}/{repo}/-/{}/{n}", web_base(cx), if kind == ForgeItemKind::Pull { "merge_requests" } else { "issues" });
    find_in_pages(
        |page| page_of(&cx.get(&format!("{path}/notes?per_page=100&page={page}&sort=desc&order_by=created_at"), None)?, page, |items| items.iter().any(|v| !not_before(text(v, "created_at"), since_ms))),
        |v| {
            let mine = !v.get("system").and_then(Value::as_bool).unwrap_or(false) && is_user(v, "author", "username", &login);
            if !(mine && same_text(text(v, "body"), wanted) && not_before(text(v, "created_at"), since_ms)) {
                return Ok(None);
            }
            let note = map::note(v, &web).unwrap_or_else(|| Err("a note that GitLab wrote itself".to_string()));
            Ok(Some(ForgeActResult::Comment { comment: note.map_err(ForgeError::Parse)? }))
        },
    )
}

/// An issue of the account with the title and the description.
fn find_issue(cx: &Cx, repo: &str, title: &str, body: &str, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
    or_setup(repo_ok(repo))?;
    let login = own_login(cx, "username")?;
    let (login_q, since) = (encode(&login), encode(&rfc3339(since_ms)));
    let project = project(repo);
    find_in_pages(
        |page| page_of(&cx.get(&format!("/projects/{project}/issues?author_username={login_q}&created_after={since}&order_by=created_at&sort=desc&per_page=100&page={page}"), None)?, page, |_| false),
        |v| {
            let mine = is_user(v, "author", "username", &login);
            if !(mine && same_text(text(v, "title"), title) && same_text(text(v, "description"), body) && not_before(text(v, "created_at"), since_ms)) {
                return Ok(None);
            }
            Ok(Some(ForgeActResult::Item { item: item_of(cx, repo, v, ForgeItemKind::Issue)? }))
        },
    )
}

/// An open merge request of the account from the head into the base with the title (`Draft: ...` for a draft one).
fn find_pull(cx: &Cx, repo: &str, pull: &NewPull, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
    or_setup(repo_ok(repo))?;
    let login = own_login(cx, "username")?;
    let (login_q, since) = (encode(&login), encode(&rfc3339(since_ms)));
    let (project, head, base) = (project(repo), encode(pull.head), encode(pull.base));
    let wanted = pull_title(pull.title, pull.draft);
    find_in_pages(
        |page| {
            let query = format!("state=opened&author_username={login_q}&source_branch={head}&target_branch={base}&created_after={since}&order_by=created_at&sort=desc&per_page=100&page={page}");
            page_of(&cx.get(&format!("/projects/{project}/merge_requests?{query}"), None)?, page, |_| false)
        },
        |v| {
            let mine = is_user(v, "author", "username", &login) && text(v, "source_branch") == pull.head && text(v, "target_branch") == pull.base;
            if !(mine && same_text(text(v, "title"), &wanted) && not_before(text(v, "created_at"), since_ms)) {
                return Ok(None);
            }
            Ok(Some(ForgeActResult::Item { item: item_of(cx, repo, v, ForgeItemKind::Pull)? }))
        },
    )
}

/// The item when it already is in the wanted state (closed or open).
fn find_state(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64, state: ForgeOpenState) -> Result<Option<ForgeActResult>, ForgeError> {
    let item = get_item(cx, repo, kind, n)?;
    let wanted = match state {
        ForgeOpenState::Closed => matches!(item.state, ForgeItemState::Closed | ForgeItemState::Merged),
        ForgeOpenState::Open => matches!(item.state, ForgeItemState::Open | ForgeItemState::Draft),
        ForgeOpenState::Unknown => false,
    };
    Ok(wanted.then_some(ForgeActResult::Item { item }))
}

/// The item when it has exactly these labels.
fn find_labels(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64, names: &[String]) -> Result<Option<ForgeActResult>, ForgeError> {
    let item = get_item(cx, repo, kind, n)?;
    let mut have: Vec<&str> = item.labels.iter().map(|l| l.name.as_str()).collect();
    let mut want: Vec<&str> = names.iter().map(String::as_str).collect();
    have.sort_unstable();
    have.dedup();
    want.sort_unstable();
    want.dedup();
    Ok((have == want).then_some(ForgeActResult::Item { item }))
}

/// The reactions of the target when the account's own award is there (put on) or gone (taken back).
fn find_reaction(cx: &Cx, repo: &str, target: &ForgeTarget, content: &str, remove: bool) -> Result<Option<ForgeActResult>, ForgeError> {
    let base = or_setup(award_base(repo, target))?;
    let name = or_setup(super::write::award_name(content))?;
    let login = own_login(cx, "username")?;
    let list = award_list(cx, &base)?;
    let present = list.iter().any(|a| text(a, "name") == name && is_user(a, "user", "username", &login));
    Ok((present != remove).then(|| ForgeActResult::Reactions { reactions: map::reactions_with_mine(&list, &login) }))
}

/// `forge/act_lookup` of GitLab.
pub(super) fn lookup(cx: &Cx, action: &ForgeAction, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
    match action {
        ForgeAction::Comment { repo, kind, number, body } => find_comment(cx, repo, *kind, *number, body, since_ms),
        ForgeAction::React { repo, target, content, remove } => find_reaction(cx, repo, target, content, *remove),
        ForgeAction::CreateIssue { repo, title, body, .. } => find_issue(cx, repo, title, body, since_ms),
        ForgeAction::SetState { repo, kind, number, state } => find_state(cx, repo, *kind, *number, *state),
        ForgeAction::CreatePull { repo, head, base, title, body, draft } => find_pull(cx, repo, &NewPull { head, base, title, body, draft: *draft }, since_ms),
        ForgeAction::SetLabels { repo, kind, number, labels } => find_labels(cx, repo, *kind, *number, labels),
        ForgeAction::Unknown => Err(ForgeError::Setup("This kind of write is not known to this version of Shale.".into())),
    }
}
