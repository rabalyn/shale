//! One version for a page and its files (XWIKI-172 to XWIKI-178, #1412). A page that has a file to send is not made of a `PUT` of its text and one version for
//! each file: the files are uploaded as the XWiki's editor does it, kept by the server in the session until the page is saved, and one form post of
//! `/bin/save/…` saves the text and names the files, so the page has **one** new version. Everything that can lose or hide somebody's work is checked, in this order:
//!
//! 1. before anything is sent: no file of that name that a colleague replaced or that Shale did not send ([`colleagues_files`]), a name the address can carry;
//! 2. after the first upload the page's history says whether the server kept the file or stored it at once ([`first_upload`], XWIKI-174);
//! 3. right before the save the page is read again and the save carries its version and date, so the server itself refuses a page that changed in between
//!    ([`guard_of`], XWIKI-173);
//! 4. whatever the server answers, the page is read back and only a version that is exactly Shale's own, with Shale's text and every file, is taken as Shale's
//!    ([`verify`], XWIKI-177); a `302`, a lost answer, a merge and a 5xx are never taken for a success (XWIKI-173, XWIKI-178).
//!
//! What cannot be done this way (a name of the address, a file at the size limit, a server that stores an upload at once, a form over the server's limit, a
//! missing token) is **not an error**: nothing was written, and the page goes the old way ([`Ended::Fallback`]), with a line of the result where it is news.

use crate::client::{bin_path, Client, Error, Here, Kind, Revision, Saved, MAX_ATTACHMENT, MAX_PAGE};
use crate::files;
use crate::moment::editing_version_date;
use crate::multipart;
use crate::plan::Attached;
use crate::push::{changed_since, explained_by_us, is_what_we_send, open, remember_attachment_versions, Decision, Outcome, Run, Seen, Stored, Wanted};
use shale_addon_sdk::host::Host;

/// How many more versions than Shale's own the history is asked for.
const HISTORY_ASK: usize = 10;

/// How the one-version save of a page ended.
pub(crate) enum Ended {
    /// the page and its files are one new version, read back: this many files are there with their content, the stored entry is made
    Saved(usize),
    /// nothing was written: the page goes the old way; the words say why (empty: nothing to say)
    Fallback(String),
    /// the server stored the first upload at once: that version is Shale's own (this is it), the page goes the old way, the line is in the result already
    AtOnce(String),
    /// the page is refused as XWIKI-003 says (a colleague's change or file); nothing of it is stored
    Refused(String),
    /// the page is not what Shale sent, or what happened is not clear: nothing of it is stored as Shale's, the words say what is where
    Failed(String),
}

/// The page of one save and what is asked of it.
struct Job<'a> {
    seen: &'a Seen<'a>,
    r: &'a Run<'a>,
    files: Vec<&'a Attached>,
    /// a page that the decision says is new
    create: bool,
    /// the version the decision rests on; none for a new page
    known: Option<String>,
}

/// What the page is right before the save.
enum Guard {
    New,
    At { version: String, date: i64 },
}

enum Check {
    Clear,
    Refuse(String),
    Fallback(String),
}

/// Saves the page and the files `wanted` as one version (XWIKI-172). An `Err` is a login or server problem that ends the run; everything else is an [`Ended`].
pub(crate) fn save(host: &mut dyn Host, client: &mut Client, r: &Run, seen: &Seen, wanted: &[Wanted], now: &mut Stored, out: &mut Outcome) -> Result<Ended, Error> {
    let job = Job { seen, r, files: wanted.iter().map(|w| w.file).collect(), create: matches!(seen.decision, Decision::Create), known: seen.remote.map(|x| x.version.clone()) };
    if let Some(why) = unsuitable(client, &job) {
        return Ok(Ended::Fallback(why));
    }
    match colleagues_files(host, client, &job)? {
        Check::Clear => {}
        Check::Refuse(why) => return Ok(Ended::Refused(why)),
        Check::Fallback(why) => return Ok(Ended::Fallback(why)),
    }
    let token = match client.fresh_form_token(host) {
        Ok(t) => t,
        Err(e) if e.kind == Kind::Page => return Ok(Ended::Fallback(format!("{}: {}, so the page goes the old way", seen.reference, e.message))),
        Err(e) => return Err(e),
    };
    if let Some(ended) = upload_all(host, client, &job, &token, now, out)? {
        return Ok(ended);
    }
    let guard = match guard_of(host, client, &job)? {
        Ok(g) => g,
        Err(ended) => return Ok(ended),
    };
    let owned = fields(&job, &token, &guard);
    let form: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let answer = client.save_page(host, &seen.page.page, &form);
    settle(host, client, &job, answer, now, out)
}

