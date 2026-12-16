//! The review before a push (XWIKI-179 to XWIKI-184, EXT-320, #1414, #1179): `sink/review` asks, read-only, what a push of some notes would do to each page, and
//! gives the window the text on the server now and the text Shale would write. It makes the same reads and decisions as the push up to the first write
//! ([`crate::push::decide`]); **it writes nothing, to the XWiki or to a file**, and it never stores a text.
//!
//! The text shown for a page is [`view`]: its title on the first line, an empty line, then the text. Its SHA-256 is the hash both sides compare (a change of the
//! title alone is a change). A text that is not [`review_text_fits`] is not carried (`too_large`), and one answer carries at most [`MAX_REVIEW_ANSWER_TEXT`] bytes of text as JSON; the whole answer is [`SinkReviewed::fitted`] to one line (EXT-320, EXT-203).

use crate::client::{Client, Error, Here, Kind, Remote};
use crate::config::Config;
use crate::files;
use crate::plan::{layout, Entries, Page};
use crate::push::{attachments_as_sent, decide, load_page, text_hash, who, Decision, Outcome, Run, State, Stored};
use crate::sink::read_plan;
use sha2::{Digest, Sha256};
use shale_addon_sdk::host::Host;
use shale_source_protocol::{
    push_task_key, review_text_fits, review_text_json_len, FileChange, Refusal, RefusalKind, ReviewFile, ReviewPage, ReviewRemote, ReviewState, ReviewText, SinkOutcome, SinkReview, SinkReviewed, MAX_REVIEW_ANSWER_TEXT, MAX_REVIEW_FILES,
    MAX_REVIEW_PAGES,
};
use std::collections::HashSet;

