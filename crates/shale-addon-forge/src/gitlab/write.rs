//! The writes of GitLab (FRG-180, FRG-186): the REST API `/api/v4` below the project (its whole path as one encoded part, FRG-171), issues and merge requests by their `iid`,
//! notes for comments, award emoji for reactions (taking one back needs the id of the account's own award), `state_event` for closing and reopening, labels as one comma
//! separated text, and a draft merge request as the title `Draft: ...`. Every write sends one request per step and never repeats one (FRG-183); a label the project does not
//! have is refused and never created (GitLab would create it without a word); a read the write needs first that fails refuses the write, because nothing was sent yet.

use super::map::{self, Ctx};
use super::{array, project, segment, web_base};
use crate::backend::Cx;
use crate::error::ForgeError;
use crate::page::next_page;
use crate::parse::text;
use crate::write::{after_404, after_write, all_pages, before_write, comment_id, is_user, number, refused, repo_ok, result_of, sent_json, unreadable, NewPull, Page, Wrote};
use serde_json::{json, Value};
use shale_source_protocol::{ForgeActResult, ForgeAction, ForgeItemKind, ForgeOpenState, ForgeTarget};

/// The page size of every list the add-on reads here.
const PAGE: u32 = 100;

/// The page of a list answer: its elements and whether GitLab has another page (`x-next-page`, `Link`, or a full page).
pub(super) fn page_of(reply: &crate::client::Reply, page: u32, done: impl FnOnce(&[Value]) -> bool) -> Result<Page, ForgeError> {
    let items = array(reply)?;
    let more = next_page(page, PAGE, items.len(), reply.header("link"), reply.header("x-next-page")).is_some();
    let done = done(&items);
    Ok(Page { items, more, done })
}

/// The project, the part of the path of the kind of item and the `iid`, after they were checked.
pub(super) fn item_path(repo: &str, kind: ForgeItemKind, n: u64) -> Wrote<String> {
    repo_ok(repo)?;
    let Some(seg) = segment(kind) else { return Err(refused("Only issues and merge requests take this write.")) };
    Ok(format!("/projects/{}/{seg}/{}", project(repo), number(n)?))
}

/// The path the award emoji of a target hang on: the item or one of its notes.
pub(super) fn award_base(repo: &str, target: &ForgeTarget) -> Wrote<String> {
    match target {
        ForgeTarget::Item { kind, number } => item_path(repo, *kind, *number),
        ForgeTarget::Comment { kind, number, id } => Ok(format!("{}/notes/{}", item_path(repo, *kind, *number)?, comment_id(id)?)),
        ForgeTarget::Unknown => Err(refused("This target is not known to this version of Shale.")),
    }
}

/// The name of GitLab's emoji for a reaction of the protocol (the inverse of the reading in `map`).
pub(super) fn award_name(content: &str) -> Wrote<&'static str> {
    Ok(match content {
        "+1" => "thumbsup",
        "-1" => "thumbsdown",
        "laugh" => "laughing",
        "hooray" => "tada",
        "confused" => "confused",
        "heart" => "heart",
        "rocket" => "rocket",
        "eyes" => "eyes",
        _ => return Err(refused("This reaction is not one of the eight Shale knows.")),
    })
}

/// Every award emoji of a target.
pub(super) fn award_list(cx: &Cx, base: &str) -> Result<Vec<Value>, ForgeError> {
    all_pages(|page| page_of(&cx.get(&format!("{base}/award_emoji?per_page={PAGE}&page={page}"), None)?, page, |_| false))
}

/// The names of the labels of a project.
fn project_labels(cx: &Cx, repo: &str) -> Result<Vec<String>, ForgeError> {
    let list = all_pages(|page| page_of(&cx.get(&format!("/projects/{}/labels?per_page={PAGE}&page={page}", project(repo)), None)?, page, |_| false))?;
    Ok(list.iter().filter_map(|l| l.get("name").and_then(Value::as_str).map(str::to_string)).collect())
}

/// The labels as GitLab takes them (one text, names separated by commas). A label the project does not have is refused, and so is a name with a comma in it, which the
/// text cannot carry.
pub(super) fn label_text(cx: &Cx, repo: &str, names: &[String]) -> Wrote<String> {
    if names.is_empty() {
        return Ok(String::new());
    }
    let known = before_write(project_labels(cx, repo), "The labels of the project could not be read")?;
    for name in names {
        if name.contains(',') || !known.contains(name) {
            return Err(refused(format!("The project has no usable label {:?}. Shale does not create labels: add it on the forge first. Nothing was written.", crate::sanitize::line(name, 64))));
        }
    }
    Ok(names.join(","))
}

/// The title of a merge request: a draft one is named so by the prefix GitLab reads.
pub(super) fn pull_title(title: &str, draft: bool) -> String {
    if draft {
        format!("Draft: {title}")
    } else {
        title.to_string()
    }
}

/// The item of an answer of GitLab. An answer that cannot be read is "not sure": the forge took the request.
fn read_item(cx: &Cx, repo: &str, v: &Value, kind: ForgeItemKind) -> Wrote<ForgeActResult> {
    Ok(ForgeActResult::Item { item: unreadable(map::item(Ctx { account: &cx.account.id, repo }, v, kind), "the request")? })
}

