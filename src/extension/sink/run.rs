//! The run of a sink (EXT-133, EXT-134, EXT-136, EXT-137, EXT-139): one push or one check of the connection, from the host's side. The
//! helper is started by the launcher it is given (a sandbox with the run's folders, EXT-136), asked `sink/push` and answers the plan
//! pages (`sink/entries`) and the copies (`sink/open`) it asks for from the plan of the run; the network goes through the connection service
//! (EXT-135). The run ends with the helper's result, whatever it is, and **always** takes what the helper left in its output folder
//! (EXT-138) and removes the copies and the helper (EXT-134).

use crate::busy::Cancel;
use crate::extension::check::Incoming;
use crate::extension::host::{Config, Host, Pending};
use crate::extension::launch::Launcher;
use crate::extension::net::NetService;
use crate::extension::services::spool::Spool as BlobSpool;
use crate::extension::services::{Dispatch, ServiceHandler};
use crate::sinks::plan::Plan;
use crate::sinks::spool::Spool;
use crate::sinks::writeback::{self, Scope};
use serde_json::{json, Map, Value};
use shale_source_protocol::framing::{RpcError, INVALID_PARAMS, MAX_LINE, MESSAGE_TOO_LONG};
use shale_source_protocol::{
    bound_left_out, feature, methods, push_task_key, LineLevel, SinkChecked, SinkDecl, SinkEntriesParams, SinkHeld, SinkLine, SinkMode, SinkOpen, SinkOutcome, SinkPush, SinkResult, TaskCancel, TaskProgress, MAX_COPIED_BYTES, SINK_CHECK,
    SINK_ENTRIES, SINK_OPEN, SINK_PUSH,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the helper has to answer after Cancel before the host ends it (EXT-137).
pub const CANCEL_GRACE: Duration = Duration::from_secs(10);

/// How long a hello may take before the run says the helper does not start; a generous guard against a hang, not a rule.
const START_GUARD: Duration = Duration::from_secs(60);

/// How often the loop looks at the helper's notifications and at Cancel.
pub(super) const TICK: Duration = Duration::from_millis(50);

/// The folders of one run, below the host's own folder (never below the helper's data folder: it may write there, and the input must not
/// be writable by it, EXT-136): `<base>/in` read-only for the helper, `<base>/out` written by it.
#[derive(Clone, Debug)]
pub struct RunDirs {
    pub base: PathBuf,
}

impl RunDirs {
    /// The folders of a new run of sink `sink` of `addon` below `data_root` (`userdirs::data_dir()`), named by a run id that is not used twice.
    pub fn new(data_root: &Path, addon: &str, sink: &str) -> (String, RunDirs) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let run = format!("{sink}-{}-{}", crate::time::now(), NEXT.fetch_add(1, Ordering::Relaxed));
        (run.clone(), RunDirs { base: data_root.join("shale").join("sinks").join(addon).join(&run) })
    }

    pub fn input(&self) -> PathBuf {
        self.base.join("in")
    }

    pub fn output(&self) -> PathBuf {
        self.base.join("out")
    }
}

/// Everything a push needs, made by the caller (the window, the command line): the sink, the vault, the plan, the settings.
pub struct Push {
    pub addon: String,
    pub decl: SinkDecl,
    /// The settings of the sink in the vault, with the values of the schema (`enabled` and `rules` are the host's).
    pub values: Map<String, Value>,
    pub vault: PathBuf,
    pub plan: Plan,
    pub dry_run: bool,
    pub mode: SinkMode,
    pub run: String,
    pub dirs: RunDirs,
    /// The most bytes the run copies into the input folder (EXT-134): [`MAX_COPIED_BYTES`], less in a test.
    pub copy_cap: u64,
    /// How long the helper has after Cancel (EXT-137): [`CANCEL_GRACE`], less in a test.
    pub cancel_grace: Duration,
    /// The mode `files` (`shale export <alias> <out>`): the folder the helper's output is copied to when the run ends (EXT-133). The helper gets
    /// no network in this mode.
    pub export_to: Option<PathBuf>,
    /// A push of only some notes (EXT-151): the keys of the plan's note entries to write. None is the full push. The plan is the whole one and
    /// `sink/open` serves only these notes and what they show.
    pub only: Option<Vec<String>>,
    /// The pages the person confirmed to overwrite, as a review showed them (EXT-329, XWIKI-183). Sent only to a helper that lists `sink-review`; for any
    /// other the run is not started, so nothing is overwritten and nothing is silently left out.
    pub overwrite: Vec<shale_source_protocol::SinkOverwrite>,
    /// What the plan said of the notes it did not send or sent plainly (`choose::Built::warnings`, EXT-159), as lines of the result. The window sets it, because it has no other
    /// place to show them; the command line prints them itself from the plan and leaves it empty, so that no line is said twice.
    pub warnings: Vec<String>,
}

