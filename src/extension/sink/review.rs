//! The review before a push, from the host's side (EXT-328, EXT-330, XWIKI-179, #1414, #1179): the helper is started as for a push (same sandbox, same connection
//! service, EXT-136), asked `sink/review` for the notes `only`, and answers what each page would become. **Read-only**: the host hands it a plan and copies like
//! a push, takes nothing back (no state, no status) and removes its folders. The answer is untrusted (`remote_text`): it is passed through
//! [`shale_source_protocol::SinkReviewed::checked`] with the real SHA-256 before anything is drawn, and a page it names that was not asked for is dropped.

use super::run::{answer_of, host_for, routes, started, too_long_words, vault_name, Asked, RunDirs, CANCEL_GRACE};
use crate::busy::Cancel;
use crate::extension::host::Host;
use crate::extension::launch::Launcher;
use crate::extension::net::NetService;
use crate::extension::services::spool::Spool as BlobSpool;
use crate::sinks::plan::Plan;
use crate::sinks::spool::Spool;
use crate::sinks::writeback;
use serde_json::{json, Map, Value};
use shale_source_protocol::framing::MESSAGE_TOO_LONG;
use shale_source_protocol::{push_task_key, ReviewPage, SinkDecl, SinkOutcome, SinkPush, SinkReview, SinkReviewed, MAX_COPIED_BYTES, SINK_REVIEW};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What a review needs, made by the caller: the sink, the vault, the plan **of exactly what a push with the current ticks would send** (EXT-331) and the keys
/// of the notes whose pages are asked about.
pub struct Review {
    pub addon: String,
    pub decl: SinkDecl,
    pub values: Map<String, Value>,
    pub vault: PathBuf,
    pub plan: Plan,
    pub run: String,
    pub dirs: RunDirs,
    pub copy_cap: u64,
    pub only: Vec<String>,
}

impl Review {
    pub fn new(addon: &str, decl: SinkDecl, values: Map<String, Value>, vault: PathBuf, plan: Plan, dirs: (String, RunDirs), only: Vec<String>) -> Review {
        Review { addon: addon.to_string(), decl, values, vault, plan, run: dirs.0, dirs: dirs.1, copy_cap: MAX_COPIED_BYTES, only }
    }
}

/// What a review came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reviewed {
    pub outcome: SinkOutcome,
    /// The add-on's words when the outcome is not `done`, or the host's when the review could not be made.
    pub summary: String,
    /// The pages that may be drawn, by the order the add-on gave.
    pub pages: Vec<ReviewPage>,
    /// One line per rule that dropped something (never a text of a page), for the log.
    pub dropped: Vec<String>,
}

impl Reviewed {
    pub fn failed(why: impl Into<String>) -> Reviewed {
        Reviewed { outcome: SinkOutcome::Failed, summary: why.into(), pages: Vec::new(), dropped: Vec::new() }
    }

    /// Whether the review was made: only then are pages offered, and only then an overwrite (XWIKI-186).
    pub fn done(&self) -> bool {
        self.outcome == SinkOutcome::Done
    }
}

/// Whether a helper that does not list the review is asked at all: a sink must say `review = true` (EXT-328).
pub fn offered(decl: &SinkDecl) -> bool {
    decl.review
}

/// One review (EXT-328): the helper is started by `launcher`, asked `sink/review`, and ended; the folders are removed. Never an `Err` for what the helper does
/// wrong: that is a `Reviewed` with `failed` in it, so the window says the review failed and offers the plain push (XWIKI-186).
pub fn review(launcher: Box<dyn Launcher>, job: Review, cancel: &Cancel) -> Reviewed {
    let (input, output) = (job.dirs.input(), job.dirs.output());
    for dir in [&input, &output] {
        if let Err(e) = std::fs::create_dir_all(dir) {
            return Reviewed::failed(format!("{} could not be made ({e})", dir.display()));
        }
    }
    let base = job.dirs.base.clone();
    let result = run(launcher, job, cancel, (&input, &output));
    let _ = std::fs::remove_dir_all(&base);
    result
}