/// Whether the page cannot be saved this way at all (nothing is sent then): the server stored an upload at once earlier in the run, a name that the address of
/// `/bin/` cannot carry, a file so near the limit that its upload body would pass it (XWIKI-175), a text that the old way refuses in its own words.
fn unsuitable(client: &Client, job: &Job) -> Option<String> {
    let reference = job.seen.reference;
    if client.temporary_uploads() == Some(false) || job.seen.page.content.len() > MAX_PAGE {
        return Some(String::new());
    }
    if bin_path(&job.seen.page.page).is_none() {
        return Some(format!("{reference}: a name of the page cannot be used in the address of a save, so its files are sent one by one"));
    }
    if job.files.iter().any(|a| a.size + multipart::SLACK > MAX_ATTACHMENT) {
        return Some(format!("{reference}: a file is too big to be sent with the page in one body, so its files are sent one by one"));
    }
    None
}

/// XWIKI-172: **a file that a colleague replaced, or one of the name of a file to send that Shale did not send, means refuse** (the save of the page would replace
/// it without a word, the server does not notice a file). Read before the first upload: every file to send that the page has now is compared with the state.
fn colleagues_files(host: &mut dyn Host, client: &mut Client, job: &Job) -> Result<Check, Error> {
    let Some(stored) = job.seen.stored.filter(|_| !job.create) else { return Ok(Check::Clear) };
    let names: Vec<&str> = job.files.iter().map(|a| a.name.as_str()).collect();
    let there = match client.attachments_named(host, &job.seen.page.page, &names) {
        Ok(t) => t,
        Err(e) if e.kind == Kind::Page => return Ok(Check::Fallback(format!("{}: the files of the page could not be asked for ({}), so the page goes the old way", job.seen.reference, e.message))),
        Err(e) => return Err(e),
    };
    for (name, here) in there {
        let ours = stored.attachments.contains_key(&name);
        let why = match here {
            Here::Gone => continue,
            Here::Listed(version) if !ours => format!("a file {name} is in the XWiki (version {version}) and Shale did not send it"),
            Here::Listed(version) => match stored.attachment_versions.get(&name) {
                Some(sent) if *sent != version => format!("the file {name} was replaced in the XWiki since Shale sent it (version {version} instead of {sent})"),
                _ => continue,
            },
            Here::Unlisted if !ours => format!("a file {name} is in the XWiki and Shale did not send it"),
            Here::Unlisted => continue,
            Here::Unclear(why) => format!("the file {name} could not be asked for ({why})"),
        };
        return Ok(Check::Refuse(why));
    }
    Ok(Check::Clear)
}

