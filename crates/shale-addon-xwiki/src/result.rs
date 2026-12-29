//! What a push says when it ends (EXT-137): the counts, the summary and the lines of the result the host shows, and the outcome whose exit code the
//! command gives (0 done, 3 partly, 1 failed, 4 no login, a refused login or an ended session). The texts are the add-on's own (`remote_text`): the host
//! cuts and cleans them before it shows them.

use crate::client::{Error, Kind};
use crate::config::Config;
use crate::plan::Layout;
use crate::push::Outcome;
use shale_source_protocol::{LineLevel, SinkCount, SinkLine, SinkOutcome, SinkOutside, SinkResult, MAX_OUTSIDE};
use std::collections::HashSet;

fn count(label: &str, n: usize) -> SinkCount {
    SinkCount { label: label.to_string(), n: n as u64 }
}

/// The notes to name as outside the home folders, for a push and for the export alike (XWIKI-159): the notes of the plan outside every home, said only when
/// chosen (EXT-151, `only`), then the ones the host lists (EXT-156, not narrowed by `only`) that the plan did not name already.
pub fn outside_keys(lay: &Layout, only: Option<&HashSet<String>>, listed: &[SinkOutside]) -> Vec<String> {
    let mut keys: Vec<String> = lay.outside.iter().filter(|k| only.is_none_or(|o| o.contains(*k))).cloned().collect();
    let known: HashSet<String> = keys.iter().cloned().collect();
    keys.extend(listed.iter().filter(|o| !known.contains(&o.key)).map(|o| o.key.clone()));
    keys
}

/// The line that says the host's list of outside notes is cut (XWIKI-159), the same text in a push and in the export.
pub fn outside_cut_text() -> String {
    format!("the list of notes outside the XWiki home folder is cut at {MAX_OUTSIDE}, more lie outside")
}

fn line(level: LineLevel, entry: Option<&str>, text: String) -> SinkLine {
    SinkLine { level, entry: entry.map(str::to_string).filter(|e| !e.is_empty()), text, url: None }
}

/// The lines of a run over several homes (XWIKI-161): for each home a heading with its folder and its target and the counts of its notes, then one line
/// for each of its pages that was (or, in a dry run, would be) created or changed. A run over one home has none of this.
fn by_home(lay: &Layout, out: &Outcome, dry_run: bool) -> Vec<SinkLine> {
    let would = if dry_run { "would be " } else { "" };
    let mut lines = Vec::new();
    for group in &lay.groups {
        let pages: Vec<(&String, String)> = group.notes.iter().filter_map(|k| lay.refs.get(k).map(|p| (k, p.reference()))).collect();
        let of_home = |reference: &String| pages.iter().find(|(_, r)| r == reference).map(|(k, _)| (*k).clone());
        let (created, changed): (Vec<&String>, Vec<&String>) = (out.created.iter().filter(|r| of_home(r).is_some()).collect(), out.changed.iter().filter(|r| of_home(r).is_some()).collect());
        let mine = |note: &String| group.notes.contains(note);
        let (refused, failed) = (out.refused.iter().filter(|p| mine(&p.note)).count(), out.failed.iter().filter(|p| mine(&p.note)).count());
        lines.push(line(LineLevel::Info, None, format!("Home {} into {}: {} {would}created, {} {would}changed, {refused} refused, {failed} failed", group.home.folder(), group.home.space(), created.len(), changed.len())));
        for (what, list) in [("created", &created), ("changed", &changed)] {
            for reference in list {
                lines.push(line(LineLevel::Info, of_home(reference).as_deref(), format!("{would}{what}: {reference}")));
            }
        }
    }
    lines
}

/// The words of a run that stopped at an error (EXT-203): the error's message, and when pages were already created or changed (no dry run) what they were, since the command
/// prints nothing but this summary for a failed push. The sentence that the next push leaves them alone is true when the state was saved; when the message or a warning says it
/// could not be recorded it is left out. The message is cut at 400 characters, so the whole stays below the 500 of a summary.
fn stopped_words(message: &str, out: &Outcome, dry_run: bool) -> String {
    let parts: Vec<String> = [(out.created.len(), "created"), (out.changed.len(), "changed")].iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
    if dry_run || parts.is_empty() {
        return message.to_string();
    }
    let said: String = if message.chars().count() > 400 { message.chars().take(399).chain(std::iter::once('…')).collect() } else { message.to_string() };
    let stop = if said.ends_with(['.', '!', '?']) { "" } else { "." };
    let lost = message.contains("could not be recorded") || out.warnings.iter().any(|w| w.contains("could not be recorded"));
    format!("{said}{stop} Before it stopped: {}.{}", parts.join(", "), if lost { "" } else { " The next push leaves them alone." })
}

