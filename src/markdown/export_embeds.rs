//! Embedded notes in the exports (LINK-019, #766): `![[Note]]`, `![[Note#Heading]]` and `![[Note#^id]]`
//! alone on a line are written out as the text of that note, its section or its block, as the reading
//! view draws them, with the same rules: a note that embeds itself (also through others) and a level
//! beyond the third are a line of words, as are a note, heading or block that is not there.
//!
//! The comments of each note are taken out of its own text first (see [`expand`], #1461), before another note's text is written into it.
//!
//! This is the first step of every export, before [`super::export_prep::prepare_for_export`] and before
//! anything counts lines (the labels of the thesis syntax, the IDs of blocks, the messages of errors): the
//! text that comes out is the note as the export reads it, and every step after this one keeps its lines.
//! The block IDs of the host note are read from this text too, not from the note as it is stored.

use super::export_scope::{Scope, FILE_NOT_AVAILABLE, NOT_AVAILABLE};
use super::{find_links, lines_with_offsets, transclusion};
use crate::vault::{FileKind, Vault};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// How many notes may be embedded inside one another (as in the reading view).
pub const MAX_DEPTH: usize = 3;

/// What is done to the text of each note before its comments are taken out: the Word export keeps the comment lines of its lists (`<!-- list: … -->`), which the
/// scan of the comments would take with all others.
pub type Prep<'p> = &'p dyn for<'t> Fn(&'t str) -> Cow<'t, str>;

fn no_prep(text: &str) -> Cow<'_, str> {
    Cow::Borrowed(text)
}

/// `text`, the text of the note `rel`, with each embedded note written out. The same text when there is none.
///
/// **Each note's comments are taken out of its own text, before anything of another note is written in** (#1461, EDIT-316): the host's after its versions of the
/// person's, the query blocks and the embeds are written into the text without comments (so an embed or a block inside a comment is never written), and an embedded note's
/// after `note_text` and before a section is cut out of it (a comment that starts above the section counts). Marks of one note never pair with those of another; the
/// lines stay (`comments::strip` keeps the line breaks). A mark without a partner that is left meets one of another note in the last strip of
/// [`super::export_prep::prepare_for_export`]; when that takes text out, the export says so ([`super::export_prep::check_met`]).
///
/// `scope` says which notes may be written in (SITE-106): every one for the exports of a note or a book, the published ones for the website.
pub fn expand<'a>(vault: &Vault, rel: &Path, text: &'a str, scope: Scope) -> Cow<'a, str> {
    expand_with(vault, rel, text, &no_prep, scope)
}

/// [`expand`], with `prep` applied to the text of each note first (the host's and every embedded one).
pub fn expand_with<'a>(vault: &Vault, rel: &Path, text: &'a str, prep: Prep, scope: Scope) -> Cow<'a, str> {
    let name = crate::vault::rel_to_string(rel);
    // the comments of the note as it is stored: a comment that holds another `<!--` or is never closed is said in the export's warnings (#1461)
    super::export_prep::check_comments(text, &name);
    super::export_prep::check_footnotes(text, &name);
    // **first of all** the check line and the person's versions of the host note go (OWN-020): nothing below reads a picture address, an embed or a heading of a block
    let own = super::export_prep::private_out(text, &name);
    let alone = comments_out(&own, prep);
    // the query blocks: the notes they match are written out where they stand (QUERY-037)
    let blocks = crate::query_block::export::expand(vault, rel, &alone, scope);
    let done: Option<String> = match expand_embeds(vault, rel, &blocks, prep, scope) {
        Cow::Owned(s) => Some(s),
        Cow::Borrowed(_) => match blocks {
            Cow::Owned(s) => Some(s),
            Cow::Borrowed(_) => None,
        },
    };
    let changed = done.is_some() || matches!(alone, Cow::Owned(_)) || matches!(own, Cow::Owned(_));
    if !changed {
        return Cow::Borrowed(text);
    }
    let written_in = done.is_some();
    let out = done.unwrap_or_else(|| alone.into_owned());
    if written_in {
        super::export_prep::check_met(&out, &name);
    }
    Cow::Owned(out)
}