/// The lowercase hex SHA-256 of a text.
pub(crate) fn sha(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The text that is shown and compared for a page: the title, an empty line, the text.
pub(crate) fn view(title: &str, content: &str) -> String {
    format!("{title}\n\n{content}")
}

fn text_of(shown: &str, budget: &mut usize) -> ReviewText {
    let big = !review_text_fits(shown);
    let cost = if big { 0 } else { review_text_json_len(shown) };
    let room = !big && budget.saturating_add(cost) <= MAX_REVIEW_ANSWER_TEXT;
    if room {
        *budget += cost;
    }
    ReviewText { sha256: sha(shown), bytes: shown.len() as u64, text: room.then(|| shown.to_string()), too_large: big, text_omitted: !big && !room }
}

fn failed(outcome: SinkOutcome, why: impl Into<String>) -> SinkReviewed {
    SinkReviewed { outcome, summary: why.into(), pages: Vec::new() }
}

/// `sink/review` (EXT-320): the pages of the notes `only`, read from the XWiki, with what a push would do to each.
pub fn review(host: &mut dyn Host, p: &SinkReview) -> SinkReviewed {
    let cfg = match Config::from_settings(&p.settings, &p.vault_name) {
        Ok(c) => c,
        Err(why) => return failed(SinkOutcome::Failed, why),
    };
    let entries = match read_plan(host, &p.run) {
        Ok(e) => e,
        Err(why) => return failed(SinkOutcome::Failed, why),
    };
    let by_kind = Entries::of(&entries);
    let lay = layout(&cfg, &Entries::note_keys(&entries));
    let task = push_task_key(crate::ID, &p.sink);
    let only: HashSet<String> = p.only.iter().cloned().collect();
    let run = Run {
        run: &p.run,
        input: &p.input,
        output: &p.output,
        dry_run: true,
        cfg: &cfg,
        entries: &by_kind,
        layout: &lay,
        task: &task,
        now: 0,
        only: Some(&only),
        outside: &p.outside,
        overwrite: &[],
        held: &[],
        left_out: &[],
        left_out_truncated: false,
    };
    let mut client = Client::new(&p.sink, &cfg).with_output(&p.output);
    let mut state = match files::read_state(&p.state) {
        Ok(s) => s,
        Err(why) => return failed(SinkOutcome::Failed, why),
    };
    let mut out = Outcome::default();
    match client.check(host) {
        Ok(v) => out.server_version = v,
        Err(e) => return failed(if matches!(e.kind, Kind::Login | Kind::Session) { SinkOutcome::Auth } else { SinkOutcome::Failed }, e.message),
    }
    // the state is about one server and wiki (XWIKI-003): another one's pages are not Shale's
    if state.server != cfg.server || !state.wiki.eq_ignore_ascii_case(client.wiki()) {
        state = State::default();
    }
    let mut pages = Vec::new();
    let mut budget = 0usize;
    for key in p.only.iter().take(MAX_REVIEW_PAGES).filter(|k| lay.refs.contains_key(*k)) {
        if host.cancelled() {
            break;
        }
        match review_page(host, &mut client, &run, &state, key, &mut budget) {
            Ok(Some(page)) => pages.push(page),
            Ok(None) => {}
            Err(e) => return failed(if matches!(e.kind, Kind::Login | Kind::Session) { SinkOutcome::Auth } else { SinkOutcome::Failed }, e.message),
        }
    }
    // the answer is one line of the protocol: what does not fit is set aside with its hash, never cut (EXT-320, EXT-203)
    SinkReviewed { outcome: SinkOutcome::Done, summary: String::new(), pages }.fitted()
}

/// The review of one page; `None` when the note cannot be made into a page or the page cannot be read (the window says nothing of it, the push will).
fn review_page(host: &mut dyn Host, client: &mut Client, r: &Run, state: &State, key: &str, budget: &mut usize) -> Result<Option<ReviewPage>, Error> {
    let Some(page_ref) = r.layout.refs.get(key) else { return Ok(None) };
    let reference = page_ref.reference();
    let Ok(page) = load_page(host, r, key) else { return Ok(None) };
    let hash = text_hash(&page.title, &page.content);
    let remote = match client.page_and_files(host, &page.page) {
        Ok(found) => found,
        Err(e) if e.kind == Kind::Page => return Ok(None),
        Err(e) => return Err(e),
    };
    let stored = state.pages.get(&reference);
    let mut decision = decide(remote.as_ref(), stored, &hash, (&page.title, &page.content));
    if let (Decision::TakeOver(why), Some(st)) = (decision.clone(), stored) {
        match attachments_as_sent(host, client, &page.page, st, remote.as_ref()) {
            Ok(true) => {}
            Ok(false) => decision = Decision::Refuse(why),
            Err(e) if e.kind == Kind::Page => decision = Decision::Refuse(why),
            Err(e) => return Err(e),
        }
    }
    let (files, files_over, to_send) = files_of(host, client, &page, remote.as_ref(), stored)?;
    let (state_of, refusal) = match &decision {
        Decision::Create => (ReviewState::New, None),
        Decision::Update => (ReviewState::Changed, None),
        Decision::Same | Decision::TakeOver(_) if to_send => (ReviewState::Changed, None),
        Decision::Same | Decision::TakeOver(_) => (ReviewState::Same, None),
        Decision::Refuse(why) => {
            let kind = match (remote.as_ref(), stored) {
                (None, _) => RefusalKind::RemoteDeleted,
                (Some(_), None) => RefusalKind::NotOurs,
                (Some(_), Some(_)) => RefusalKind::RemoteChanged,
            };
            (ReviewState::Refused, Some(Refusal { kind, why: why.clone() }))
        }
    };
    let remote_info = remote.as_ref().map(|x| ReviewRemote { version: x.version.clone(), author: who(&x.author).to_string(), modified: x.modified.clone() });
    let remote_text = match remote.as_ref().map(|x| (&x.title, &x.content)) {
        Some((Some(title), Some(content))) => text_of(&view(title, content), budget),
        _ => ReviewText::default(),
    };
    let new_text = text_of(&view(&page.title, &page.content), budget);
    Ok(Some(ReviewPage { key: key.to_string(), reference, state: state_of, refusal, remote: remote_info, remote_text, new_text, files, files_over }))
}

/// The files of the page that a push would send, with what the server has of each (EXT-320): `replaced` when a file of that name is there that is not Shale's own
/// in the version the state says, `new` and `missing` for what is not there. `true` second when there are more changes than a window names or a file could not be
/// asked for (the page then cannot be overwritten in the window); `true` third when the push would send at least one file.
fn files_of(host: &mut dyn Host, client: &mut Client, page: &Page, remote: Option<&Remote>, stored: Option<&Stored>) -> Result<(Vec<ReviewFile>, bool, bool), Error> {
    let names: Vec<&str> = page.attachments.iter().map(|a| a.name.as_str()).collect();
    if names.is_empty() {
        return Ok((Vec::new(), false, false));
    }
    let known = remote.and_then(|x| x.files.as_deref());
    let there = if remote.is_none() {
        names.iter().map(|n| (n.to_string(), Here::Gone)).collect()
    } else {
        match client.attachments_named(host, &page.page, known, &names) {
            Ok(t) => t,
            Err(e) if e.kind == Kind::Page => return Ok((Vec::new(), true, true)),
            Err(e) => return Err(e),
        }
    };
    let (mut files, mut over, mut to_send) = (Vec::new(), false, false);
    for a in &page.attachments {
        let ours = stored.is_some_and(|s| remote.is_some() && s.attachments.contains_key(&a.name));
        let hash_same = stored.is_some_and(|s| s.attachments.get(&a.name) == Some(&a.hash));
        let here = there.iter().find(|(n, _)| *n == a.name).map(|(_, h)| h);
        let (change, server) = match here {
            None | Some(Here::Gone) => {
                to_send = true;
                (if ours { FileChange::Missing } else { FileChange::New }, String::new())
            }
            Some(Here::Unclear(_)) => {
                over = true;
                continue;
            }
            Some(Here::Listed(v)) => {
                let unchanged_ours = ours && stored.is_some_and(|s| s.attachment_versions.get(&a.name) == Some(v));
                if unchanged_ours && hash_same {
                    continue;
                }
                to_send = true;
                (if unchanged_ours { FileChange::Changed } else { FileChange::Replaced }, v.clone())
            }
            Some(Here::Unlisted) => {
                if ours && hash_same {
                    // there, and what was sent: nothing is sent; nothing to say
                    continue;
                }
                to_send = true;
                // the version is not told (a hidden page): whether somebody replaced it cannot be known
                (if ours { FileChange::Unknown } else { FileChange::Replaced }, "present".to_string())
            }
        };
        files.push(ReviewFile { name: a.name.clone(), change, server, sent_sha256: a.content_sha256.clone() });
    }
    if files.len() > MAX_REVIEW_FILES {
        over = true;
        files.truncate(MAX_REVIEW_FILES);
    }
    Ok((files, over, to_send))
}
