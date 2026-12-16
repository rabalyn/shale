//! The sink `xwiki/push` (EXT-133, EXT-134, EXT-137, EXT-140, EXT-141): what the helper does when the host sends `sink/push` and `sink/check`. The plan is
//! read in pages from the host (`sink/entries`), each note's tree is opened one at a time (`sink/open`), and every request to the XWiki goes through the
//! host's `http/request`. The helper never opens a vault file and never holds a credential.

use crate::address::show;
use crate::client::{Client, Target};
use crate::config::Config;
use crate::names::{self, PageRef};
use crate::plan::{layout, Entries};
use crate::push::{self, Run, State};
use crate::{export, files, result};
use shale_addon_sdk::host::{request, Host};
use shale_source_protocol::{push_task_key, SinkCheck, SinkChecked, SinkDescribe, SinkDescribed, SinkEntriesPage, SinkEntriesParams, SinkEntry, SinkMode, SinkOutcome, SinkPush, SinkResult, MAX_PLAN};
use std::collections::HashSet;

/// A result that says why nothing was done.
fn failed(outcome: SinkOutcome, why: impl Into<String>) -> SinkResult {
    SinkResult { outcome, counts: Vec::new(), summary: why.into(), lines: Vec::new(), stale: Vec::new() }
}

/// The whole plan of the run, page by page (`sink/entries`, EXT-134).
pub fn read_plan(host: &mut dyn Host, run: &str) -> Result<Vec<SinkEntry>, String> {
    let mut entries: Vec<SinkEntry> = Vec::new();
    loop {
        let page: SinkEntriesPage = request(host, shale_source_protocol::SINK_ENTRIES, &SinkEntriesParams { run: run.to_string(), offset: entries.len() as u64 }).map_err(|e| format!("the plan could not be read: {}", e.message))?;
        let empty = page.entries.is_empty();
        entries.extend(page.entries);
        if empty || entries.len() as u64 >= page.total || entries.len() > MAX_PLAN {
            return Ok(entries);
        }
    }
}

/// The unix time in seconds, for the status; the helper asks the system for nothing else.
fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// `sink/push` (EXT-133): one push, one dry run, or in the mode `files` the export of the pages into the output folder. The answer is cleaned here, the one place
/// every answer of a push leaves by, so that it fits one line of the wire and no refused note is cut without a word (EXT-203).
pub fn push(host: &mut dyn Host, p: &SinkPush) -> SinkResult {
    push_run(host, p).cleaned()
}

fn push_run(host: &mut dyn Host, p: &SinkPush) -> SinkResult {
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
    let only: Option<HashSet<String>> = p.only.as_ref().map(|keys| keys.iter().cloned().collect());
    let run = Run {
        run: &p.run,
        input: &p.input,
        output: &p.output,
        dry_run: p.dry_run,
        cfg: &cfg,
        entries: &by_kind,
        layout: &lay,
        task: &task,
        now: now(),
        only: only.as_ref(),
        outside: &p.outside,
        overwrite: &p.overwrite,
        held: &p.held_back,
        left_out: &p.left_out,
        left_out_truncated: p.left_out_truncated,
    };
    if p.mode == SinkMode::Files {
        return export::run(host, &run);
    }
    let mut client = Client::new(&p.sink, &cfg).with_output(&p.output);
    let previous: State = match files::read_state(&p.state) {
        Ok(state) => state,
        Err(why) => return failed(SinkOutcome::Failed, why),
    };
    let (out, error) = push::run(host, &mut client, &run, previous);
    // EXT-151: a note outside the home folder is said only when it was chosen
    let mut outside: Vec<String> = lay.outside.iter().filter(|k| only.as_ref().is_none_or(|o| o.contains(*k))).cloned().collect();
    // XWIKI-159, EXT-156: the notes the host says are outside every home (not narrowed by `only`), after the ones of the plan
    let known: HashSet<String> = outside.iter().cloned().collect();
    outside.extend(p.outside.iter().filter(|o| !known.contains(&o.key)).map(|o| o.key.clone()));
    result::of(&cfg, &lay, &out, error.as_ref(), p.dry_run, &outside, p.outside_truncated)
}

/// `sink/describe` (EXT-150, XWIKI-057): the line "Example: Main / Departments / Infra / My note" that shows where a note lands, made from the target, the home
/// folder and the sample note the host names (a made-up note below the home folder when there is none). From the settings alone: no request to the XWiki.
/// Settings that make no target (no address, a name that is no page name) give no line.
pub fn describe(d: &SinkDescribe) -> SinkDescribed {
    let Ok(cfg) = Config::from_settings(&d.settings, &d.vault_name) else { return SinkDescribed::default() };
    let several = cfg.homes.len() > 1;
    let lines = cfg
        .homes
        .iter()
        .map(|h| {
            // the sample is a note of one home; the other homes get a made-up note below their folder
            let key = match d.sample.as_ref().filter(|s| names::is_inside(&s.key, &h.home)) {
                Some(sample) => sample.key.clone(),
                None if h.home.is_empty() => "Infra/My note.md".to_string(),
                None => format!("{}/Infra/My note.md", h.home),
            };
            let (pages, _) = names::pages(std::slice::from_ref(&key), &h.target, &h.home);
            let shown = pages.get(&key).map(|p| show(&p.0)).unwrap_or_default();
            if several {
                format!("Example for {}: {shown}", h.folder())
            } else {
                format!("Example: {shown}")
            }
        })
        .collect();
    SinkDescribed { lines }
}

/// `sink/check` (EXT-140, XWIKI-012, XWIKI-045, XWIKI-058): the version of the XWiki, who is signed in, and whether the target exists and may be edited. One line.
pub fn check(host: &mut dyn Host, c: &SinkCheck) -> SinkChecked {
    let cfg = match Config::from_settings(&c.settings, &c.vault_name) {
        Ok(c) => c,
        Err(text) => return SinkChecked { ok: false, text },
    };
    let mut client = Client::new(&c.sink, &cfg);
    let version = match client.check(host) {
        Ok(v) => v,
        Err(e) => return SinkChecked { ok: false, text: e.message },
    };
    let mut said = match client.session_user() {
        Some(user) => format!("XWiki {version} answers at {}, signed in as {}", cfg.server, user.rsplit(':').next().unwrap_or(user)),
        None => format!("XWiki {version} answers at {}", cfg.server),
    };
    if client.wiki_differs() {
        said.push_str(&format!(". The wiki is called {:?}; Shale uses that", client.wiki()));
    }
    for home in &cfg.homes {
        let shown = home.space();
        let found = match client.target(host, &PageRef(home.target.clone())) {
            Ok(t) => t,
            Err(e) => return SinkChecked { ok: false, text: format!("{said}. {}", e.message) },
        };
        said.push_str(&match found {
            Target { exists: false, .. } => format!(". The target {shown} does not exist yet: its pages are made on the way"),
            Target { may_edit: Some(true), .. } => format!(". The target {shown} exists and you may edit it"),
            Target { may_edit: Some(false), .. } => format!(". The target {shown} exists, but you may not edit it: a push there would be refused"),
            Target { may_edit: None, .. } => format!(". The target {shown} exists; the server does not tell whether you may edit it"),
        });
    }
    SinkChecked { ok: true, text: said }
}
