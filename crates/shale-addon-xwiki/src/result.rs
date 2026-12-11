//! What a push says when it ends (EXT-137): the counts, the summary and the lines of the result the host shows, and the outcome whose exit code the
//! command gives (0 done, 3 partly, 1 failed, 4 no login, a refused login or an ended session). The texts are the add-on's own (`remote_text`): the host
//! cuts and cleans them before it shows them.

use crate::client::{Error, Kind};
use crate::config::Config;
use crate::push::Outcome;
use shale_source_protocol::{LineLevel, SinkCount, SinkLine, SinkOutcome, SinkResult};

fn count(label: &str, n: usize) -> SinkCount {
    SinkCount { label: label.to_string(), n: n as u64 }
}

fn line(level: LineLevel, entry: Option<&str>, text: String) -> SinkLine {
    SinkLine { level, entry: entry.map(str::to_string).filter(|e| !e.is_empty()), text, url: None }
}

/// The result of a run: `error` is why it stopped, if it did; `outside` are the notes of the plan that are not below the home folder and so not pushed
/// (XWIKI-053).
pub fn of(cfg: &Config, out: &Outcome, error: Option<&Error>, dry_run: bool, outside: &[String]) -> SinkResult {
    let would = if dry_run { "would be " } else { "" };
    let mut lines: Vec<SinkLine> = Vec::new();
    for p in &out.refused {
        lines.push(line(LineLevel::Error, Some(&p.note), format!("refused {}: {}", p.reference, p.why)));
    }
    for p in &out.failed {
        lines.push(line(LineLevel::Error, Some(&p.note), format!("failed {}: {}", p.reference, p.why)));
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
        lines.push(line(LineLevel::Info, Some(note), format!("stays in the XWiki, its note is gone: {page}{}", if note.is_empty() { String::new() } else { format!(" (was {note})") })));
    }
    if !outside.is_empty() {
        lines.push(line(LineLevel::Warn, None, format!("{} chosen note(s) outside the XWiki home folder, not pushed: {}", outside.len(), outside.join(", "))));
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
    ];
    let line_of_counts = format!(
        "XWiki {} at {}, space {}: {} {would}created, {} {would}changed, {} unchanged, {} attachment(s) {would}sent.",
        out.server_version,
        cfg.server,
        cfg.space(),
        out.created.len(),
        out.changed.len(),
        out.unchanged,
        out.attachments
    );
    let (outcome, summary) = match error {
        Some(e) if matches!(e.kind, Kind::Login | Kind::Session) => (SinkOutcome::Auth, e.message.clone()),
        Some(e) => (SinkOutcome::Failed, e.message.clone()),
        None if out.cancelled => (SinkOutcome::Partly, format!("{line_of_counts} Cancelled before the end.")),
        None if !out.refused.is_empty() || !out.failed.is_empty() => (SinkOutcome::Partly, line_of_counts),
        None => (SinkOutcome::Done, line_of_counts),
    };
    SinkResult { outcome, counts, summary, lines }
}