impl Push {
    pub fn new(addon: &str, decl: SinkDecl, values: Map<String, Value>, vault: PathBuf, plan: Plan, dirs: (String, RunDirs)) -> Push {
        Push {
            addon: addon.to_string(),
            decl,
            values,
            vault,
            plan,
            dry_run: false,
            mode: SinkMode::Push,
            run: dirs.0,
            dirs: dirs.1,
            copy_cap: MAX_COPIED_BYTES,
            cancel_grace: CANCEL_GRACE,
            export_to: None,
            only: None,
            overwrite: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

/// The name of the vault's folder, for a default the sink may use (EXT-134): the last part of its path, never the path itself.
pub(super) fn vault_name(vault: &Path) -> String {
    vault.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Vault".to_string())
}

pub(crate) fn host_for(addon: &str, services: Arc<dyn ServiceHandler>, net: Arc<NetService>) -> Config {
    let mut config = Config::new(addon, Arc::new(|| {}));
    // a big answer (a page of 1 MB) is kept by the host and read with `http/read` (EXT-110, EXT-134)
    config.features = vec![feature::SINKS.to_string(), feature::SINK_HELD_BACK.to_string(), feature::SINK_REVIEW.to_string(), feature::HTTP_READ.to_string()];
    config.services = Some(services);
    config.net = Some(net);
    config
}

fn bad(why: impl Into<String>) -> RpcError {
    RpcError::new(INVALID_PARAMS, why)
}

/// The routes of a run: the pages of the plan and the copies, for this run only (a request that names another run is refused).
pub(super) fn routes(run: &str, spool: &Arc<Mutex<Spool>>) -> Arc<dyn ServiceHandler> {
    let (entries_run, entries_spool) = (run.to_string(), Arc::clone(spool));
    let (open_run, open_spool) = (run.to_string(), Arc::clone(spool));
    Arc::new(
        Dispatch::new()
            .route_feature(SINK_ENTRIES, feature::SINKS, move |params| {
                let p: SinkEntriesParams = serde_json::from_value(params.clone()).map_err(|e| bad(e.to_string()))?;
                if p.run != entries_run {
                    return Err(bad("run: is not the run of this push"));
                }
                let page = entries_spool.lock().unwrap_or_else(|e| e.into_inner()).plan().page(p.offset);
                serde_json::to_value(page).map_err(|e| bad(e.to_string()))
            })
            .route_feature(SINK_OPEN, feature::SINKS, move |params| {
                let p: SinkOpen = serde_json::from_value(params.clone()).map_err(|e| bad(e.to_string()))?;
                if p.run != open_run {
                    return Err(bad("run: is not the run of this push"));
                }
                let opened = open_spool.lock().unwrap_or_else(|e| e.into_inner()).open(&p).map_err(bad)?;
                serde_json::to_value(opened).map_err(|e| bad(e.to_string()))
            }),
    )
}

/// What a run came to: the helper's result (cleaned), with the lines of what the write-back dropped added, and whether it was cancelled.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub result: SinkResult,
    pub cancelled: bool,
    /// The plan entries left out (too big, EXT-134, or a note the gate refuses, EXT-159), one line each, also in `result.lines`.
    pub left_out: usize,
}

pub(super) fn failed(summary: impl Into<String>, outcome: SinkOutcome) -> SinkResult {
    SinkResult { outcome, counts: Vec::new(), summary: summary.into(), lines: Vec::new(), stale: Vec::new() }
}

/// Waits for the hello of the helper and checks that it speaks the sinks (EXT-139); an error says it in words.
pub(super) fn started(host: &Host, cancel: &Cancel) -> Result<(), String> {
    let ping = host.request(methods::PING, json!({}));
    let begun = Instant::now();
    loop {
        match ping.wait(TICK) {
            Some(Ok(_)) => break,
            Some(Err(e)) => return Err(format!("the add-on did not start: {}", e.message)),
            None if cancel.is_cancelled() => return Err("cancelled".into()),
            None if begun.elapsed() > START_GUARD => return Err("the add-on did not answer in time".into()),
            None => {}
        }
    }
    match host.negotiated() {
        Some(n) if n.has(feature::SINKS) => Ok(()),
        Some(_) => Err("this add-on and this Shale do not fit: update the add-on and Shale together".into()),
        None => Err("the add-on did not say hello".into()),
    }
}

/// Runs `request` (a `sink/push` or `sink/check`) and waits for its answer, passing the helper's progress on and sending `tasks/cancel`
/// once when the person cancels. After the cancel the helper has `grace`; then the answer is none (the caller ends the helper).
pub(super) fn answer_of(host: &Host, pending: &Pending, key: &str, cancel: &Cancel, grace: Duration, progress: &dyn Fn(&TaskProgress)) -> (Option<Result<Value, RpcError>>, bool) {
    let mut asked_to_stop: Option<Instant> = None;
    let hear = || {
        for incoming in host.drain() {
            if let Incoming::Progress(p) = incoming {
                progress(&p);
            }
        }
    };
    loop {
        hear();
        if cancel.is_cancelled() && asked_to_stop.is_none() {
            asked_to_stop = Some(Instant::now());
            let _ = host.request(methods::TASKS_CANCEL, json!(TaskCancel { key: key.to_string() }));
        }
        if let Some(answer) = pending.wait(TICK) {
            // (what the helper said before its answer is in the queue before the answer is)
            hear();
            return (Some(answer), asked_to_stop.is_some());
        }
        if asked_to_stop.is_some_and(|at| at.elapsed() > grace) {
            return (None, true);
        }
    }
}

/// Asks the helper `sink/push` and waits for its result (EXT-133): what it answers, or a failed result that says why not, and whether the person cancelled. The third part is
/// why the add-on gave **no result** after it was asked (an error answer of its own, or a result that is not one; an add-on that ends is an error answer too): it may have sent
/// notes before (EXT-203), which only the output it left can tell. None when it answered, when the host never sent the request (EXT-201) and when the person cancelled.
fn ask_push(host: &Host, params: &SinkPush, (key, cancel, grace): (&str, &Cancel, Duration), progress: &dyn Fn(&TaskProgress)) -> (SinkResult, bool, Option<String>) {
    let pending = host.request(SINK_PUSH, json!(params));
    match answer_of(host, &pending, key, cancel, grace, progress) {
        (Some(Ok(value)), cancelled) => match serde_json::from_value::<SinkResult>(value) {
            Ok(r) => (r, cancelled, None),
            Err(e) => (failed(format!("the add-on's result is not one: {e}"), SinkOutcome::Failed), cancelled, Some(format!("its result is not one: {e}"))),
        },
        // EXT-201: the host could not send `sink/push` at all, which is no fault of the add-on
        (Some(Err(e)), cancelled) if e.code == MESSAGE_TOO_LONG => (failed(too_long_words(&e, Asked::Push), SinkOutcome::Failed), cancelled, None),
        (Some(Err(e)), cancelled) => (failed(format!("the add-on stopped the push: {}", e.message), SinkOutcome::Failed), cancelled, Some(e.message)),
        (None, _) => (failed("Cancelled: the add-on did not answer in time and was ended", SinkOutcome::Partly), true, None),
    }
}

/// A text of the add-on's as one short plain line, for a summary (EXT-203).
fn short(text: &str, most: usize) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(most).collect::<String>().trim().to_string()
}

/// EXT-203: what a real push says when the add-on was asked `sink/push` and gave no result (`why`). An add-on of an older version ends, or answers with an error, when its result is
/// too long, after it has sent the pages. The state and the status it writes while it works (the state every 50 pages, the status right before its result) say whether it did: when
/// the host took one of them, the notes may have been sent and what the add-on recorded is kept, so the push is `Partly`; when it took none nothing shows that anything was sent, the
/// push stays `Failed`, and the summary does not say that nothing was sent. The output folder is new for each run, so a file in it is of this run.
pub(super) fn say_no_result(result: &mut SinkResult, why: &str, taken: &writeback::Taken) {
    if taken.state || taken.status {
        result.outcome = SinkOutcome::Partly;
        // what was recorded says what is true: the state, so the next push leaves those notes alone; the status, so the file list shows what was sent. A state with no status means the
        // add-on ended in the middle: the state is saved every 50 pages, so a note sent after the last save is not in it, and the next push takes it for changed on the target and refuses it.
        let kept: Vec<&str> = [(taken.state, "the next push leaves those notes alone"), (taken.status, "the file list shows what was sent")].iter().filter(|(on, _)| *on).map(|(_, words)| *words).collect();
        let late = if taken.state && !taken.status { " A note sent just before the end may be refused at the next push." } else { "" };
        result.summary = format!("Some notes may have been sent: the add-on gave no result ({}). What it had recorded was kept: {}.{late}", short(why, 260), kept.join(" and "));
    } else {
        let said = short(&result.summary, 300);
        let stop = if said.ends_with(['.', '!', '?']) { "" } else { "." };
        result.summary = format!("{said}{stop} It is not known whether any note was sent: do a dry run before you push again.");
    }
}

/// What the host asked the helper when its line was too long (EXT-201): the words of the failure differ, a push sent nothing, a review asked nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Asked {
    Push,
    Review,
}