/// A note on an issue or merge request.
fn comment(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64, body: &str) -> Wrote<ForgeActResult> {
    let item = item_path(repo, kind, n)?;
    let v = sent_json(cx, "POST", &format!("{item}/notes"), Some(&json!({ "body": body })))?;
    let web = format!("{}/{repo}/-/{}/{n}", web_base(cx), if kind == ForgeItemKind::Pull { "merge_requests" } else { "issues" });
    let note = map::note(&v, &web).unwrap_or_else(|| Err("a note that GitLab wrote itself".to_string()));
    Ok(ForgeActResult::Comment { comment: unreadable(note, "the comment")? })
}

/// An award put on, or the account's own taken back; the answer is the awards of the target afterwards.
fn react(cx: &Cx, repo: &str, target: &ForgeTarget, content: &str, remove: bool) -> Wrote<ForgeActResult> {
    let base = award_base(repo, target)?;
    let name = award_name(content)?;
    let login = before_write(crate::write::own_login(cx, "username"), "Shale could not find out who the token belongs to")?;
    if remove {
        let list = before_write(award_list(cx, &base), "The reactions could not be read")?;
        let own = list.iter().find(|a| text(a, "name") == name && is_user(a, "user", "username", &login)).and_then(|a| a.get("id")).and_then(Value::as_u64);
        if let Some(id) = own {
            // a 404: the host may have sent the DELETE twice and the first have worked, so look at what is there now
            if let Err(refusal) = cx.send_delete(&format!("{base}/award_emoji/{id}"), None)? {
                let there = |list: Vec<Value>| list.iter().any(|a| text(a, "name") == name && is_user(a, "user", "username", &login));
                after_404(refusal, award_list(cx, &base).map(there))?;
            }
        }
    } else {
        cx.send("POST", &format!("{base}/award_emoji"), Some(&json!({ "name": name })))?;
    }
    let list = after_write(award_list(cx, &base), "The reactions could not be read afterwards")?;
    Ok(ForgeActResult::Reactions { reactions: map::reactions_with_mine(&list, &login) })
}

/// A new issue, with labels the project has.
fn create_issue(cx: &Cx, repo: &str, title: &str, body: &str, labels: &[String]) -> Wrote<ForgeActResult> {
    repo_ok(repo)?;
    let labels = label_text(cx, repo, labels)?;
    let mut data = json!({ "title": title, "description": body });
    if !labels.is_empty() {
        data["labels"] = Value::String(labels);
    }
    let v = sent_json(cx, "POST", &format!("/projects/{}/issues", project(repo)), Some(&data))?;
    read_item(cx, repo, &v, ForgeItemKind::Issue)
}

/// An issue or merge request closed or reopened.
fn set_state(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64, state: ForgeOpenState) -> Wrote<ForgeActResult> {
    let event = match state {
        ForgeOpenState::Open => "reopen",
        ForgeOpenState::Closed => "close",
        ForgeOpenState::Unknown => return Err(refused("This state is not known to this version of Shale.")),
    };
    let v = sent_json(cx, "PUT", &item_path(repo, kind, n)?, Some(&json!({ "state_event": event })))?;
    read_item(cx, repo, &v, kind)
}

/// A new merge request from the branch `head` into `base`; a draft one has the title `Draft: ...`.
fn create_pull(cx: &Cx, repo: &str, pull: &NewPull) -> Wrote<ForgeActResult> {
    repo_ok(repo)?;
    let data = json!({ "source_branch": pull.head, "target_branch": pull.base, "title": pull_title(pull.title, pull.draft), "description": pull.body });
    let v = sent_json(cx, "POST", &format!("/projects/{}/merge_requests", project(repo)), Some(&data))?;
    read_item(cx, repo, &v, ForgeItemKind::Pull)
}

/// The labels of an issue or merge request set to exactly these (GitLab replaces the old ones); the answer is the item.
fn set_labels(cx: &Cx, repo: &str, kind: ForgeItemKind, n: u64, names: &[String]) -> Wrote<ForgeActResult> {
    let path = item_path(repo, kind, n)?;
    let labels = label_text(cx, repo, names)?;
    let v = sent_json(cx, "PUT", &path, Some(&json!({ "labels": labels })))?;
    read_item(cx, repo, &v, kind)
}

/// The write of `action` (FRG-180), as the typed result of FRG-188.
pub(super) fn act(cx: &Cx, action: &ForgeAction) -> ForgeActResult {
    result_of(match action {
        ForgeAction::Comment { repo, kind, number, body } => comment(cx, repo, *kind, *number, body),
        ForgeAction::React { repo, target, content, remove } => react(cx, repo, target, content, *remove),
        ForgeAction::CreateIssue { repo, title, body, labels } => create_issue(cx, repo, title, body, labels),
        ForgeAction::SetState { repo, kind, number, state } => set_state(cx, repo, *kind, *number, *state),
        ForgeAction::CreatePull { repo, head, base, title, body, draft } => create_pull(cx, repo, &NewPull { head, base, title, body, draft: *draft }),
        ForgeAction::SetLabels { repo, kind, number, labels } => set_labels(cx, repo, *kind, *number, labels),
        ForgeAction::Unknown => Err(refused("This kind of write is not known to this version of Shale.")),
    })
}
