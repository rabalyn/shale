//! The writes of GitHub and of the Gitea family (FRG-180, FRG-186): their REST APIs have the same routes and differ in a few places, which [`Dialect`] names. Every write
//! sends one request per step and never repeats one (FRG-183); every path part goes through `encode` or is a checked number; every text of the person goes into the JSON
//! body as it was typed. A read the write needs first (the ids of labels, the account's own reaction) that fails refuses the write, because nothing was sent yet; a label
//! that neither the repository nor, on Gitea and Forgejo, the organisation of the repository has is refused and never created (GitHub and Gitea would otherwise create it
//! without a word, FRG-193).
//!
//! Differences: labels are names on GitHub and ids on Gitea; a reaction is taken back by its id on GitHub and by its content on Gitea; Gitea has no draft pull request in its
//! API; the page size is `per_page` (100) on GitHub and `limit` (50) on Gitea.

use super::array;
use super::map::{self as shared, Ctx};
use crate::backend::Cx;
use crate::error::ForgeError;
use crate::page::next_page;
use crate::parse::text;
use crate::write::{after_404, after_write, all_pages, before_write, comment_id, is_user, number, refused, repo_ok, result_of, sent_json, unreadable, Fail, NewPull, Page, Wrote};
use serde_json::{json, Value};
use shale_source_protocol::{ForgeActResult, ForgeAction, ForgeItemKind, ForgeOpenState, ForgeReaction, ForgeTarget, FORGE_REACTIONS};

/// Which of the two APIs a request goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    Github,
    Gitea,
}

/// The refusal of a draft pull request on Gitea, Forgejo and Codeberg.
pub const NO_DRAFT: &str = "Gitea, Forgejo and Codeberg cannot open a draft pull request through their API. Open it as an ordinary pull request, or mark it a draft on the forge. Nothing was written.";

impl Dialect {
    /// The name of the page size in a query and its value: GitHub takes 100, Gitea at most 50.
    pub(crate) fn per_page(self) -> (&'static str, u32) {
        match self {
            Dialect::Github => ("per_page", 100),
            Dialect::Gitea => ("limit", 50),
        }
    }
}

/// The page of a list answer: its elements and whether the forge has another one.
pub(crate) fn page_of(d: Dialect, reply: &crate::client::Reply, page: u32, done: impl FnOnce(&[Value]) -> bool) -> Result<Page, ForgeError> {
    let items = array(reply)?;
    let more = next_page(page, d.per_page().1, items.len(), reply.header("link"), None).is_some();
    let done = done(&items);
    Ok(Page { items, more, done })
}

/// A server that ignores `page` answers the same list again; a page equal to the one before it ends the list, so nothing is counted twice.
fn without_repeat(previous: &mut Option<Vec<Value>>, page: Page) -> Page {
    if previous.as_ref() == Some(&page.items) {
        return Page { items: vec![], more: false, done: true };
    }
    *previous = Some(page.items.clone());
    page
}

/// The path of a repository below the API, after its name was checked.
pub(crate) fn repo_path(cx: &Cx, repo: &str) -> Wrote<String> {
    repo_ok(repo)?;
    Ok(cx.account.repo_path(repo))
}

/// The path part of issues or pull requests.
pub(crate) fn segment(kind: ForgeItemKind) -> &'static str {
    if kind == ForgeItemKind::Pull {
        "pulls"
    } else {
        "issues"
    }
}

/// The base of the reactions of a target: the issue or pull request, or one of its comments.
pub(crate) fn reaction_base(cx: &Cx, repo: &str, target: &ForgeTarget) -> Wrote<String> {
    let path = repo_path(cx, repo)?;
    match target {
        ForgeTarget::Item { number: n, .. } => Ok(format!("/repos/{path}/issues/{}", number(*n)?)),
        ForgeTarget::Comment { id, .. } => Ok(format!("/repos/{path}/issues/comments/{}", comment_id(id)?)),
        ForgeTarget::Unknown => Err(refused("This target is not known to this version of Shale.")),
    }
}