/// What the person reads when the line of `sink/push` or `sink/review` was too long (EXT-201): the size is in the error's `data`.
pub(super) fn too_long_words(e: &RpcError, asked: Asked) -> String {
    let bytes = e.data.as_ref().and_then(|d| d["bytes"].as_u64()).map_or_else(String::new, |n| format!("{n} bytes, "));
    match asked {
        Asked::Push => format!("Nothing was sent: what Shale has to tell the add-on about this push is too long ({bytes}at most {MAX_LINE}). Shorten the settings of the sink or narrow the notes it sends, then push again."),
        Asked::Review => format!("The review was not asked: what Shale has to tell the add-on about this review is too long ({bytes}at most {MAX_LINE}). Shorten the settings of the sink or choose fewer notes, then open the review again."),
    }
}

/// The distinct files of the held-back list that a push writes the notes of (EXT-200): all of them for a full push, those of the chosen notes for a push of only some
/// (EXT-151: the helper cleans up the attachments of the chosen pages only, XWIKI-063).
fn held_files(held: &[SinkHeld], only: Option<&[String]>) -> usize {
    let chosen: Option<HashSet<&str>> = only.map(|keys| keys.iter().map(String::as_str).collect());
    held.iter().filter(|h| chosen.as_ref().is_none_or(|c| c.contains(h.note.as_str()))).flat_map(|h| h.files.iter().map(String::as_str)).collect::<HashSet<&str>>().len()
}