/// The result of a run: `error` is why it stopped, if it did; `lay` says which notes are in which home; `outside` are the notes of the plan, and the ones the host
/// lists (EXT-156), that are not below a home folder and so not pushed (XWIKI-053), `outside_truncated` that the host's list is cut (XWIKI-159). With several homes the lines are grouped by home (XWIKI-161); a dry run of the settings of the time
/// before the list of homes says so (XWIKI-160).
pub fn of(cfg: &Config, lay: &Layout, out: &Outcome, error: Option<&Error>, dry_run: bool, outside: &[String], outside_truncated: bool) -> SinkResult {
    let would = if dry_run { "would be " } else { "" };
    let mut lines: Vec<SinkLine> = Vec::new();
    if dry_run && cfg.old_settings {
        lines.push(line(LineLevel::Info, None, "One home from the old settings: add it as a row on Settings → Add-ons → Publishing".to_string()));
    }
    if lay.groups.len() > 1 {
        lines.extend(by_home(lay, out, dry_run));
    }
    for p in &out.refused {
        lines.push(line(LineLevel::Error, Some(&p.note), format!("refused {}: {}", p.reference, p.why)));
    }
    for p in &out.failed {
        lines.push(line(LineLevel::Error, Some(&p.note), format!("failed {}: {}", p.reference, p.why)));
    }
    for (key, why) in &out.stale {
        lines.push(line(LineLevel::Warn, Some(key), why.clone()));
    }
    for (key, said) in &out.overwritten {
        lines.push(line(LineLevel::Info, Some(key), said.clone()));
    }
    for w in &out.warnings {
        lines.push(line(LineLevel::Warn, None, w.clone()));
    }
    for (page, name) in &out.deleted {
        lines.push(line(LineLevel::Info, None, format!("{} the attachment {name} of {page}, no note uses it", if dry_run { "would delete" } else { "deleted" })));
    }
    for (page, name, why) in &out.not_deleted {
        lines.push(line(LineLevel::Warn, None, format!("not deleted: the attachment {name} of {page}: {why}")));
    }
    for (page, note) in &out.orphans {
        let was = if note.is_empty() { String::new() } else { format!(" (was {note})") };
        // XWIKI-159: a note that still exists outside the home folder is not gone: it moved out
        let why = match (out.moved_out.contains(page), out.left_out_truncated) {
            (true, _) => "its note moved out of the home folder and is not pushed any more",
            // the host's list of notes it does not send is cut: nothing is claimed that is not known
            (false, true) => "its note is gone or was not sent",
            (false, false) => "its note is gone",
        };
        lines.push(line(LineLevel::Info, Some(note), format!("stays in the XWiki, {why}: {page}{was}")));
    }
    // EXT-204: the note exists and is not sent in this run: the page is as it was, and the host says why the note is not sent
    for (page, note) in &out.not_sent {
        lines.push(line(LineLevel::Warn, Some(note), format!("{page}: stays in the XWiki as it was; its note {note} is not sent in this run")));
    }
    if !outside.is_empty() {
        lines.push(line(LineLevel::Warn, None, format!("{} chosen note(s) outside the XWiki home folder, not pushed: {}", outside.len(), outside.join(", "))));
    }
    if outside_truncated {
        lines.push(line(LineLevel::Warn, None, outside_cut_text()));
    }
    let counts = vec![
        count("created", out.created.len()),
        count("changed", out.changed.len()),
        count("unchanged", out.unchanged),
        count("refused", out.refused.len()),
        count("failed", out.failed.len()),
        count("attachments sent", out.attachments),
        count("attachments deleted", out.deleted.len()),
        count("stay in the XWiki", out.orphans.len()),
        count("not sent, stay as they were", out.not_sent.len()),
    ];
    let line_of_counts = format!(
        "XWiki {} at {}, space {}: {} {would}created, {} {would}changed, {} unchanged, {} attachment(s) {would}sent.",
        out.server_version,
        cfg.server,
        cfg.spaces(),
        out.created.len(),
        out.changed.len(),
        out.unchanged,
        out.attachments
    );
    let (outcome, summary) = match error {
        Some(e) if matches!(e.kind, Kind::Login | Kind::Session) => (SinkOutcome::Auth, stopped_words(&e.message, out, dry_run)),
        Some(e) => (SinkOutcome::Failed, stopped_words(&e.message, out, dry_run)),
        None if out.cancelled => (SinkOutcome::Partly, format!("{line_of_counts} Cancelled before the end.")),
        None if !out.refused.is_empty() || !out.failed.is_empty() || !out.stale.is_empty() => (SinkOutcome::Partly, line_of_counts),
        None => (SinkOutcome::Done, line_of_counts),
    };
    SinkResult { outcome, counts, summary, lines, stale: out.stale.iter().map(|(k, _)| k.clone()).collect() }
}