/// Every reaction of a target, as the forge lists them.
pub(crate) fn reaction_list(cx: &Cx, d: Dialect, base: &str) -> Result<Vec<Value>, ForgeError> {
    let (key, n) = d.per_page();
    let mut previous = None;
    all_pages(|page| {
        let reply = cx.get(&format!("{base}/reactions?{key}={n}&page={page}"), None)?;
        // Gitea-family reaction handlers can encode an empty slice as JSON null.
        let result = if d == Dialect::Gitea && reply.status == 200 && reply.body.trim_ascii() == b"null" {
            Page { items: vec![], more: next_page(page, n, 0, reply.header("link"), None).is_some(), done: false }
        } else {
            page_of(d, &reply, page, |_| false)?
        };
        Ok(without_repeat(&mut previous, result))
    })
}

/// The reactions of a list as the protocol has them: the eight kinds in their order, how many people gave each, and whether `login` is one of them.
pub(crate) fn reactions_of(list: &[Value], login: &str) -> Vec<ForgeReaction> {
    FORGE_REACTIONS
        .iter()
        .filter_map(|name| {
            let given: Vec<&Value> = list.iter().filter(|r| text(r, "content") == *name).collect();
            (!given.is_empty()).then(|| ForgeReaction { content: (*name).to_string(), count: u32::try_from(given.len()).unwrap_or(u32::MAX), mine: given.iter().any(|r| is_user(r, "user", "login", login)) })
        })
        .collect()
}

/// Every label of a list below `base` (`/repos/…` or `/orgs/…`) as `(id, name)`, all pages.
fn label_list(cx: &Cx, d: Dialect, base: &str) -> Result<Vec<(Value, String)>, ForgeError> {
    let (key, n) = d.per_page();
    let mut previous = None;
    let list = all_pages(|page| Ok(without_repeat(&mut previous, page_of(d, &cx.get(&format!("{base}/labels?{key}={n}&page={page}"), None)?, page, |_| false)?)))?;
    Ok(list.iter().filter_map(|l| Some((l.get("id")?.clone(), l.get("name")?.as_str()?.to_string()))).collect())
}

/// The labels of a repository as `(id, name)`.
fn repo_labels(cx: &Cx, d: Dialect, repo: &str) -> Result<Vec<(Value, String)>, ForgeError> {
    label_list(cx, d, &format!("/repos/{}", cx.account.repo_path(repo)))
}