/// EXT-200: the failed result of a push that is not started, because a file is held back (ADDON-044) and the helper does not list `sink-held-back`: it would ignore
/// `held_back` and delete from its target the copy it sent earlier. None when nothing is held for the notes pushed, when the helper knows the list, and in the mode
/// `files` (a copy into a folder, no server: nothing is deleted).
fn old_helper_refusal(host: &Host, held: &[SinkHeld], only: Option<&[String]>, mode: &SinkMode) -> Option<SinkResult> {
    if *mode == SinkMode::Files || host.negotiated().is_some_and(|n| n.has(feature::SINK_HELD_BACK)) {
        return None;
    }
    let n = held_files(held, only);
    (n > 0).then(|| {
        failed(
            format!("Nothing was sent: this add-on is too old. {n} file(s) must stay on the target although they are not sent any more, and this version of the add-on would delete them. Update the add-on, then push again."),
            SinkOutcome::Failed,
        )
    })
}

/// One push (EXT-133): the helper is started by `launcher`, runs `sink/push`, and whatever happens the output is taken, the copies and the
/// folders are removed and the helper is ended. `progress` hears each `progress` notification of the helper (the busy list, EXT-137).
pub fn push(launcher: Box<dyn Launcher>, mut job: Push, cancel: &Cancel, progress: &dyn Fn(&TaskProgress)) -> Result<Report, String> {
    // EXT-151: a bad `only` is refused before the helper is started
    if let Some(only) = &job.only {
        job.plan.check_only(only)?;
    }
    let dirs = job.dirs.clone();
    let (input, output) = (dirs.input(), dirs.output());
    for dir in [&input, &output] {
        std::fs::create_dir_all(dir).map_err(|e| format!("{} could not be made ({e})", dir.display()))?;
    }
    let left_out: Vec<String> = job.plan.left_out.iter().map(|l| format!("{} is not sent: {}", l.key, l.reason)).collect();
    let plan_warnings = std::mem::take(&mut job.warnings);
    let keys: HashSet<String> = job.plan.keys();
    let total = job.plan.len() as u64;
    let (outside, outside_truncated) = (job.plan.outside.clone(), job.plan.outside_truncated);
    let held_back = job.plan.held.clone();
    // EXT-204: the notes that exist and are not sent in this run; the whole set is the host's own to keep an older helper's status right, the list the helper is told is bounded
    let left_notes: HashSet<String> = job.plan.left_out_notes().into_iter().collect();
    let (left_out_list, left_out_truncated) = bound_left_out(job.plan.left_out_notes());
    let mut copies = Spool::new(input.clone(), job.plan, job.copy_cap);
    if let Some(only) = &job.only {
        copies.restrict(only);
    }
    let spool = Arc::new(Mutex::new(copies));
    let net = Arc::new(NetService::new());
    // the mode `files` reads no network: no account is built, so every request of the helper is refused (EXT-133)
    if job.mode != SinkMode::Files {
        net.set_built(HashMap::from([(job.decl.id.clone(), super::net::builder(&job.addon, &job.decl, &job.values))]));
    }
    net.set_response_headers(&job.decl.id, job.decl.response_headers.clone());
    // a body the helper wrote itself in its output folder is streamed too: a page no message can carry (EXT-134)
    net.set_outputs(output.clone(), job.decl.limits.effective().0.max(job.decl.limits.effective().1));
    // an answer over one line is kept in the run's folder and read by the helper in chunks; its size is capped by the sink's file limit (EXT-110, EXT-134)
    let blobs = BlobSpool::with_limit(&dirs.base.join("blobs"), job.decl.limits.effective().1).map_err(|e| format!("the folder for big answers could not be made ({e})"))?;
    net.set_spool(Arc::new(blobs), job.decl.limits.effective().1);
    // the cookies a server sets stay with this run, and a body may be a copy the helper opened (EXT-134, EXT-135)
    net.keep_session();
    let made = Arc::clone(&spool);
    net.set_uploads(input.clone(), job.decl.limits.effective().1, Arc::new(move |name| made.lock().unwrap_or_else(|e| e.into_inner()).made(name)));
    let state_file = writeback::state_path(&job.vault, &job.addon, &job.decl.id);
    // the helper never writes in the vault: the host looks at the state first and sets a damaged one aside (#1394)
    // setting a damaged one aside writes in the vault (SYNC-160); this is a job's thread, so it waits for the lock
    let Some(held) = files_of(&job.vault, cancel, Duration::ZERO, progress) else { return Err("cancelled while the files of the vault were busy: nothing was sent".into()) };
    let state_note = writeback::settle_state(&held, &job.vault, &state_file)?;
    drop(held);
    // the bytes the run is given: the state of the run replaces the file only if it still holds them (#1433)
    let given = writeback::given_state(&state_file);
    let params = SinkPush {
        run: job.run.clone(),
        sink: job.decl.id.clone(),
        vault_name: vault_name(&job.vault),
        dry_run: job.dry_run,
        mode: job.mode.clone(),
        settings: super::net::settings_for_helper(&job.addon, &job.decl, &job.values),
        input: input.to_string_lossy().into_owned(),
        output: output.to_string_lossy().into_owned(),
        state: if state_note.is_none() && state_file.is_file() { state_file.to_string_lossy().into_owned() } else { String::new() },
        total,
        only: job.only.clone(),
        outside,
        outside_truncated,
        overwrite: job.overwrite.clone(),
        held_back,
        left_out: left_out_list,
        left_out_truncated,
    };
    let key = push_task_key(&job.addon, &job.decl.id);
    let (outcome, cancelled, no_result) = {
        let host = Host::new(host_for(&job.addon, routes(&job.run, &spool), net), launcher).map_err(|e| format!("the add-on could not be started ({e})"))?;
        match started(&host, cancel) {
            Err(why) => (failed(why.clone(), if why == "cancelled" { SinkOutcome::Partly } else { SinkOutcome::Failed }), why == "cancelled", None),
            // EXT-329: a helper without the review is never sent an overwrite, and nothing is silently left out
            Ok(()) if !params.overwrite.is_empty() && !host.negotiated().is_some_and(|n| n.has(feature::SINK_REVIEW)) => {
                (failed("this add-on does not give a review, so it cannot overwrite a page: nothing was written; update the add-on and Shale together", SinkOutcome::Failed), false, None)
            }
            // EXT-200: a helper that does not know `held_back` is not asked while a file is held back (it would delete it from the target)
            Ok(()) => match old_helper_refusal(&host, &params.held_back, job.only.as_deref(), &job.mode) {
                Some(refused) => (refused, false, None),
                None => ask_push(&host, &params, (key.as_str(), cancel, job.cancel_grace), progress),
            },
        }
        // (the helper is ended here, with the host)
    };
    let mut result = outcome.cleaned();
    let taken = match files_of(&job.vault, cancel, job.cancel_grace, progress) {
        Some(held) => writeback::take(
            &held,
            &output,
            &Scope { vault: &job.vault, addon: &job.addon, sink: &job.decl.id, keys: &keys, left_out: &left_notes, only: job.only.as_deref(), secret_fields: &job.decl.secret_fields(), given: given.as_deref() },
        ),
        None => {
            result.outcome = SinkOutcome::Partly;
            writeback::Taken { state: false, status: false, lines: vec![NOT_TAKEN.to_string()] }
        }
    };
    if let Some(why) = no_result.filter(|_| !job.dry_run && job.mode == SinkMode::Push) {
        say_no_result(&mut result, &why, &taken);
    }
    for text in plan_warnings.iter().chain(left_out.iter()).chain(taken.lines.iter()).chain(state_note.iter()) {
        result.lines.push(SinkLine { level: LineLevel::Warn, entry: None, text: text.clone(), url: None });
    }
    if let (SinkMode::Files, Some(to), false) = (&job.mode, &job.export_to, job.dry_run) {
        export(&job.vault, &output, to, cancel, progress, &mut result);
    }
    spool.lock().unwrap_or_else(|e| e.into_inner()).finish();
    let _ = std::fs::remove_dir_all(&dirs.base);
    Ok(Report { result: result.cleaned(), cancelled, left_out: left_out.len() })
}