fn run(launcher: Box<dyn Launcher>, job: Review, cancel: &Cancel, (input, output): (&std::path::Path, &std::path::Path)) -> Reviewed {
    if let Err(why) = job.plan.check_only(&job.only) {
        return Reviewed::failed(why);
    }
    let asked: HashSet<String> = job.only.iter().cloned().collect();
    let plan_notes: HashSet<String> = job.plan.note_keys();
    let total = job.plan.len() as u64;
    let (outside, outside_truncated) = (job.plan.outside.clone(), job.plan.outside_truncated);
    let mut copies = Spool::new(input.to_path_buf(), job.plan, job.copy_cap);
    copies.restrict(&job.only);
    let spool = Arc::new(Mutex::new(copies));
    let net = Arc::new(NetService::new());
    net.set_built(HashMap::from([(job.decl.id.clone(), super::net::builder(&job.addon, &job.decl, &job.values))]));
    net.set_response_headers(&job.decl.id, job.decl.response_headers.clone());
    net.set_outputs(output.to_path_buf(), job.decl.limits.effective().0.max(job.decl.limits.effective().1));
    let blobs = match BlobSpool::with_limit(&job.dirs.base.join("blobs"), job.decl.limits.effective().1) {
        Ok(b) => b,
        Err(e) => return Reviewed::failed(format!("the folder for big answers could not be made ({e})")),
    };
    net.set_spool(Arc::new(blobs), job.decl.limits.effective().1);
    net.keep_session();
    let made = Arc::clone(&spool);
    net.set_uploads(input.to_path_buf(), job.decl.limits.effective().1, Arc::new(move |name| made.lock().unwrap_or_else(|e| e.into_inner()).made(name)));
    // the state is only read: a damaged one is not set aside by a review (that is the push's), the helper says it cannot read it
    let state_file = writeback::state_path(&job.vault, &job.addon, &job.decl.id);
    let params = SinkReview::of(
        &SinkPush {
            run: job.run.clone(),
            sink: job.decl.id.clone(),
            vault_name: vault_name(&job.vault),
            dry_run: true,
            mode: shale_source_protocol::SinkMode::Push,
            settings: super::net::settings_for_helper(&job.addon, &job.decl, &job.values),
            input: input.to_string_lossy().into_owned(),
            output: output.to_string_lossy().into_owned(),
            state: if state_file.is_file() { state_file.to_string_lossy().into_owned() } else { String::new() },
            total,
            only: None,
            outside,
            outside_truncated,
            overwrite: Vec::new(),
            // (a review writes and deletes nothing, so the files held back are not told, EXT-200)
            held_back: Vec::new(),
            left_out: Vec::new(),
            left_out_truncated: false,
        },
        job.only.clone(),
    );
    let host = match Host::new(host_for(&job.addon, routes(&job.run, &spool), net), launcher) {
        Ok(h) => h,
        Err(e) => return Reviewed::failed(format!("the add-on could not be started ({e})")),
    };
    if let Err(why) = started(&host, cancel) {
        return Reviewed::failed(why);
    }
    if !host.negotiated().is_some_and(|n| n.has(shale_source_protocol::feature::SINK_REVIEW)) {
        return Reviewed::failed("this add-on does not give a review: update the add-on and Shale together");
    }
    let key = push_task_key(&job.addon, &job.decl.id);
    let pending = host.request(SINK_REVIEW, json!(params));
    let answer = match answer_of(&host, &pending, &key, cancel, CANCEL_GRACE, &|_| {}) {
        (Some(Ok(v)), _) => v,
        // EXT-201: the host could not send `sink/review` at all, which is no fault of the add-on
        (Some(Err(e)), _) if e.code == MESSAGE_TOO_LONG => return Reviewed::failed(too_long_words(&e, Asked::Review)),
        (Some(Err(e)), _) => return Reviewed::failed(format!("the add-on stopped the review: {}", e.message)),
        (None, _) => return Reviewed::failed("cancelled"),
    };
    let reviewed: SinkReviewed = match serde_json::from_value(answer) {
        Ok(r) => r,
        Err(e) => return Reviewed::failed(format!("the add-on's review is not one: {e}")),
    };
    check(reviewed, &asked, &plan_notes)
}

/// The answer as the host may use it (EXT-330): a review that is not `done` has no pages, and the pages of one that is are the checked ones.
pub fn check(reviewed: SinkReviewed, asked: &HashSet<String>, plan_notes: &HashSet<String>) -> Reviewed {
    let outcome = reviewed.outcome.clone();
    if outcome != SinkOutcome::Done {
        let why = reviewed.summary.chars().map(|c| if c.is_control() { ' ' } else { c }).take(shale_source_protocol::MAX_LINE).collect::<String>();
        return Reviewed { outcome, summary: why.trim().to_string(), pages: Vec::new(), dropped: Vec::new() };
    }
    let hash = |bytes: &[u8]| crate::digest::sha256_hex(bytes);
    let c = reviewed.checked(asked, plan_notes, &hash);
    Reviewed { outcome, summary: c.summary, pages: c.pages, dropped: c.dropped }
}
