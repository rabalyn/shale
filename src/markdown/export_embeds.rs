//! Embedded notes in the exports (LINK-019, #766): `![[Note]]`, `![[Note#Heading]]` and `![[Note#^id]]`
//! alone on a line are written out as the text of that note, its section or its block, as the reading
//! view draws them, with the same rules: a note that embeds itself (also through others) and a level
//! beyond the third are a line of words, as are a note, heading or block that is not there.
//!
//! This is the first step of every export, before [`super::export_prep::prepare_for_export`] and before
//! anything counts lines (the labels of the thesis syntax, the IDs of blocks, the messages of errors): the
//! text that comes out is the note as the export reads it, and every step after this one keeps its lines.
//! The block IDs of the host note are read from this text too, not from the note as it is stored.

use super::{find_links, lines_with_offsets, transclusion};
use crate::vault::{FileKind, Vault};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// How many notes may be embedded inside one another (as in the reading view).
pub const MAX_DEPTH: usize = 3;

/// `text`, the text of the note `rel`, with each embedded note written out. The same text when there is none.
pub fn expand<'a>(vault: &Vault, rel: &Path, text: &'a str) -> Cow<'a, str> {
    // the comments of the note as it is stored: a comment that holds another `<!--` or is never closed is said in the export's warnings (#1461)
    super::export_prep::check_comments(text, &crate::vault::rel_to_string(rel));
    // **first of all** the check line and the person's versions of the host note go (OWN-020): nothing below reads a picture address, an embed or a heading of a block
    let own = super::export_prep::private_out(text, &crate::vault::rel_to_string(rel));
    let base: &str = &own;
    // the query blocks: the notes they match are written out where they stand (QUERY-037)
    let blocks = crate::query_block::export::expand(vault, rel, base);
    let done: Option<String> = match expand_embeds(vault, rel, &blocks) {
        Cow::Owned(s) => Some(s),
        Cow::Borrowed(_) => match blocks {
            Cow::Owned(s) => Some(s),
            Cow::Borrowed(_) => None,
        },
    };
    match (done, own) {
        (Some(s), _) | (None, Cow::Owned(s)) => Cow::Owned(s),
        (None, Cow::Borrowed(_)) => Cow::Borrowed(text),
    }
}

/// `text` with every picture and PDF embed whose file is still a Git LFS pointer written as a line of words ("“x.png” is not
/// downloaded (4 MB): download it in Shale first; it is left out"), and those words once each as the warnings (SYNC-099). For
/// the exports whose program reads the files itself (pandoc): it would make a picture of the pointer's text, or fail on it.
pub fn leave_out_pointers<'a>(vault: &Vault, rel: &Path, text: &'a str) -> (Cow<'a, str>, Vec<String>) {
    let mut warnings: Vec<String> = Vec::new();
    if !text.contains("![") {
        return (Cow::Borrowed(text), warnings);
    }
    let fenced = super::fenced_code_lines(text);
    let mut changed = false;
    let lines: Vec<String> = text
        .split('\n')
        .enumerate()
        .map(|(n, line)| {
            if fenced.get(n).copied().unwrap_or(false) || !line.contains("![") {
                return line.to_string();
            }
            let mut out = line.to_string();
            for l in find_links(line).iter().rev().filter(|l| l.embed) {
                let Some((p, abs)) = vault.resolve_media(&l.target, Some(rel)).file(vault) else { continue };
                if !(crate::media::is_image(&p) || crate::pdf::view::is_pdf(&p)) {
                    continue;
                }
                let Some(words) = crate::git::lfs::not_downloaded_words(&abs) else { continue };
                let warning = format!("{words}; it is left out");
                out.replace_range(l.range.clone(), &format!("*{warning}*"));
                changed = true;
                if !warnings.contains(&warning) {
                    warnings.push(warning);
                }
            }
            out
        })
        .collect();
    if changed {
        (Cow::Owned(lines.join("\n")), warnings)
    } else {
        (Cow::Borrowed(text), warnings)
    }
}

fn expand_embeds<'a>(vault: &Vault, rel: &Path, text: &'a str) -> Cow<'a, str> {
    if !text.contains("![") {
        return Cow::Borrowed(text);
    }
    let mut open = vec![rel.to_path_buf()];
    // a carousel is written out first, so a slide that is a note is an embed on a line of its own (PDF-047)
    let out = expand_in(vault, &crate::carousel::flatten(text), &mut open);
    if out == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(out)
    }
}

/// `text` as the note at the end of `open` (the notes being written out, the host first) holds it.
fn expand_in(vault: &Vault, text: &str, open: &mut Vec<PathBuf>) -> String {
    let fenced = super::fenced_code_lines(text);
    let lines = lines_with_offsets(text);
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (n, (_, line)) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let links = if fenced.get(n).copied().unwrap_or(false) || !trimmed.starts_with("![") { Vec::new() } else { find_links(line) };
        match links.as_slice() {
            [l] if l.embed && trimmed.len() == l.range.len() => match written(vault, l, open) {
                // blank lines around it: it is a block of its own, as the reading view draws it
                Some(inner) => out.push(format!("\n{inner}\n")),
                None => out.push(line.to_string()),
            },
            _ => out.push(line.to_string()),
        }
    }
    out.join("\n")
}

/// The text the embed `l` is written as; none when it is no note (a picture, a sound, a PDF, a drawing: it stays).
fn written(vault: &Vault, l: &super::LinkSpan, open: &mut Vec<PathBuf>) -> Option<String> {
    let host = open.last()?.clone();
    // a text file: a fenced code block (PDF-046)
    if let Some(code) = crate::text_view::export::written(vault, &host, l) {
        return Some(code);
    }
    let part = l.heading.as_deref();
    let label = format!("{}{}", l.target.trim(), part.map(|p| format!("#{p}")).unwrap_or_default());
    let Some(rel) = vault.resolve(&l.target, Some(&host)).filter(|r| vault.file(r).is_some_and(|f| f.kind == FileKind::Note)) else {
        if l.target.trim().is_empty() || !transclusion::names_a_note(&l.target) || vault.resolve_media(&l.target, Some(&host)).file(vault).is_some() {
            return None;
        }
        return Some(format!("*Note “{}” does not exist*", l.target.trim()));
    };
    if open.contains(&rel) {
        return Some(format!("*“{label}” embeds itself*"));
    }
    if open.len() > MAX_DEPTH {
        return Some(format!("*“{label}” is nested too deep*"));
    }
    if let Some(n) = vault.notes.get(&rel) {
        super::export_prep::check_comments(&n.text, &crate::vault::rel_to_string(&rel));
    }
    // the embedded note without its versions of the person's, before a heading or a block is cut out of it (OWN-020)
    let text = super::export_prep::note_text(vault, &rel);
    let Some(shown) = transclusion::excerpt(&text, part) else {
        let what = if part.is_some_and(|p| p.trim_start().starts_with('^')) { "block" } else { "heading" };
        return Some(format!("*No {what} “{}” in “{}”*", part.unwrap_or_default().trim(), l.target.trim()));
    };
    open.push(rel);
    let inner = expand_in(vault, &crate::carousel::flatten(&shown), open);
    open.pop();
    Some(inner)
}