/// The mode `files`: what the helper wrote is copied into `to`, and the result says what came of it. A folder in the vault is written under the lock of its
/// files, which this thread (a task's or a command's) waits for.
fn export(vault: &Path, output: &Path, to: &Path, cancel: &Cancel, progress: &dyn Fn(&TaskProgress), result: &mut SinkResult) {
    let inside = crate::vault::ExportPlace::lies_in(vault, to);
    let tree = if inside { files_of(vault, cancel, Duration::ZERO, progress) } else { None };
    let copied = if inside && tree.is_none() { Err("cancelled while the files of the vault were busy: nothing was copied".to_string()) } else { super::export::copy_output(tree.as_ref(), vault, output, to, super::export::LIMITS) };
    let (level, text) = match copied {
        Ok(n) => (LineLevel::Info, format!("{n} file(s) written to {}", to.display())),
        Err(why) => {
            result.outcome = SinkOutcome::Failed;
            (LineLevel::Error, why)
        }
    };
    result.lines.push(SinkLine { level, entry: None, text, url: None });
}

/// What a run says when Cancel ended its wait to write back.
const NOT_TAKEN: &str = "cancelled while the files of the vault were busy: what the add-on wrote back (the state of the pages) was not kept";

/// What a run says while another holder has the files of the vault.
pub(super) const WAITING: &str = "Waiting for the files of the vault, which are busy";

