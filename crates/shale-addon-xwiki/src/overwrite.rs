//! Overwriting a page that a push refuses (XWIKI-183, XWIKI-188, EXT-321, #1179): only a page the person ticked in the window, and only for what was shown.
//! The page, its text and its files are read again and compared with the confirmation; **any difference writes nothing** and the page goes to `stale`, so the
//! window shows it anew. What is written is the guarded save of XWIKI-173 with the version and date of the page as it is right before the save (so XWiki itself
//! refuses a page that changed meanwhile), for a page of text only too: the plain `PUT` has no guard and is never used here. A page deleted in the wiki is made
//! new only with the guarded create (XWIKI-176). A merge, a lost answer and a failed save are never stored as Shale's (XWIKI-173, XWIKI-177, XWIKI-178).

use crate::client::{Client, Error, Remote};
use crate::one_version::{self, Ended};
use crate::plan::Page;
use crate::push::{problem, text_hash, wanted_files, who, Decision, Outcome, Run, Seen, State, Stored};
use crate::review::{sha, view};
use crate::sent_before;
use shale_addon_sdk::host::Host;
use shale_source_protocol::{review_text_fits, SinkOverwrite, MAX_REVIEW_TEXT};

/// Why the page as it is now is not the page that was shown, or none when it is the same (XWIKI-183). `remote` is what the server has now.
fn differs(remote: Option<&Remote>, page: &Page, o: &SinkOverwrite) -> Option<String> {
    match remote {
        None if !o.remote_sha256.is_empty() => return Some("the page is not in the XWiki any more".into()),
        None => {}
        Some(_) if o.remote_sha256.is_empty() => return Some("the page is in the XWiki now, it was not there when the window was drawn".into()),
        Some(rem) => {
            if rem.version != o.version || rem.modified != o.modified {
                return Some(format!("the page changed in the XWiki since the window was drawn (version {} by {}, {})", rem.version, who(&rem.author), rem.modified));
            }
            match (&rem.title, &rem.content) {
                (Some(title), Some(content)) if sha(&view(title, content)) == o.remote_sha256 => {}
                _ => return Some("the text of the page in the XWiki is not the one that was shown".into()),
            }
        }
    }
    // a text the window cannot show is not overwritten from it (XWIKI-183): the review gives no tick for it, and a confirmation made by hand is refused here too
    let new_view = view(&page.title, &page.content);
    let remote_view = remote.and_then(|r| Some(view(r.title.as_ref()?, r.content.as_ref()?)));
    if !review_text_fits(&new_view) || remote_view.as_deref().is_some_and(|v| !review_text_fits(v)) {
        return Some(format!("a text over {} KB is too large to be shown, so it is not overwritten from the window", MAX_REVIEW_TEXT / 1024));
    }
    (sha(&new_view) != o.new_sha256).then(|| "what Shale would write is not the text that was shown (the note or one it links to changed)".to_string())
}

/// A confirmed overwrite is not written: nothing was changed, the refusal stands and the key is `stale` (EXT-321).
fn stale(out: &mut Outcome, (key, reference, refusal): (&str, &str, &str), why: String) {
    out.refused.push(problem(key, reference, refusal.to_string()));
    out.stale.push((key.to_string(), format!("{reference} was not overwritten: {why}; it is shown again")));
}

/// XWIKI-190: the page that existed and is overwritten (or, in a dry run, would be) may hold a private comment that an earlier push sent: the overwrite takes it off the page and the
/// XWiki keeps it in the history, which is said as for any update. A page that did not exist, or that is not Shale's, says nothing.
fn old_comment(key: &str, (remote, stored): (Option<&Remote>, Option<&Stored>), page: &Page, dry_run: bool) -> Option<String> {
    sent_before::warning(key, stored, remote, (&page.title, &page.content), &Decision::Update, dry_run)
}

/// The confirmed overwrite of one refused page. `state` and `out` are the run's; `(key, reference, page, refusal)` the page and the words of its refusal; `remote`
/// and `stored` what the server has and what the state holds. An `Err` is a login or server problem that ends the run.
pub(crate) fn go(
    host: &mut dyn Host,
    client: &mut Client,
    r: &Run,
    (state, out): (&mut State, &mut Outcome),
    (key, reference, page, refusal): (&str, &str, &Page, &str),
    (remote, stored): (Option<&Remote>, Option<&Stored>),
    o: &SinkOverwrite,
) -> Result<(), Error> {
    if let Some(why) = differs(remote, page, o) {
        stale(out, (key, reference, refusal), why);
        return Ok(());
    }
    let create = remote.is_none();
    let before = if create { Stored::default() } else { stored.cloned().unwrap_or_default() };
    let wanted = wanted_files(host, client, r, (reference, page), create, (&before, &*state, remote.and_then(|x| x.files.as_deref())), out)?;
    if r.dry_run {
        out.warnings.push(format!("{reference}: would be overwritten, as confirmed"));
        out.warnings.extend(old_comment(key, (remote, stored), page, true));
        return Ok(());
    }
    let hash = text_hash(&page.title, &page.content);
    let decision = if create { Decision::Create } else { Decision::Update };
    let seen = Seen { state: &*state, decision: &decision, key, reference, page, hash: &hash, remote, stored };
    let mut now = before;
    match one_version::save_confirmed(host, client, r, &seen, &wanted, (o, &mut now), out)? {
        Ended::Saved(arrived) => {
            let (list, said) = match remote {
                None => (&mut out.created, format!("{reference}: the page was deleted in the XWiki and is made new, as confirmed")),
                Some(rem) => {
                    (&mut out.changed, format!("{reference}: overwritten, as confirmed; the old text is version {} (by {}, {}) in the history of the page in the XWiki, restore it there", rem.version, who(&rem.author), rem.modified))
                }
            };
            list.push(reference.to_string());
            out.overwritten.push((key.to_string(), said));
            out.warnings.extend(old_comment(key, (remote, stored), page, false));
            out.attachments += arrived.len();
            now.note = key.to_string();
            now.sent = page.entry_hash.clone();
            state.pages.insert(reference.to_string(), now);
            out.unsaved += 1;
        }
        Ended::Refused(why) => stale(out, (key, reference, refusal), why),
        Ended::Failed(why) => out.failed.push(problem(key, reference, format!("not stored as Shale's: {why}"))),
        Ended::Fallback(why) => out.failed.push(problem(key, reference, format!("not overwritten, nothing was written{}{why}", if why.is_empty() { "" } else { ": " }))),
        Ended::AtOnce(version, _) => {
            out.failed.push(problem(key, reference, format!("not overwritten: this XWiki stores an uploaded file at once (version {version}), so the page was not saved with its files; the page is not stored as Shale's")))
        }
    }
    Ok(())
}
