//! The mode `files` of a run (EXT-133, XWIKI-041, XWIKI-072): the pages as files in the output folder, which the host copies to the folder the person
//! named (`shale export xwiki <out>`). `<Space>/<Folder>/<Note>/WebHome.xwiki`, the attachments beside them. It reads no network (nothing here has a
//! client), and with `dry_run` it only lists the pages and writes nothing.

use crate::files;
use crate::push::{load_page, open, Run};
use crate::result::{outside_cut_text, outside_keys};
use shale_addon_sdk::host::Host;
use shale_source_protocol::{LineLevel, SinkCount, SinkLine, SinkOutcome, SinkResult};

fn count(label: &str, n: usize) -> SinkCount {
    SinkCount { label: label.to_string(), n: n as u64 }
}

/// Write the pages of the plan that are inside the home folder, with their attachments. The notes outside the home folders are named as in a push (XWIKI-159):
/// the plan's, then the host's list (`r.outside`), with a line when that list is cut (`outside_truncated`); it changes neither the outcome nor the counts.
pub fn run(host: &mut dyn Host, r: &Run, outside_truncated: bool) -> SinkResult {
    let mut lines: Vec<SinkLine> = Vec::new();
    let (mut pages, mut attachments, mut problems) = (0usize, 0usize, 0usize);
    for key in &r.layout.inside {
        if host.cancelled() {
            lines.push(SinkLine { level: LineLevel::Warn, entry: None, text: "Cancelled before the end.".into(), url: None });
            problems += 1;
            break;
        }
        let Some(page_ref) = r.layout.refs.get(key) else { continue };
        let reference = page_ref.reference();
        let page = match load_page(host, r, key) {
            Ok(p) => p,
            Err(why) => {
                problems += 1;
                lines.push(SinkLine { level: LineLevel::Error, entry: Some(key.clone()), text: format!("failed {reference}: {why}"), url: None });
                continue;
            }
        };
        lines.extend(page.warnings.iter().map(|w| SinkLine { level: LineLevel::Warn, entry: None, text: w.clone(), url: None }));
        lines.push(SinkLine { level: LineLevel::Info, entry: Some(key.clone()), text: format!("{}{reference}", if r.dry_run { "would write " } else { "" }), url: None });
        pages += 1;
        attachments += page.attachments.len();
        if r.dry_run {
            continue;
        }
        let dir = files::page_dir(r.output, &page_ref.0);
        let mut written = files::write_page(&dir, &page.title, &page.content);
        for a in &page.attachments {
            if written.is_err() {
                break;
            }
            written = open(host, r.run, &a.key, a.block).and_then(|copy| files::write_attachment(&dir, r.input, &copy, &a.name));
        }
        if let Err(why) = written {
            problems += 1;
            lines.push(SinkLine { level: LineLevel::Error, entry: Some(key.clone()), text: format!("failed {reference}: {why}"), url: None });
        }
    }
    let outside = outside_keys(r.layout, r.only, r.outside);
    if !outside.is_empty() {
        lines.push(SinkLine { level: LineLevel::Warn, entry: None, text: format!("{} chosen note(s) outside the XWiki home folder, not written: {}", outside.len(), outside.join(", ")), url: None });
    }
    if outside_truncated {
        lines.push(SinkLine { level: LineLevel::Warn, entry: None, text: outside_cut_text(), url: None });
    }
    let where_to = if r.dry_run { " would be written" } else { " written" };
    let summary = format!("{pages} page(s), {attachments} attachment(s){where_to}.");
    SinkResult { outcome: if problems == 0 { SinkOutcome::Done } else { SinkOutcome::Partly }, counts: vec![count("pages", pages), count("attachments", attachments), count("failed", problems)], summary, lines, stale: Vec::new() }
}