/// The lock of the vault's files for a write of a run: waited for in steps, so that Cancel ends the wait (SYNC-167), and said once through `progress`.
/// `after_cancel`: how long it still waits once Cancel was pressed.
fn files_of(vault: &Path, cancel: &Cancel, after_cancel: Duration, progress: &dyn Fn(&TaskProgress)) -> Option<crate::git::TreeGuard> {
    let lock = crate::git::TreeLock::for_vault(vault);
    if let Some(guard) = lock.try_hold() {
        return Some(guard);
    }
    progress(&TaskProgress { key: "sink-files".into(), label: WAITING.into(), step: None, cancellable: true });
    while !cancel.is_cancelled() {
        if let Some(guard) = lock.hold_for(Duration::from_millis(250)) {
            return Some(guard);
        }
    }
    lock.hold_for(after_cancel)
}

/// "Check the connection" (EXT-140): the helper's `sink/check`, one line back, as a task with Cancel. The helper has the same sandbox with
/// empty folders and the same connection service; it writes nothing the host takes.
pub fn check(launcher: Box<dyn Launcher>, addon: &str, decl: &SinkDecl, values: &Map<String, Value>, vault: &Path, cancel: &Cancel) -> Result<SinkChecked, String> {
    let net = Arc::new(NetService::new());
    net.set_built(HashMap::from([(decl.id.clone(), super::net::builder(addon, decl, values))]));
    net.set_response_headers(&decl.id, decl.response_headers.clone());
    net.keep_session();
    let spool = Arc::new(Mutex::new(Spool::new(PathBuf::new(), Plan::default(), 0)));
    let host = Host::new(host_for(addon, routes("", &spool), net), launcher).map_err(|e| format!("the add-on could not be started ({e})"))?;
    started(&host, cancel)?;
    let params = shale_source_protocol::SinkCheck { sink: decl.id.clone(), vault_name: vault_name(vault), settings: super::net::settings_for_helper(addon, decl, values) };
    let pending = host.request(SINK_CHECK, json!(params));
    match answer_of(&host, &pending, &shale_source_protocol::check_task_key(addon, &decl.id), cancel, CANCEL_GRACE, &|_| {}) {
        (Some(Ok(v)), _) => serde_json::from_value::<SinkChecked>(v).map(clean_line).map_err(|e| format!("the add-on's answer is not one: {e}")),
        (Some(Err(e)), _) => Err(e.message),
        (None, _) => Err("cancelled".into()),
    }
}

/// The line of a check as the page shows it: one line of plain text.
fn clean_line(mut c: SinkChecked) -> SinkChecked {
    c.text = c.text.chars().map(|ch| if ch.is_control() { ' ' } else { ch }).take(shale_source_protocol::MAX_LINE).collect::<String>().trim().to_string();
    c
}