/// Uploads every file as an upload the server keeps until the page is saved (XWIKI-175). The body is written to the output folder, sent from there, and emptied
/// again whatever the answer was. After the first one the history says what the server did with it ([`first_upload`]). `None` when every file went up.
fn upload_all(host: &mut dyn Host, client: &mut Client, job: &Job, token: &str, now: &mut Stored, out: &mut Outcome) -> Result<Option<Ended>, Error> {
    let reference = job.seen.reference;
    for (n, file) in job.files.iter().enumerate() {
        let (body, boundary) = match prepare(host, job, file) {
            Ok(made) => made,
            Err(why) => return Ok(Some(Ended::Fallback(format!("{reference}: {why}, so the page goes the old way")))),
        };
        let sent = client.upload_temporary(host, &job.seen.page.page, &body, &boundary, token);
        if let Err(why) = files::empty_output(job.r.output, &body) {
            out.warnings.push(format!("{reference}: the body of the upload of {} could not be emptied ({why})", file.name));
        }
        if n == 0 {
            if let Some(ended) = first_upload(host, client, job, (*file, sent.is_ok()), now, out)? {
                return Ok(Some(ended));
            }
        }
        match sent {
            Ok(()) => {}
            Err(e) if e.kind == Kind::Page => return Ok(Some(Ended::Fallback(format!("{reference}: {}: {}, so the page goes the old way", file.name, e.message)))),
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// The multipart body of one file written to the output folder: its plain name and the boundary (XWIKI-175). The copy is read from the input folder.
fn prepare(host: &mut dyn Host, job: &Job, file: &Attached) -> Result<(String, String), String> {
    let copy = open(host, job.r.run, &file.key, file.block).map_err(|why| format!("{}: {why}", file.name))?;
    let bytes = files::read_copy(job.r.input, &copy)?;
    if bytes.len() as u64 != file.size {
        return Err(format!("{}: the copy is not as large as the plan says", file.name));
    }
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let boundary = multipart::boundary(&file.name, &bytes, seed);
    let name = files::write_upload(job.r.output, &multipart::body(&boundary, &file.name, &bytes))?;
    Ok((name, boundary))
}

/// XWIKI-174: the answer of an upload looks the same whether the server kept the file until the save or stored it at once (own version of the page), so after the
/// **first** upload the page is read. Its version is where it was: the server keeps uploads, and that is remembered for the run. The page has a new version that
/// is exactly one of Shale's own (the history, [`explained_by_us`]): the file was stored at once; that version is counted as Shale's, the page and the rest of the
/// run go the old way, with one line. Any other new version is a colleague's change: the page is refused, and for a new page that exists now: it is reported.
fn first_upload(host: &mut dyn Host, client: &mut Client, job: &Job, (file, sent): (&Attached, bool), now: &mut Stored, out: &mut Outcome) -> Result<Option<Ended>, Error> {
    let page = &job.seen.page.page;
    let reference = job.seen.reference;
    let after = match client.page(host, page) {
        Ok(a) => a,
        Err(e) if e.kind == Kind::Page => return Ok(Some(Ended::Fallback(format!("{reference}: the page could not be read after the first upload ({}), so the page goes the old way", e.message)))),
        Err(e) => return Err(e),
    };
    let unchanged = match (&job.known, &after) {
        (None, None) => true,
        (Some(known), Some(a)) => a.version == *known,
        _ => false,
    };
    if unchanged {
        if sent {
            client.set_temporary_uploads(true);
        }
        return Ok(None);
    }
    let history = client.history(host, page, 1 + HISTORY_ASK).ok();
    let me = client.session_user().map(str::to_string);
    let Some(a) = after else { return Ok(Some(Ended::Refused(format!("it was deleted in the XWiki while Shale was sending its files ({reference})")))) };
    let ours = match (&job.known, &history) {
        (Some(known), history) => explained_by_us(known, history.as_deref(), 1, me.as_deref()),
        (None, Some(history)) => history.len() == 1 && same_user(&history[0].modifier, me.as_deref()) && history[0].version == a.version,
        (None, None) => false,
    };
    if !ours {
        let shown = history.as_deref().map(versions_text).unwrap_or_default();
        let said = match &job.known {
            Some(known) => format!("{} while Shale was sending its files", changed_since(&a, known)),
            None => format!("the page was made in the XWiki while Shale was sending its files (version {} by {}; the versions: {shown})", a.version, a.author),
        };
        return Ok(Some(Ended::Refused(said)));
    }
    client.set_temporary_uploads(false);
    if client.verify_attachment(host, page, &file.name, file.size, &file.content_sha256).is_ok() {
        now.attachments.insert(file.name.clone(), file.hash.clone());
    }
    out.warnings.push("this XWiki stores an uploaded file at once, as a version of its page, instead of keeping it until the page is saved: the files of this run are sent one by one, each as a version of its page".to_string());
    Ok(Some(Ended::AtOnce(a.version)))
}

/// Whether `user` is `me` as the history and the session name a user (`xwiki:XWiki.ada`, `XWiki.ada`), ignoring the wiki prefix and the case.
fn same_user(user: &str, me: Option<&str>) -> bool {
    let norm = |u: &str| u.trim().trim_start_matches("xwiki:").to_ascii_lowercase();
    me.is_some_and(|me| norm(user) == norm(me))
}

/// `3.2 by shale, 3.1 by ada`: the versions of a history, newest first, for the words of a report.
fn versions_text(history: &[Revision]) -> String {
    history.iter().map(|v| format!("{} by {}", v.version, v.modifier.rsplit('.').next().unwrap_or(&v.modifier))).collect::<Vec<_>>().join(", ")
}

/// The page right before the save (XWIKI-173): its version and date become the guard of the form, which the server compares with the page it has. A page that is
/// not the one the decision rests on (a colleague's version meanwhile, a page made meanwhile that Shale took for new, a page deleted) is refused.
fn guard_of(host: &mut dyn Host, client: &mut Client, job: &Job) -> Result<Result<Guard, Ended>, Error> {
    let reference = job.seen.reference;
    let current = match client.page(host, &job.seen.page.page) {
        Ok(c) => c,
        Err(e) if e.kind == Kind::Page => return Ok(Err(Ended::Fallback(format!("{reference}: the page could not be read before the save ({}), so it goes the old way", e.message)))),
        Err(e) => return Err(e),
    };
    Ok(match (job.known.as_deref(), current) {
        (None, None) => Ok(Guard::New),
        (None, Some(c)) => Err(Ended::Refused(format!("the page was made in the XWiki while Shale was sending its files (version {} by {})", c.version, c.author))),
        (Some(_), None) => Err(Ended::Refused("it was deleted in the XWiki while Shale was sending its files".to_string())),
        (Some(known), Some(c)) if c.version != known => Err(Ended::Refused(format!("{} while Shale was sending its files", changed_since(&c, known)))),
        (Some(_), Some(c)) => match editing_version_date(&c.modified) {
            Some(date) => Ok(Guard::At { version: c.version, date }),
            None => Err(Ended::Fallback(format!("{reference}: the date of the page ({:?}) is not one Shale can read, so the page goes the old way", c.modified))),
        },
    })
}

/// The fields of the save form (XWIKI-173). An existing page carries the guard (`ajax=1`, `previousVersion`, `editingVersionDate`, `isNew=false`, all four, or the
/// server does not refuse a changed page) and is a minor edit, as the old way sends it; a new page is the plain form with `isNew=true` and no guard.
fn fields(job: &Job, token: &str, guard: &Guard) -> Vec<(&'static str, String)> {
    let page = job.seen.page;
    let mut form = vec![("form_token", token.to_string()), ("title", page.title.clone()), ("content", page.content.clone()), ("syntaxId", "xwiki/2.1".to_string()), ("comment", format!("Shale: {}", &job.seen.hash[..8]))];
    match guard {
        Guard::New => form.push(("isNew", "true".to_string())),
        Guard::At { version, date } => {
            form.extend([("ajax", "1".to_string()), ("previousVersion", version.clone()), ("editingVersionDate", date.to_string()), ("isNew", "false".to_string()), ("minorEdit", "1".to_string())]);
        }
    }
    form.extend(job.files.iter().map(|a| ("uploadedFiles", a.name.clone())));
    form
}

/// What the answer of the save means (XWIKI-173, XWIKI-178): only 200 with a new version is read as a success, and even that is read back; a merge and a 409
/// are reported; everything else, and a lost answer, is settled by reading the page first.
fn settle(host: &mut dyn Host, client: &mut Client, job: &Job, answer: Result<Saved, Error>, now: &mut Stored, out: &mut Outcome) -> Result<Ended, Error> {
    match answer {
        Ok(Saved::Version(version)) => verify(host, client, job, Some(version.as_str()), now, out),
        Ok(Saved::Merged(version)) => merged(host, client, job, version),
        Ok(Saved::Conflict(latest)) => conflict(host, client, job, latest),
        Ok(Saved::Unclear(why)) => unclear(host, client, job, &why, now, out),
        Err(e) => unclear(host, client, job, &e.message, now, out),
    }
}

/// XWIKI-173: somebody changed the page at the same moment and the server merged both. Nothing of theirs is lost, but the page is not what Shale sent: it is
/// reported, with where the versions are, and not stored as Shale's, so the next push refuses it until its version is taken in.
fn merged(host: &mut dyn Host, client: &mut Client, job: &Job, version: Option<String>) -> Result<Ended, Error> {
    let history = client.history(host, &job.seen.page.page, 1 + HISTORY_ASK).ok();
    let shown = history.as_deref().map(versions_text).unwrap_or_else(|| "the history could not be read".to_string());
    let made = version.map(|v| format!(" (version {v})")).unwrap_or_default();
    Ok(Ended::Failed(format!("a colleague changed the page at the same moment and the XWiki merged both changes{made}, so the page is not what Shale sent: nothing is lost, and the next push refuses the page until its version is taken in (the versions: {shown})")))
}

/// XWIKI-173: 409, the page changed since the version the save carried; nothing was written. It is refused in the words of XWIKI-003.
fn conflict(host: &mut dyn Host, client: &mut Client, job: &Job, latest: Option<String>) -> Result<Ended, Error> {
    let known = job.known.clone().unwrap_or_default();
    Ok(Ended::Refused(match client.page(host, &job.seen.page.page) {
        Ok(Some(r)) => changed_since(&r, &known),
        _ => format!("it was changed in the XWiki since Shale's last push (version {} instead of {known})", latest.unwrap_or_else(|| "a newer one".to_string())),
    }))
}

/// XWIKI-178: the answer is not a success (a `302` to the sign-in or the resubmit page, a 200 that is no JSON, a 4xx, a 5xx) or it was lost: the page is read. As it
/// was: nothing was written, the page goes the old way (a text over the server's form limit comes back as the resubmit redirect with nothing written). Changed: what
/// is there is read back like a success. The form is never sent again.
fn unclear(host: &mut dyn Host, client: &mut Client, job: &Job, why: &str, now: &mut Stored, out: &mut Outcome) -> Result<Ended, Error> {
    let reference = job.seen.reference;
    let after = match client.page(host, &job.seen.page.page) {
        Ok(a) => a,
        Err(e) if e.kind == Kind::Page => {
            return Ok(Ended::Failed(format!(
                "the save was not answered clearly ({why}) and the page could not be read afterwards ({}): what was written is not known, and nothing is stored; the next push refuses the page if it changed",
                e.message
            )))
        }
        Err(e) => return Err(e),
    };
    let as_it_was = match (&job.known, &after) {
        (None, None) => true,
        (Some(known), Some(a)) => a.version == *known,
        _ => false,
    };
    if as_it_was {
        return Ok(Ended::Fallback(format!("{reference}: the save was not taken ({why}) and the page is as it was, so the page goes the old way")));
    }
    verify(host, client, job, None, now, out)
}

/// XWIKI-177: the page is read back and is Shale's own only when all of this holds: it has the version the server named (when it did), exactly the title and the
/// text Shale sent, **exactly one new version, made by Shale's user** (for a new page: exactly one version in all), and each file with its content. Only then is
/// the stored entry made. A file that did not arrive (a session lost between upload and save: the server saves the text without the file and answers 200) is not
/// stored and is sent the old way, with a line. Anything else is a [`Ended::Failed`] that says where the versions are and stores nothing.
fn verify(host: &mut dyn Host, client: &mut Client, job: &Job, expected: Option<&str>, now: &mut Stored, out: &mut Outcome) -> Result<Ended, Error> {
    let (page, reference) = (&job.seen.page.page, job.seen.reference);
    let page_now = match client.page(host, page) {
        Ok(Some(p)) => p,
        Ok(None) => return Ok(Ended::Failed("the page is not in the XWiki after the save: nothing is stored".to_string())),
        Err(e) if e.kind == Kind::Page => return Ok(Ended::Failed(format!("the page could not be read after the save ({}): nothing is stored", e.message))),
        Err(e) => return Err(e),
    };
    let history = match client.history(host, page, 1 + HISTORY_ASK) {
        Ok(h) => h,
        Err(e) if e.kind == Kind::Page => return Ok(Ended::Failed(format!("the history of the page could not be read after the save ({}): nothing is stored", e.message))),
        Err(e) => return Err(e),
    };
    let me = client.session_user().map(str::to_string);
    let named_right = expected.is_none_or(|v| v == page_now.version);
    let same_text = is_what_we_send(&page_now, (&job.seen.page.title, &job.seen.page.content));
    let one_version = match &job.known {
        None => history.len() == 1 && same_user(&history[0].modifier, me.as_deref()) && history[0].version == page_now.version,
        Some(known) => page_now.version != *known && explained_by_us(known, Some(history.as_slice()), 1, me.as_deref()),
    };
    if !(named_right && same_text && one_version) {
        let what = if !same_text { "the page does not hold the title and text that Shale sent" } else { "the page has other versions than Shale's own save" };
        return Ok(Ended::Failed(format!("{what}, so it is not stored as Shale's: the page is at version {} and its versions are {}; the other text is found there", page_now.version, versions_text(&history))));
    }
    let mut here: Vec<&Attached> = Vec::new();
    let mut missing: Vec<&str> = Vec::new();
    for a in job.files.iter().copied() {
        match client.verify_attachment(host, page, &a.name, a.size, &a.content_sha256) {
            Ok(()) => here.push(a),
            Err(e) if e.kind == Kind::Page => missing.push(&a.name),
            Err(e) => return Err(e),
        }
    }
    now.version = page_now.version;
    now.hash = job.seen.hash.to_string();
    for a in &here {
        now.attachments.insert(a.name.clone(), a.hash.clone());
    }
    let names: Vec<String> = here.iter().map(|a| a.name.clone()).collect();
    remember_attachment_versions(host, client, page, &names, now);
    if !missing.is_empty() {
        out.warnings.push(format!("{reference}: the files {} did not arrive with the save (the session of the upload was lost?) and are sent one by one", missing.join(", ")));
    }
    Ok(Ended::Saved(here.len()))
}