/// The text of one note without its comments, after `prep`: what is written into another note's text.
pub(crate) fn comments_out<'t>(text: &'t str, prep: Prep) -> Cow<'t, str> {
    match prep(text) {
        Cow::Borrowed(t) => super::comments::strip(t),
        Cow::Owned(s) => Cow::Owned(super::comments::strip(&s).into_owned()),
    }
}

/// Whether `s` may hold an embed: `![` of a wiki or Markdown embed, or the `<img` of an HTML tag (DOCX-027, in any case).
fn has_embed_start(s: &str) -> bool {
    s.contains("![") || s.as_bytes().windows(4).any(|w| w.eq_ignore_ascii_case(b"<img"))
}

/// `text` with every picture and PDF embed (also an `<img>` tag of the vault, DOCX-027) whose file is still a Git LFS pointer written as a line of words ("“x.png” is not
/// downloaded (4 MB): download it in Shale first; it is left out"), and those words once each as the warnings (SYNC-099). For
/// the exports whose program reads the files itself (pandoc): it would make a picture of the pointer's text, or fail on it.
pub fn leave_out_pointers<'a>(vault: &Vault, rel: &Path, text: &'a str) -> (Cow<'a, str>, Vec<String>) {
    let mut warnings: Vec<String> = Vec::new();
    if !has_embed_start(text) {
        return (Cow::Borrowed(text), warnings);
    }
    let fenced = super::fenced_code_lines(text);
    let mut changed = false;
    let lines: Vec<String> = text
        .split('\n')
        .enumerate()
        .map(|(n, line)| {
            if fenced.get(n).copied().unwrap_or(false) || !has_embed_start(line) {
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

fn expand_embeds<'a>(vault: &Vault, rel: &Path, text: &'a str, prep: Prep, scope: Scope) -> Cow<'a, str> {
    if !text.contains("![") {
        return Cow::Borrowed(text);
    }
    let mut open = vec![rel.to_path_buf()];
    // a carousel is written out first, so a slide that is a note is an embed on a line of its own (PDF-047)
    // (the number of the embed that is written next: the labels of the footnotes of each embedded note are its own, EDIT-320)
    let mut count = 0;
    let out = expand_in(vault, &crate::carousel::flatten(text), &mut open, &mut count, prep, scope);
    if out == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(out)
    }
}

/// `text` as the note at the end of `open` (the notes being written out, the host first) holds it.
fn expand_in(vault: &Vault, text: &str, open: &mut Vec<PathBuf>, count: &mut usize, prep: Prep, scope: Scope) -> String {
    let fenced = super::fenced_code_lines(text);
    let lines = lines_with_offsets(text);
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (n, (_, line)) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let links = if fenced.get(n).copied().unwrap_or(false) || !trimmed.starts_with("![") { Vec::new() } else { find_links(line) };
        match links.as_slice() {
            [l] if l.embed && trimmed.len() == l.range.len() => match written(vault, l, open, count, prep, scope) {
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
fn written(vault: &Vault, l: &super::LinkSpan, open: &mut Vec<PathBuf>, count: &mut usize, prep: Prep, scope: Scope) -> Option<String> {
    let host = open.last()?.clone();
    // a text file: a fenced code block (PDF-046)
    if let Some(code) = crate::text_view::export::written(vault, &host, l, scope) {
        return Some(code);
    }
    let part = l.heading.as_deref();
    let label = format!("{}{}", l.target.trim(), part.map(|p| format!("#{p}")).unwrap_or_default());
    let Some(rel) = vault.resolve(&l.target, Some(&host)).filter(|r| vault.file(r).is_some_and(|f| f.kind == FileKind::Note)) else {
        if l.target.trim().is_empty() || !transclusion::names_a_note(&l.target) || vault.resolve_media(&l.target, Some(&host)).file(vault).is_some() {
            return None;
        }
        return Some(site_or(scope, &open[0], l, "it does not exist", || format!("*Note “{}” does not exist*", l.target.trim())));
    };
    // in the site **first of all**: a note that is not published (or whose name is ambiguous, as for a link, SITE-017) is not read, not even for the words below (SITE-106)
    if scope.is_site() {
        let why = if !scope.note(&rel) { Some("it is not published") } else { vault.ambiguity(&l.target, Some(&host)).map(|_| "its name is ambiguous") };
        if let Some(why) = why {
            return Some(site_or(scope, &open[0], l, why, String::new));
        }
    }
    if open.contains(&rel) {
        return Some(words(scope, "A note embeds itself", || format!("*“{label}” embeds itself*")));
    }
    if open.len() > MAX_DEPTH {
        return Some(words(scope, "An embedded note is nested too deep", || format!("*“{label}” is nested too deep*")));
    }
    // a note that cannot be read has no text to write: words in its place, and the reason in the warnings, never a path or text (#1488)
    if let Some(why) = super::export_prep::unreadable(vault, &rel) {
        super::export_prep::unreadable_embed(&crate::vault::rel_to_string(&rel), &why);
        return Some(site_or(scope, &open[0], l, "it cannot be read", || format!("*Note “{}” could not be read*", l.target.trim())));
    }
    if let Some(n) = vault.notes.get(&rel) {
        super::export_prep::check_comments(&n.text, &crate::vault::rel_to_string(&rel));
        super::export_prep::check_footnotes(&n.text, &crate::vault::rel_to_string(&rel));
    }
    // the embedded note without its versions of the person's, before a heading or a block is cut out of it (OWN-020)
    let text = super::export_prep::note_text(vault, &rel);
    // its comments are taken out of its own text, before a section is cut out of it (a comment that starts above the heading counts)
    let text = comments_out(&text, prep);
    let Some(shown) = transclusion::excerpt(&text, part) else {
        let what = if part.is_some_and(|p| p.trim_start().starts_with('^')) { "block" } else { "heading" };
        return Some(words(scope, &format!("The embedded note has no such {what}"), || format!("*No {what} “{}” in “{}”*", part.unwrap_or_default().trim(), l.target.trim())));
    };
    // its footnotes are its own: their labels are renamed, and a section brings the definitions it uses (EDIT-320)
    *count += 1;
    let shown = super::footnote_embed::for_embed(&text, &shown, part.is_some_and(|p| !p.trim().is_empty()), *count);
    open.push(rel);
    let inner = expand_in(vault, &crate::carousel::flatten(&shown), open, count, prep, scope);
    open.pop();
    Some(inner)
}

/// The line of words for a case: `site` (no name, no target) in the site, `full` (it names the target) elsewhere.
fn words(scope: Scope, site: &str, full: impl FnOnce() -> String) -> String {
    if scope.is_site() {
        format!("*{site}*")
    } else {
        full()
    }
}

/// The line of words for a note that is not shown: in the site always the one phrase [`NOT_AVAILABLE`], so the page cannot tell a note that is private from one that is not
/// there or cannot be read, and the reason, the page and the typed target in the warnings; elsewhere `full`.
fn site_or(scope: Scope, page: &Path, l: &super::LinkSpan, why: &str, full: impl FnOnce() -> String) -> String {
    if !scope.is_site() {
        return full();
    }
    scope.warn(format!("{}: the embed of “{}” is not written out: {why}", crate::vault::rel_to_string(page), l.target.trim()));
    format!("*{NOT_AVAILABLE}*")
}

/// The words that stand for a text file that is held back in the site; the file is named in the warnings only.
pub(crate) fn file_held_back(page: &Path, l: &super::LinkSpan, scope: Scope, why: &str) -> String {
    scope.warn(format!("{}: the embed of the file “{}” is not written out: {why}", crate::vault::rel_to_string(page), l.target.trim()));
    format!("*{FILE_NOT_AVAILABLE}*")
}