/// The labels of the organisation that owns `repo` (the part before the first `/`), as `(id, name)`. `None`: the forge has no such organisation, so the owner is a person.
fn org_labels(cx: &Cx, d: Dialect, repo: &str) -> Result<Option<Vec<(Value, String)>>, ForgeError> {
    let owner = repo.split('/').next().unwrap_or("");
    match label_list(cx, d, &format!("/orgs/{}", crate::client::encode(owner))) {
        Ok(list) => Ok(Some(list)),
        Err(ForgeError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The refusal when the list of the organisation's labels could not be read: the first name the repository does not have may be one of the organisation.
fn org_unreadable(name: &str, e: &ForgeError) -> Fail {
    let scope = if matches!(e, ForgeError::Forbidden(_)) { " The token needs the scope read:organization to read them." } else { "" };
    refused(format!("The repository has no label {:?}. It may be a label of an organisation, whose labels could not be read ({e}).{scope} Nothing was written.", crate::sanitize::line(name, 64)))
}

/// The refusal of a name that no list has.
fn no_label(name: &str) -> Fail {
    refused(format!("The repository has no label {:?}. Shale does not create labels: add it on the forge first. Nothing was written.", crate::sanitize::line(name, 64)))
}

/// The labels of the organisation, read once and only when a name is not among the repository's; the list stays empty for a person or on a forge that has none.
fn extra_labels(cx: &Cx, d: Dialect, repo: &str, names: &[String], known: &[(Value, String)]) -> Wrote<Vec<(Value, String)>> {
    let Some(missing) = names.iter().find(|n| !known.iter().any(|(_, k)| k == *n)) else { return Ok(vec![]) };
    if d != Dialect::Gitea {
        return Ok(vec![]);
    }
    org_labels(cx, d, repo).map(Option::unwrap_or_default).map_err(|e| org_unreadable(missing, &e))
}

/// What the forge takes for the labels named: names on GitHub, ids on Gitea. A label that the repository does not have is taken from the organisation of the repository on Gitea
/// and Forgejo (FRG-193), the repository's own winning when both have the name; a label that no list has is a refusal: the forge would create it without a word.
pub(crate) fn resolve_labels(cx: &Cx, d: Dialect, repo: &str, names: &[String]) -> Wrote<Vec<Value>> {
    if names.is_empty() {
        return Ok(vec![]);
    }
    let known = before_write(repo_labels(cx, d, repo), "The labels of the repository could not be read")?;
    let extra = extra_labels(cx, d, repo, names, &known)?;
    let mut out: Vec<Value> = Vec::new();
    for name in names {
        let Some((id, _)) = known.iter().chain(extra.iter()).find(|(_, n)| n == name) else { return Err(no_label(name)) };
        let value = if d == Dialect::Github { Value::String(name.clone()) } else { id.clone() };
        if !out.contains(&value) {
            out.push(value);
        }
    }
    Ok(out)
}

/// The item of an answer of the forge, as the protocol has it. An answer that cannot be read is "not sure": the forge took the request.
fn read_item(cx: &Cx, repo: &str, mut v: Value, kind: ForgeItemKind) -> Wrote<ForgeActResult> {
    crate::gitea::map::hoist_pull_request(&mut v);
    let item = unreadable(shared::item(Ctx { account: &cx.account.id, repo }, &v, kind), "the request")?;
    Ok(ForgeActResult::Item { item })
}

/// A comment on an issue or pull request.
fn comment(cx: &Cx, repo: &str, n: u64, body: &str) -> Wrote<ForgeActResult> {
    let path = repo_path(cx, repo)?;
    let v = sent_json(cx, "POST", &format!("/repos/{path}/issues/{}/comments", number(n)?), Some(&json!({ "body": body })))?;
    Ok(ForgeActResult::Comment { comment: unreadable(shared::comment(&v), "the comment")? })
}

/// Takes the account's own reaction back: nothing is sent when it is not there.
fn take_back(cx: &Cx, d: Dialect, base: &str, content: &str, login: &str) -> Wrote<()> {
    let list = before_write(reaction_list(cx, d, base), "The reactions could not be read")?;
    let Some(own) = list.iter().find(|r| text(r, "content") == content && is_user(r, "user", "login", login)) else { return Ok(()) };
    let sent = match (d, own.get("id").and_then(Value::as_u64)) {
        (Dialect::Gitea, _) => cx.send_delete(&format!("{base}/reactions"), Some(&json!({ "content": content })))?,
        (Dialect::Github, Some(id)) => cx.send_delete(&format!("{base}/reactions/{id}"), None)?,
        (Dialect::Github, None) => return Err(refused("The reaction has no id on the forge, so it cannot be taken back. Nothing was written.")),
    };
    // a 404: the host may have sent the DELETE twice and the first have worked, so look at what is there now
    match sent {
        Ok(_) => Ok(()),
        Err(refusal) => after_404(refusal, reaction_list(cx, d, base).map(|list| list.iter().any(|r| text(r, "content") == content && is_user(r, "user", "login", login)))),
    }
}

/// A reaction put on, or the account's own taken back; the answer is the reactions of the target as the forge lists them afterwards.
fn react(cx: &Cx, d: Dialect, repo: &str, target: &ForgeTarget, content: &str, remove: bool) -> Wrote<ForgeActResult> {
    let base = reaction_base(cx, repo, target)?;
    let login = before_write(crate::write::own_login(cx, "login"), "Shale could not find out who the token belongs to")?;
    if remove {
        take_back(cx, d, &base, content, &login)?;
    } else {
        cx.send("POST", &format!("{base}/reactions"), Some(&json!({ "content": content })))?;
    }
    let list = after_write(reaction_list(cx, d, &base), "The reactions could not be read afterwards")?;
    Ok(ForgeActResult::Reactions { reactions: reactions_of(&list, &login) })
}

/// A new issue, with labels the repository has (or, on Gitea and Forgejo, its organisation).
fn create_issue(cx: &Cx, d: Dialect, repo: &str, title: &str, body: &str, labels: &[String]) -> Wrote<ForgeActResult> {
    let path = repo_path(cx, repo)?;
    let labels = resolve_labels(cx, d, repo, labels)?;
    let v = sent_json(cx, "POST", &format!("/repos/{path}/issues"), Some(&json!({ "title": title, "body": body, "labels": labels })))?;
    read_item(cx, repo, v, ForgeItemKind::Issue)
}

/// An issue or a pull request closed or opened again.
fn set_state(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64, state: ForgeOpenState) -> Wrote<ForgeActResult> {
    let word = match state {
        ForgeOpenState::Open => "open",
        ForgeOpenState::Closed => "closed",
        ForgeOpenState::Unknown => return Err(refused("This state is not known to this version of Shale.")),
    };
    let path = repo_path(cx, repo)?;
    let v = sent_json(cx, "PATCH", &format!("/repos/{path}/{}/{}", segment(kind), number(n)?), Some(&json!({ "state": word })))?;
    read_item(cx, repo, v, kind)
}

/// A new pull request; a draft one on GitHub only.
fn create_pull(cx: &Cx, d: Dialect, repo: &str, pull: &NewPull) -> Wrote<ForgeActResult> {
    if d == Dialect::Gitea && pull.draft {
        return Err(refused(NO_DRAFT));
    }
    let path = repo_path(cx, repo)?;
    let mut body = json!({ "title": pull.title, "head": pull.head, "base": pull.base, "body": pull.body });
    if pull.draft {
        body["draft"] = Value::Bool(true);
    }
    let v = sent_json(cx, "POST", &format!("/repos/{path}/pulls"), Some(&body))?;
    read_item(cx, repo, v, ForgeItemKind::Pull)
}

/// The item as the forge has it now.
pub(crate) fn get_item(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64) -> Result<Value, ForgeError> {
    cx.get(&format!("/repos/{}/{}/{n}", cx.account.repo_path(repo), segment(kind)), None)?.json()
}

/// The labels of an issue or pull request set to exactly these (the forge replaces the old ones); the answer is the item as the forge has it afterwards.
fn set_labels(cx: &Cx, d: Dialect, repo: &str, kind: ForgeItemKind, num: u64, names: &[String]) -> Wrote<ForgeActResult> {
    let path = repo_path(cx, repo)?;
    let n = number(num)?;
    let labels = resolve_labels(cx, d, repo, names)?;
    cx.send("PUT", &format!("/repos/{path}/issues/{n}/labels"), Some(&json!({ "labels": labels })))?;
    let v = after_write(get_item(cx, repo, kind, num), "The item could not be read afterwards")?;
    read_item(cx, repo, v, kind)
}

/// The write of `action` (FRG-180), as the typed result of FRG-188.
pub(crate) fn act(cx: &Cx, d: Dialect, action: &ForgeAction) -> ForgeActResult {
    result_of(match action {
        ForgeAction::Comment { repo, number, body, .. } => comment(cx, repo, *number, body),
        ForgeAction::React { repo, target, content, remove } => react(cx, d, repo, target, content, *remove),
        ForgeAction::CreateIssue { repo, title, body, labels } => create_issue(cx, d, repo, title, body, labels),
        ForgeAction::SetState { repo, kind, number, state } => set_state(cx, repo, *kind, *number, *state),
        ForgeAction::CreatePull { repo, head, base, title, body, draft } => create_pull(cx, d, repo, &NewPull { head, base, title, body, draft: *draft }),
        ForgeAction::SetLabels { repo, kind, number, labels } => set_labels(cx, d, repo, *kind, *number, labels),
        ForgeAction::Unknown => Err(refused("This kind of write is not known to this version of Shale.")),
    })
}
