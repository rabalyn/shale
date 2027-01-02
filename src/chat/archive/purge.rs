//! What a deletion removes besides the block (CHAT-444, CHAT-445, #828): "sometimes passwords are shared", so the
//! text of a deleted message goes from everything Shale keeps of it. [`after_deletion`] is called by
//! [`follow::redact_block`](super::follow::redact_block) when the block has been changed:
//!
//! - the **saved file** of the message in `z_media/` is deleted (when no other note links it),
//! - the **undo steps** of the note are dropped (open buffers and `.shale/undo/`),
//! - the copies of the note and of the file in **`.trash/`** are scrubbed the same way,
//! - the **clipboard** is emptied when it holds the text (best effort),
//! - the deletion is queued for the **file history and the git history** (`git::purge`, CHAT-446…CHAT-449): there
//!   it is a note path, an event id and file paths, never the text.
//!
//! Every note, copy, file or folder that a step could not clean or look through is **named in the lasting report** of the purge (CHAT-578, CHAT-571): a note that cannot be read as
//! text, cannot be written back in its encoding, was saved by another program meanwhile or cannot be read at all, a folder that cannot be listed, a file that stays because something
//! that cannot be read may use it. A note is read as `vault::decode_note` reads it (a single-byte encoding and a byte order mark stay) and changed by the checked writers; one that is left is
//! never re-encoded or damaged, and nothing is queued for the history for it. Nothing says that a deletion is clean while such an entry is open.

use super::raw_diagram;
use super::render::{self, anchor};
use super::{transcript, NoteIo};
use crate::git::purge::{self, merge_remains, Reason, Redaction, Remain};
use crate::git::TreeGuard;
use crate::git::{holding, names};
use std::io;
use std::path::{Path, PathBuf};

/// The block of an event as the note has it now (its text and links, without the block id), before it is deleted.
pub fn block_of(io: &dyn NoteIo, rel: &Path, event_id: &str) -> Option<String> {
    let text = match io.open_text(rel) {
        Some(t) => t.to_string(),
        None => crate::vault::read_note_file(&io.vault().root.join(rel)).ok()?.0,
    };
    let id = anchor(event_id);
    // (a parser that fails on the text is an error in Shale, DATA-034: the message is not read, and the note is not changed for it)
    crate::vault::guarded(&text, || transcript::parse(&text)).ok()?.msgs.into_iter().find(|m| m.anchor == id).map(|m| m.body).filter(|b| b != render::DELETED)
}

/// `f` on `text`, where a panic of the reading is caught as the vault catches it (DATA-034, #1506, [`crate::vault::guarded`]): a text it fails on changes nothing and `panicked` says
/// that it was not read, so the note is named as one that was not cleaned (CHAT-578).
pub fn caught(f: &dyn Fn(&str) -> Option<String>, panicked: &std::cell::Cell<bool>, text: &str) -> Option<String> {
    crate::vault::guarded(text, || f(text)).unwrap_or_else(|_| {
        panicked.set(true);
        None
    })
}

/// What a deletion could not clean (CHAT-578): the lines of the lasting report, and the notes of the vault (outside the trash) that are to be tried again.
#[derive(Default)]
pub(super) struct Left {
    pub remains: Vec<Remain>,
    pub open: Vec<PathBuf>,
    /// The texts that Shale's own reading failed on (DATA-034): a copy that holds one is not written by the writers that have no `Vault` (the trash).
    pub failed: crate::vault::FailedTexts,
}

impl Left {
    /// An empty one that knows the texts the reading of `vault` failed on.
    pub fn of(vault: &crate::vault::Vault) -> Left {
        Left { failed: vault.failed_texts(), ..Left::default() }
    }
}

/// Add the note, file or folder `path` to `left` with the reason (the same one twice is one entry).
fn leave(left: &mut Left, path: &Path, reason: Reason) {
    let note = if path.as_os_str().is_empty() { "(the vault folder)".to_string() } else { crate::vault::rel_to_string(path) };
    merge_remains(&mut left.remains, &[Remain { note, versions: 1, reason }]);
}

/// [`leave`] for a note of the vault that is tried again (it is in the list of the open deletions).
fn leave_open(left: &mut Left, path: &Path, reason: Reason) {
    leave(left, path, reason);
    if !left.open.iter().any(|p| p == path) {
        left.open.push(path.to_path_buf());
    }
}

/// Why a change of the note `rel` failed with `e`: Shale's own reading of it failed (`read_failed`, DATA-034: the writer refused it), it cannot be read as text, the cleaned text cannot
/// be written in its encoding, or it could not be changed.
fn why_left(root: &Path, rel: &Path, e: &io::Error, read_failed: bool) -> Reason {
    if read_failed {
        return Reason::ReadFailed;
    }
    match crate::vault::read_note_bytes(&root.join(rel)) {
        Err(re) if re.kind() == io::ErrorKind::InvalidData => Reason::FileUndecodable,
        Err(_) => Reason::NotRead,
        Ok(_) if e.kind() == io::ErrorKind::InvalidData => Reason::FileUnencodable,
        Ok(_) => Reason::NotChanged,
    }
}

/// Put what could not be cleaned into the lasting report (notes and counts, never a text).
fn report(io: &dyn NoteIo, left: &[Remain]) -> io::Result<()> {
    if left.is_empty() {
        return Ok(());
    }
    io.purge_store().and_then(|dir| purge::write_report(&dir, left, &[], crate::time::now()))
}

/// The note `rel` of the deleted message `event_id` could not be changed (`e`): it is named in the lasting report and put in the list of the open deletions, which is tried again (CHAT-578),
/// and **nothing is queued for the history**: the note still holds the text, so a rewritten version would be made again by the next save and the purge would call it clean. An error only
/// when the report or the list cannot be kept.
pub fn note_not_cleaned(io: &dyn NoteIo, rel: &Path, event_id: &str, e: &io::Error) -> io::Result<()> {
    note_not_cleaned_for(io, rel, event_id, e, false)
}

/// [`note_not_cleaned`] where Shale's own reading of the note failed in the purge itself (`panicked`, [`caught`]), or in the vault (DATA-034): the reason says so.
pub fn note_not_cleaned_for(io: &dyn NoteIo, rel: &Path, event_id: &str, e: &io::Error, panicked: bool) -> io::Result<()> {
    let mut left = Left::default();
    leave(&mut left, rel, why_left(&io.vault().root, rel, e, panicked || io.vault().read_failed(rel)));
    report(io, &left.remains)
        .and_then(|()| io.purge_store().and_then(|dir| purge::open::add(&dir, rel, event_id, crate::time::now()).map(|_| ())))
        .map_err(|re| io::Error::other(format!("{}: {e}; it could not be kept in the report of the purge either ({re})", crate::vault::rel_to_string(rel))))
}

/// Who holds the message of `event_id` **undeleted** now (CHAT-578): the notes outside the trash that a deletion would still change (`follow::redact_keeping` finds the block, a quote
/// with its text or its value in a check line: a block that reads "Message deleted" holds nothing, though it has the block id), and whether it is not known for some note or folder
/// (it cannot be read as text or at all, or a folder cannot be listed).
pub struct Holders {
    pub found: Vec<PathBuf>,
    pub unknown: bool,
}

/// [`Holders`] of the message `event_id`; `also` is a note that is looked at even when the walk does not list it (a note of a hidden folder).
pub fn find_holders(io: &dyn NoteIo, event_id: &str, also: Option<&Path>) -> Holders {
    let root = &io.vault().root;
    let key = format!("^{}", anchor(event_id));
    let (mut notes, mut unlisted) = (vec![], vec![]);
    holding::notes_of_vault(root, &mut notes, &mut unlisted);
    if let Some(x) = also.filter(|x| !notes.iter().any(|n| n == x)) {
        notes.push(x.to_path_buf());
    }
    let mut holders = Holders { found: vec![], unknown: !unlisted.is_empty() };
    for n in notes {
        let text = match io.open_text(&n) {
            Some(t) => t.to_string(),
            None => match crate::fsutil::read(root.join(&n)) {
                Ok(bytes) if !crate::vault::bytes_may_hold(&bytes, &key) => continue,
                Ok(bytes) => match crate::vault::decode_note(bytes) {
                    Ok((t, _)) => t,
                    Err(_) => {
                        holders.unknown = true;
                        continue;
                    }
                },
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => {
                    holders.unknown = true;
                    continue;
                }
            },
        };
        // (a reading that fails on the text is not known to hold nothing: DATA-034)
        match crate::vault::guarded(&text, || super::follow::redact_keeping(&text, event_id)) {
            Ok(Some(_)) => holders.found.push(n),
            Ok(None) => {}
            Err(_) => holders.unknown = true,
        }
    }
    holders
}

/// Remove what Shale kept of the text of a deleted message. A step that fails does not stop the others; **what could not be cleaned is named in the lasting report** (CHAT-578) and the
/// deletion is queued for the history in any case. An error only for what could not be put there either (the report or the queue cannot be written).
///
/// While a drive inside the vault is away (CHAT-586) the notes on it are not known: the file stays, and the deletion stays in the list of the open deletions with the file, so that the
/// retry ends it when the drive is back. True: it waits there, so the caller leaves the entry.
pub fn after_deletion(io: &mut dyn NoteIo, rel: &Path, event_id: &str, old_body: &str) -> io::Result<bool> {
    let root = io.vault().root.clone();
    let mut errors: Vec<String> = vec![];
    let mut left = Left::of(io.vault());
    let mut files: Vec<String> = vec![];
    let mut kept: Vec<String> = vec![];
    // only the file the archive saved for this message: its own line, never a link the sender's text holds (SEC-033)
    let media = crate::media::MediaFolder::load(&root);
    let mut saved: Vec<PathBuf> = render::saved_attachment_line(old_body, &media).iter().filter_map(|l| render::saved_link(l, &media)).collect();
    // the file that an earlier try left because a drive was away: held to the same shape as a link
    match io.purge_store().and_then(|dir| purge::open::files_of(&dir, rel, event_id)) {
        Ok(left) => saved.extend(left.iter().filter_map(|f| render::saved_link(&format!("[[{f}]]"), &media))),
        Err(e) => errors.push(format!("the list of the open deletions could not be read ({e})")),
    }
    for f in saved {
        // `saved_link` checked the shape (plain names, the media folder or a files folder of the chat data, SEC-033); `confined` that no link is followed (SEC-032)
        let Some(abs) = purge::confined(&root, &f) else { continue };
        let found = match linked_elsewhere(io, &root, &f) {
            // a drive that went while the notes were searched holds notes that nobody read (CHAT-586)
            Link::No if !crate::git::drives::not_seen(&root).is_empty() => Link::Doubt,
            found => found,
        };
        match found {
            Link::Named => {}
            Link::Doubt => {
                leave(&mut left, &f, Reason::FileKept);
                kept.push(names::key(&f));
            }
            Link::No => {
                if remove_file(&abs).is_err() {
                    leave(&mut left, &f, Reason::NotChanged);
                }
                files.push(names::key(&f));
            }
        }
    }
    let mut also: Vec<String> = vec![];
    scrub_other_notes(io, &root, rel, event_id, &mut also, &mut left);
    // (a failure of the trash is in `left` already; the error is for the answer of a question, which tries again)
    let _ = scrub_trash(io.tree()?, &root, rel, event_id, &mut files, &mut also, &mut left);
    io.forget_undo(rel);
    io.forget_text(&texts_of(old_body));
    // the queue is made whatever the steps before did
    let queued = io.purge_store().and_then(|dir| purge::queue(&dir, Redaction { note: names::key(rel), event_id: event_id.to_string(), also, files, blocks_of: None, blocks: vec![], answered: 0, block_ids: vec![] }));
    if let Err(e) = queued {
        errors.push(format!("the deletion could not be queued for the history ({e})"));
    }
    // the notes of the vault that were left are tried again later (CHAT-578)
    let opened = io.purge_store().and_then(|dir| left.open.iter().try_for_each(|n| purge::open::add(&dir, n, event_id, crate::time::now()).map(|_| ())));
    if let Err(e) = opened {
        errors.push(format!("the notes that were left could not be put in the list of the open deletions ({e})"));
    }
    // (asked after the looks: a drive that went while they ran is one too)
    let waits = !crate::git::drives::not_seen(&root).is_empty();
    if waits {
        if let Err(e) = io.purge_store().and_then(|dir| purge::open::add_with(&dir, rel, event_id, &kept, crate::time::now())) {
            errors.push(format!("the deletion could not be kept in the list of the open deletions ({e})"));
        }
    }
    if let Err(e) = report(io, &left.remains) {
        errors.extend(left.remains.iter().map(Remain::words));
        errors.push(format!("the report of what could not be cleaned could not be kept ({e})"));
    }
    if errors.is_empty() {
        Ok(waits)
    } else {
        Err(io::Error::other(errors.join("; ")))
    }
}

/// Every other note that holds the block id of the message (a reply on another day quotes it with a link, a note
/// saved by hand has the message itself) loses the text the same way; the history is purged of them too.
fn scrub_other_notes(io: &mut dyn NoteIo, root: &Path, rel: &Path, event_id: &str, also: &mut Vec<String>, left: &mut Left) {
    scrub_notes_holding(io, root, rel, &anchor(event_id), &|t| super::follow::redact_keeping(t, event_id), also, left);
}

/// What a look into the file of a note found.
enum Seen {
    /// the file is not there, or its bytes cannot hold the block id
    Skip,
    /// it is text and holds the block id
    Holds,
    /// it may hold the message and cannot be read as text, or cannot be read at all
    Left(Reason),
}

/// The note `rel` of the vault `root`, which is not open in a tab, as far as the block id `key` goes: its bytes are read, so a note in a single-byte encoding is looked at as text, and one that
/// cannot be decoded is said only when its bytes may hold the id (also as UTF-16, with a byte order mark or without); one that cannot be read at all is said.
fn seen_in(root: &Path, rel: &Path, key: &str) -> Seen {
    let bytes = match crate::fsutil::read(root.join(rel)) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Seen::Skip,
        Err(_) => return Seen::Left(Reason::NotRead),
    };
    if !crate::vault::bytes_may_hold(&bytes, key) {
        return Seen::Skip;
    }
    match crate::vault::decode_note(bytes) {
        Ok((text, _)) if text.contains(key) => Seen::Holds,
        Ok(_) => Seen::Skip,
        Err(_) => Seen::Left(Reason::FileUndecodable),
    }
}

/// Every note but `rel` that holds the block id `anchor` is changed by `f` (the text of a note, the new text or None); the notes it changed are added to `also`. A note that cannot
/// be cleaned (it cannot be read or decoded and may hold the id, cannot be written in its encoding, was saved by another program again and again) is added to `left` and is not
/// queued, a folder that cannot be listed too.
pub(super) fn scrub_notes_holding(io: &mut dyn NoteIo, root: &Path, rel: &Path, anchor: &str, f: &dyn Fn(&str) -> Option<String>, also: &mut Vec<String>, left: &mut Left) {
    let key = format!("^{anchor}");
    let (mut notes, mut unlisted) = (vec![], vec![]);
    holding::notes_of_vault(root, &mut notes, &mut unlisted);
    for dir in &unlisted {
        leave(left, dir, Reason::FolderUnlisted);
    }
    for n in notes.iter().filter(|n| n.as_path() != rel) {
        match io.open_text(n) {
            Some(t) if !t.contains(&key) => continue,
            Some(_) => {}
            None => match seen_in(root, n, &key) {
                Seen::Skip => continue,
                Seen::Holds => {}
                Seen::Left(reason) => {
                    leave_open(left, n, reason);
                    continue;
                }
            },
        }
        // (a text that the reading fails on is not cleaned, and the note is named: DATA-034)
        let panicked = std::cell::Cell::new(false);
        match io.edit(n, &|_, text| caught(f, &panicked, text)) {
            Ok(_) if panicked.get() => leave_open(left, n, Reason::ReadFailed),
            Ok(_) => also.push(names::key(n)),
            Err(e) => {
                let read_failed = io.vault().read_failed(n);
                leave_open(left, n, why_left(root, n, &e, read_failed));
            }
        }
    }
}

fn remove_file(p: &Path) -> io::Result<()> {
    match std::fs::remove_file(p) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The largest drawing, base or text file that is read to see whether it names a file (a larger one is doubt).
const LIMIT: usize = 64 << 20;

/// What the search for a note that names a file found (SEC-033).
enum Link {
    /// something names the file, or links it: it stays, nothing to say
    Named,
    /// nothing readable names it, but something that cannot be read or listed may: it stays, and is named in the report
    Doubt,
    /// nothing names it
    No,
}

/// Does anything else in the vault name the file (SEC-033, #1375)? In doubt it does, and the file stays. Any note, also the note of the message itself (another
/// message may link it), counts when
/// - its text holds the file's path or its name, plain or percent-encoded (`](z_media/a%20b.png)`), anywhere, or
/// - one of its links, **resolved by the vault** from the note (`![[photo.png]]`, a short name, `../z_media/photo.png`, a Markdown link), is the file.
///
/// A note is read as text the way `vault::decode_note` reads it (a single-byte encoding too, CHAT-578), so a note in Latin-1 that names the file keeps it and one that does not no longer
/// does. A drawing or a canvas (a board of cards on a canvas) counts when the vault's index of it resolves a link to the file, or its text holds the name. A base and
/// a text file count when their text holds the name (a text file in a single-byte encoding is read, one that cannot be decoded names the file when its bytes hold the name). **In doubt the file stays and is named** ([`Link::Doubt`]): a note that cannot be read as text or at all and whose bytes do not
/// hold the name, a drawing, base or text file that cannot be read or is above the limit, a folder that cannot be listed.
///
/// A diagram of an add-on's file format counts when its last index has a link to the file or its raw file holds the name, behind entities or percent signs too; one that cannot be read
/// here (packed) is doubt ([`diagram_names`], #1892).
///
/// What is open counts as it stands in the window too, saved or not (#1889, [`NoteIo::open_files`]); an unsaved file that cannot be told is doubt.
fn linked_elsewhere(io: &dyn NoteIo, root: &Path, file: &Path) -> Link {
    let plain = crate::vault::rel_to_string(file);
    let encoded = plain.replace(' ', "%20");
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name_encoded = name.replace(' ', "%20");
    let names = |t: &str| t.contains(&plain) || t.contains(&encoded) || (!name.is_empty() && (t.contains(&name) || t.contains(&name_encoded)));
    // (a note that cannot be decoded still names the file when its bytes hold the name, as UTF-8 or as UTF-16, with a mark or without)
    let raw_names = |b: &[u8]| [&plain, &encoded, &name, &name_encoded].iter().any(|n| !n.is_empty() && crate::vault::bytes_may_hold(b, n));
    let v = io.vault();
    let (mut notes, mut unlisted) = (vec![], vec![]);
    holding::notes_of_vault(root, &mut notes, &mut unlisted);
    // (the text is the open buffer's, or the file's: the note of the message was changed a moment ago)
    let resolves = |n: &Path, t: &str| {
        crate::markdown::find_links(t).iter().any(|l| {
            let decoded = l.target.replace("%20", " ");
            [l.target.as_str(), decoded.as_str()].iter().any(|target| v.resolve(target, Some(n)).as_deref() == Some(file))
        })
    };
    // (does the text name the file? `None`: the reading of Shale failed on it, which is doubt: DATA-034)
    let names_it = |n: &Path, t: &str| -> Option<bool> {
        if names(t) {
            return Some(true);
        }
        crate::vault::guarded(t, || resolves(n, t)).ok()
    };
    let mut doubt = !unlisted.is_empty();
    for n in &notes {
        if let Some(t) = io.open_text(n) {
            match names_it(n, t) {
                Some(true) => return Link::Named,
                Some(false) => {}
                None => doubt = true,
            }
            continue;
        }
        match crate::fsutil::read(root.join(n)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => doubt = true,
            Ok(bytes) => match crate::vault::decode_note(bytes.clone()) {
                Ok((t, _)) => match names_it(n, &t) {
                    Some(true) => return Link::Named,
                    Some(false) => {}
                    None => doubt = true,
                },
                Err(_) if raw_names(&bytes) => return Link::Named,
                Err(_) => doubt = true,
            },
        }
    }
    // what is open in the window and may not be saved yet (#1889): a drawing, a text file, a note whose file is gone; what cannot be told is doubt
    // (the Excalidraw plugin's drawing is a `.md` file, so its file was read above; its window was not)
    for (f, text) in io.open_files().into_iter().filter(|(f, _)| !notes.contains(f) || io.open_text(f).is_none()) {
        match text.and_then(|t| names_it(&f, &t)) {
            Some(true) => return Link::Named,
            Some(false) => {}
            None => doubt = true,
        }
    }
    use crate::vault::FileKind;
    let (mut others, mut unlisted) = (vec![], vec![]);
    others_below(v, root, Path::new(""), &mut others, &mut unlisted);
    doubt |= !unlisted.is_empty();
    // (the file itself may be a diagram or a text file: what it holds is no reason to keep it)
    for f in others.iter().filter(|f| f.as_path() != file) {
        if v.is_candidate(f) {
            match diagram_names(v, root, f, file, &names, &raw_names) {
                raw_diagram::Seen::Named => return Link::Named,
                raw_diagram::Seen::Unreadable => doubt = true,
                raw_diagram::Seen::No => {}
            }
            continue;
        }
        let drawing = crate::vault::kind_of(f) == FileKind::Drawing;
        if drawing && v.outgoing(f).iter().any(|(_, _, r)| r.as_deref() == Some(file)) {
            return Link::Named;
        }
        match crate::fsutil::read_small_to_string(root.join(f), LIMIT) {
            Some(t) if names(&t) => return Link::Named,
            Some(_) => {}
            // not UTF-8 (a text file in a single-byte encoding), or not readable, or above the limit: its bytes are looked at; what cannot be read or told is doubt (CHAT-578)
            None => match crate::fsutil::read_small(root.join(f), LIMIT) {
                None => doubt = true,
                Some(bytes) => match crate::vault::decode_note(bytes.clone()) {
                    Ok((t, _)) if names(&t) => return Link::Named,
                    Ok(_) => {}
                    Err(_) if raw_names(&bytes) => return Link::Named,
                    Err(_) => doubt = true,
                },
            },
        }
    }
    if doubt {
        Link::Doubt
    } else {
        Link::No
    }
}

/// What the diagram `f` of an add-on's file format says about `file` (#1892): a link of its last index, or its name in the raw file. The add-on is not asked, so this holds with an add-on
/// that is off too; a file that cannot be read here (packed, a picture, above the limit) is doubt.
fn diagram_names(v: &crate::vault::Vault, root: &Path, f: &Path, file: &Path, names: &dyn Fn(&str) -> bool, raw_names: &dyn Fn(&[u8]) -> bool) -> raw_diagram::Seen {
    if v.diagram_links_to(f, file) {
        return raw_diagram::Seen::Named;
    }
    // (a link finds a file whatever the case and the Unicode form of its name: a diagram that was never indexed is looked at the same way)
    let key = file.file_name().map(|n| crate::vault::name_key(&n.to_string_lossy())).unwrap_or_default();
    let any_form = |t: &str| names(t) || (!key.is_empty() && crate::vault::name_key(t).contains(&key));
    crate::fsutil::read_small(root.join(f), LIMIT).map_or(raw_diagram::Seen::Unreadable, |bytes| raw_diagram::look(bytes, &any_form, raw_names))
}

/// The drawings, canvases, bases, text files and diagrams of the add-ons' formats below `dir` (not the hidden ones, no link followed), as paths below `rel`: what can name a file besides a note. A folder that cannot be listed is added to `unlisted`.
fn others_below(v: &crate::vault::Vault, dir: &Path, rel: &Path, out: &mut Vec<PathBuf>, unlisted: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(_) => return unlisted.push(rel.to_path_buf()),
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if name.starts_with('.') || kind.is_symlink() {
            continue;
        }
        // (the name as the file system has it, not the text that a person reads: a name that is not UTF-8 is a file that exists)
        let child = rel.join(e.file_name());
        if kind.is_dir() {
            others_below(v, &e.path(), &child, out, unlisted);
        } else if v.is_candidate(&child) || matches!(crate::vault::kind_of(&child), crate::vault::FileKind::Drawing | crate::vault::FileKind::Base | crate::vault::FileKind::Text) {
            out.push(child);
        }
    }
}

/// The copies of the note and of the files in `.trash/<day>/` (also those the trash numbered): the note loses the text
/// where it is, the files go. Their paths are added to what the history is purged of.
fn scrub_trash(tree: &crate::git::TreeGuard, root: &Path, rel: &Path, event_id: &str, files: &mut Vec<String>, also: &mut Vec<String>, left: &mut Left) -> io::Result<()> {
    scrub_trash_with(tree, root, (rel, &anchor(event_id)), &|t| super::follow::redact_text(t, event_id), files, also, left)
}

/// What [`clean_copy`] did with a copy.
enum CopyState {
    /// nothing to change
    Clean,
    /// the cleaned text was written
    Cleaned,
    /// it holds the message and cannot be cleaned: the file is as it was
    Left(Reason),
}

/// The copy `rel` (vault-relative) of a note, cleaned by `f` and written back in its own encoding by the checked writer (`vault::replace_file_bytes`: a copy that another program
/// saved meanwhile is read again, at most `NOTE_TRIES` times, never overwritten). A copy that cannot be decoded is `Left` when its bytes may hold the block id `key`.
fn clean_copy(tree: &TreeGuard, root: &Path, rel: &Path, key: &str, f: &dyn Fn(&str) -> Option<String>, failed: &crate::vault::FailedTexts, todo: &mut Vec<PathBuf>) -> io::Result<CopyState> {
    for _ in 0..crate::vault::NOTE_TRIES {
        let bytes = match crate::fsutil::read(root.join(rel)) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(CopyState::Clean),
            Err(_) => return Ok(CopyState::Left(Reason::NotRead)),
        };
        let (text, form) = match crate::vault::decode_note(bytes.clone()) {
            Ok(read) => read,
            Err(_) if crate::vault::bytes_may_hold(&bytes, key) => return Ok(CopyState::Left(Reason::FileUndecodable)),
            Err(_) => return Ok(CopyState::Clean),
        };
        let panicked = std::cell::Cell::new(false);
        let Some(new) = caught(f, &panicked, &text) else { return Ok(if panicked.get() { CopyState::Left(Reason::ReadFailed) } else { CopyState::Clean }) };
        // a text that Shale's own reading failed on is not written by a writer that has no `Vault` (DATA-034: the vault shares the stamps of such texts)
        if failed.holds(&text) {
            return Ok(CopyState::Left(Reason::ReadFailed));
        }
        // (the copy keeps its byte order mark or encoding, #1479; a text that its encoding cannot hold leaves it byte for byte)
        let Ok(new_bytes) = crate::vault::encode_note(&new, form) else { return Ok(CopyState::Left(Reason::FileUnencodable)) };
        match crate::vault::replace_file_bytes(tree, root, rel, &bytes, &new_bytes) {
            Ok(crate::vault::BytesWrite::Written) => return Ok(CopyState::Cleaned),
            // (a third version that the replace kept as a conflict copy may hold the deleted text as well: it is cleaned too, #1433)
            Ok(crate::vault::BytesWrite::Changed { copy }) => todo.extend(copy),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(CopyState::Clean),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(format!("“{}” was changed by another program again and again while the deleted text was taken out; it may still be in it", rel.display())))
}

/// [`scrub_trash`] for any change `f` of the text of a note's copy; `anchor` is the block id of the message. What cannot be cleaned or looked through is added to `left`; the error is the
/// first copy that could not be written or file that could not be removed (the answer to a question tries again, CHAT-578).
pub(super) fn scrub_trash_with(tree: &crate::git::TreeGuard, root: &Path, (rel, anchor): (&Path, &str), f: &dyn Fn(&str) -> Option<String>, files: &mut Vec<String>, also: &mut Vec<String>, left: &mut Left) -> io::Result<()> {
    // nothing is read or removed through a link: not the trash, not a day, not a folder of a copy (SEC-032, SEC-047)
    let Some(trash) = purge::confined(root, Path::new(crate::vault::TRASH_DIR)) else { return Ok(()) };
    let days = match std::fs::read_dir(&trash) {
        Ok(days) => days,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(_) => {
            leave(left, Path::new(crate::vault::TRASH_DIR), Reason::FolderUnlisted);
            return Ok(());
        }
    };
    let key = format!("^{anchor}");
    let mut failure = None;
    let mut trashed_files = vec![];
    for day in days {
        let Ok(day) = day else {
            leave(left, Path::new(crate::vault::TRASH_DIR), Reason::FolderUnlisted);
            continue;
        };
        if !day.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let day_rel = Path::new(crate::vault::TRASH_DIR).join(day.file_name());
        if purge::confined(root, &day_rel).is_none() {
            continue;
        }
        let in_day = |copy: &Path| day_rel.join(copy.strip_prefix(day.path()).unwrap_or(copy));
        let mut unlisted = vec![];
        for copy in variants(root, &day.path(), rel, &mut unlisted) {
            // a conflict copy that a replace of a copy made holds the deleted text as well: it is scrubbed too, and listed (#1433)
            let mut todo = vec![in_day(&copy)];
            while let Some(copy_rel) = todo.pop() {
                match clean_copy(tree, root, &copy_rel, &key, f, &left.failed, &mut todo) {
                    Ok(CopyState::Cleaned) => also.push(names::key(&copy_rel)),
                    Ok(CopyState::Clean) => {}
                    Ok(CopyState::Left(reason)) => leave(left, &copy_rel, reason),
                    Err(e) => {
                        // (a copy that was saved again and again, or could not be written, may hold the text in the history: it is listed all the same)
                        leave(left, &copy_rel, why_left(root, &copy_rel, &e, false));
                        also.push(names::key(&copy_rel));
                        failure.get_or_insert(e);
                    }
                }
            }
        }
        for file in files.iter().filter_map(|f| names::path_of_key(f)) {
            for copy in variants(root, &day.path(), &file, &mut unlisted) {
                if let Err(e) = remove_file(&copy) {
                    leave(left, &in_day(&copy), Reason::NotChanged);
                    failure.get_or_insert(e);
                }
                trashed_files.push(names::key(&in_day(&copy)));
            }
        }
        for dir in unlisted {
            leave(left, dir.strip_prefix(root).unwrap_or(&dir), Reason::FolderUnlisted);
        }
    }
    files.extend(trashed_files);
    failure.map_or(Ok(()), Err)
}

/// The file `rel` below `base` (in the vault `root`) and the copies the trash numbered (`name (2).md`) and its conflict copies (`name (conflict …).md`); none when a folder
/// of the way is a link, and never a link as a file. A folder that cannot be listed (not one that is missing) is added to `unlisted`.
fn variants(root: &Path, base: &Path, rel: &Path, unlisted: &mut Vec<PathBuf>) -> Vec<PathBuf> {
    let (Some(parent), Some(name)) = (rel.parent(), rel.file_name()) else { return vec![] };
    // the names are compared as bytes: a name that is not UTF-8 is a name of its own, and two that differ only in the invalid byte are two (#1483)
    let name_b = name.as_encoded_bytes();
    let (stem, ext) = match name_b.iter().rposition(|b| *b == b'.') {
        Some(i) => (&name_b[..i], &name_b[i..]),
        None => (name_b, &name_b[..0]),
    };
    let dir = base.join(parent);
    match dir.strip_prefix(root) {
        Ok(dir_rel) if purge::confined(root, dir_rel).is_some() => {}
        _ => return vec![],
    }
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return vec![],
        Err(_) => {
            unlisted.push(dir);
            return vec![];
        }
    };
    let entries: Vec<_> = entries
        .filter_map(|e| {
            if e.is_err() {
                unlisted.push(dir.clone());
            }
            e.ok()
        })
        .collect();
    let name_text = name.to_string_lossy().into_owned();
    let mut out: Vec<PathBuf> = entries
        .into_iter()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| {
            let n = e.file_name();
            // the note, the copies the trash numbered, and the copies of the sync and of the rule of OWN-019 (`Name (conflict …).md`): a copy holds the text too
            n.as_encoded_bytes() == name_b || numbered_copy(n.as_encoded_bytes(), stem, ext) || crate::conflict::original_of(&n.to_string_lossy()).is_some_and(|(_, base)| base == name_text)
        })
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

/// Is `n` the name `stem (k)ext` of a copy that the trash numbered (`k` digits)?
fn numbered_copy(n: &[u8], stem: &[u8], ext: &[u8]) -> bool {
    let Some(rest) = n.strip_prefix(stem).and_then(|r| r.strip_prefix(b" (")) else { return false };
    let Some(k) = rest.strip_suffix(ext).and_then(|r| r.strip_suffix(b")")) else { return false };
    !k.is_empty() && k.iter().all(u8::is_ascii_digit)
}

/// The texts of a block that someone may have copied: its paragraphs without the links and the quotes, and the whole
/// text.
fn texts_of(body: &str) -> Vec<String> {
    let paras: Vec<String> = body
        .split("\n\n")
        .map(|p| p.trim().trim_end_matches("*(edited)*").trim().to_string())
        .filter(|p| p.chars().count() >= 3 && !p.starts_with("![[") && !p.starts_with("[[") && !p.starts_with('>') && !p.starts_with("_Attachment") && !p.starts_with("Reactions: "))
        .collect();
    let mut out = vec![];
    if paras.len() > 1 {
        out.push(paras.join("\n\n"));
    }
    out.extend(paras);
    out
}

#[cfg(test)]
mod tests {
    use super::super::auto::{sync_room, Room};
    use super::super::save::tests::{consenting, demo_events, vault};
    use super::*;
    use crate::chat::fake::DEV;

    // spec: CHAT-445
    #[test]
    fn the_texts_of_a_block_are_its_paragraphs_without_links_quotes_and_marks() {
        let body = "> ↩ **Ben**: [[x#^m-1|plan]]\n\nThe password is hunter2 *(edited)*\n\nsecond paragraph\n\n![[z_media/a.png]]\n\nReactions: 👍 1";
        assert_eq!(texts_of(body), vec!["The password is hunter2\n\nsecond paragraph", "The password is hunter2", "second paragraph"]);
        assert!(texts_of("![[z_media/a.png]]").is_empty() && texts_of("ok").is_empty(), "nothing worth looking for");
    }

    // spec: DATA-026, CHAT-445
    #[test]
    fn data_026_a_copy_in_the_trash_keeps_its_byte_order_mark_when_a_text_is_scrubbed_out_of_it() {
        let d = test_dir::TestDir::new("chat-purge-mark");
        let dir = d.join(crate::vault::TRASH_DIR).join("2026-11-28").join("Chat");
        std::fs::create_dir_all(&dir).unwrap();
        let (marked, plain) = (dir.join("Day.md"), dir.join("Day (2).md"));
        std::fs::write(&marked, "\u{feff}---\ntype: chat-thread\n---\nsecret words\n").unwrap();
        std::fs::write(&plain, "---\ntype: chat-thread\n---\nsecret words\n").unwrap();
        let (mut files, mut also) = (vec![], vec![]);
        // the break: in `scrub_trash_with` read with `fsutil::read_to_string` and write `new.as_bytes()`: the mark is gone from the copy
        let f = |t: &str| {
            assert!(t.starts_with("---"), "the text has no mark: {t:?}");
            t.contains("secret").then(|| t.replace("secret", "..."))
        };
        scrub_trash_with(crate::git::TreeGuard::shared_test(), &d, (&Path::new("Chat").join("Day.md"), "m-1"), &f, &mut files, &mut also, &mut Left::default()).unwrap();
        assert_eq!(std::fs::read(&marked).unwrap(), "\u{feff}---\ntype: chat-thread\n---\n... words\n".as_bytes());
        assert_eq!(std::fs::read(&plain).unwrap(), b"---\ntype: chat-thread\n---\n... words\n", "a copy without a mark gets none");
        assert_eq!(also.len(), 2);
    }

    /// A trash with one copy of `Day.md` holding a secret, and a picture of the same day.
    fn trash_with_secret(tag: &str) -> (test_dir::TestDir, PathBuf) {
        let d = test_dir::TestDir::new(tag);
        let dir = d.join(crate::vault::TRASH_DIR).join("2026-11-28").join("Chat");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Day.md"), "secret orig\n").unwrap();
        std::fs::write(dir.join("a.png"), "picture").unwrap();
        (d, dir)
    }

    fn scrub_secret(d: &Path, files: &mut Vec<String>, also: &mut Vec<String>) -> io::Result<()> {
        let f = |t: &str| t.contains("secret").then(|| t.replace("secret", "..."));
        scrub_trash_with(crate::git::TreeGuard::shared_test(), d, (&Path::new("Chat").join("Day.md"), "m-1"), &f, files, also, &mut Left::default())
    }

    // spec: DATA-032, CHAT-445
    #[test]
    fn data_032_a_copy_in_the_trash_that_another_program_saves_meanwhile_is_scrubbed_in_its_new_version_too() {
        use crate::vault::race_tests::{hidden_in, saves, their_moments};
        for plain in [false, true] {
            let (d, dir) = trash_with_secret(&format!("chat-purge-race-{plain}"));
            if !plain && !shale_fsio::exchange_supported(&dir) {
                continue;
            }
            // the break: in `scrub_copy` replace the `replace_file_bytes(...)` call by `crate::fsutil::write_atomic_in(root, copy, &bytes)?` (the unchecked write): their text is overwritten by our text of the first read
            let armed = their_moments(&dir.join("Day.md"), &[saves("secret theirs\n")], plain, 0);
            let (mut files, mut also) = (vec![], vec![]);
            scrub_secret(&d, &mut files, &mut also).unwrap();
            drop(armed);
            assert_eq!(std::fs::read_to_string(dir.join("Day.md")).unwrap(), "... theirs\n", "their text, scrubbed, plain {plain}");
            assert_eq!(also.len(), 1);
            assert!(hidden_in(&dir).is_empty());
        }
    }

    // spec: DATA-032, CHAT-445
    #[test]
    fn data_032_a_third_version_that_the_replace_kept_as_a_conflict_copy_is_scrubbed_and_listed_too() {
        use shale_fsio::fault::{self, Fault, Step};
        let (d, dir) = trash_with_secret("chat-purge-third");
        if !shale_fsio::exchange_supported(&dir) {
            return;
        }
        let day = dir.join("Day.md");
        let write = |text: &'static str| {
            let day = day.clone();
            Fault::Run(Box::new(move || std::fs::write(&day, text).unwrap()))
        };
        // the break: in `scrub_copy` do not extend `todo` with the conflict copy (`Changed { .. } => {}`): the copy still holds "secret third"
        let armed = fault::arm(Step::Exchange, 0, write("secret theirs\n"));
        fault::also(Step::Exchange, 1, write("secret third\n"));
        let (mut files, mut also) = (vec![], vec![]);
        scrub_secret(&d, &mut files, &mut also).unwrap();
        drop(armed);
        assert_eq!(std::fs::read_to_string(&day).unwrap(), "... theirs\n");
        let copies: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("Day (conflict ")).collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(std::fs::read_to_string(&copies[0]).unwrap(), "... third\n", "the conflict copy is scrubbed");
        assert_eq!(also.len(), 2, "both are listed for the history: {also:?}");
    }

    // spec: DATA-032, CHAT-445
    #[test]
    fn data_032_a_copy_that_is_saved_at_every_try_is_an_error_and_the_other_files_of_the_trash_are_still_done() {
        use crate::vault::race_tests::{saves, their_moments, Theirs};
        let (d, dir) = trash_with_secret("chat-purge-tries");
        if !shale_fsio::exchange_supported(&dir) {
            return;
        }
        let theirs: Vec<Theirs> = (0..crate::vault::NOTE_TRIES).map(|i| saves(&format!("secret saved {i}\n"))).collect();
        // the break: in `scrub_trash_with` return the error at once with `?` (the picture is not removed), or end `scrub_copy` with `Ok(true)` after the loop
        let armed = their_moments(&dir.join("Day.md"), &theirs, false, 0);
        let (mut files, mut also) = (vec!["Chat/a.png".to_string()], vec![]);
        let e = scrub_secret(&d, &mut files, &mut also).unwrap_err();
        drop(armed);
        assert!(e.to_string().contains("may still be in it"), "{e}");
        assert!(!dir.join("a.png").exists(), "the other files are still done");
        assert_eq!(also.len(), 1, "the copy is listed: its text may be in the history");
    }

    #[test]
    fn the_trash_numbers_copies_and_only_those_are_found() {
        let d = test_dir::TestDir::new("chat-purge-variants");
        let dir = d.join("2026-11-28").join("Chat");
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["Day.md", "Day (2).md", "Day (x).md", "Day 2.md", "Other.md"] {
            std::fs::write(dir.join(n), "x").unwrap();
        }
        let names: Vec<String> = variants(&d, &d.join("2026-11-28"), &Path::new("Chat").join("Day.md"), &mut vec![]).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, vec!["Day (2).md", "Day.md"]);
        assert!(variants(&d, &d.join("2026-11-28"), Path::new("Nowhere/Day.md"), &mut vec![]).is_empty());
    }

    // spec: OWN-016, OWN-019
    #[test]
    fn own_016_the_copies_of_a_note_in_the_trash_include_its_conflict_copies() {
        let d = test_dir::TestDir::new("chat-purge-variants-conflict");
        let dir = d.join("2026-11-28").join("Chat");
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["Day.md", "Day (conflict 2026-12-01 1015).md", "Day (conflict 2026-12-01 1015 2).md", "Day (sync-conflict).md", "Other (conflict 2026-12-01 1015).md", "Day (x).md"] {
            std::fs::write(dir.join(n), "x").unwrap();
        }
        let mut names: Vec<String> = variants(&d, &d.join("2026-11-28"), &Path::new("Chat").join("Day.md"), &mut vec![]).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["Day (conflict 2026-12-01 1015 2).md", "Day (conflict 2026-12-01 1015).md", "Day.md"]);
    }

    // spec: SEC-032, SEC-047, SEC-079
    #[test]
    fn sec_047_the_scrub_of_the_trash_does_not_follow_a_linked_folder_and_removes_nothing_outside() {
        let d = test_dir::TestDir::new("chat-purge-trash-link");
        let outside = test_dir::TestDir::new("chat-purge-trash-outside");
        std::fs::create_dir_all(d.join(".trash").join("2026-11-28")).unwrap();
        std::fs::write(outside.join("a.png"), "keep").unwrap();
        if !crate::test_links::link_dir(&outside, &d.join(".trash").join("2026-11-28").join("z_media")) {
            return;
        }
        let mut files = vec!["z_media/a.png".to_string()];
        let mut also = vec![];
        scrub_trash(crate::git::TreeGuard::shared_test(), &d, Path::new("Chat/Day.md"), "$e:x", &mut files, &mut also, &mut Left::default()).unwrap();
        assert!(outside.join("a.png").exists(), "the file behind the link is not removed");
        assert!(variants(&d, &d.join(".trash").join("2026-11-28"), Path::new("z_media/a.png"), &mut vec![]).is_empty());
    }

    // spec: CHAT-444, SEC-033
    #[test]
    fn only_the_attachment_line_of_the_archive_names_the_file_to_delete_and_a_file_named_elsewhere_stays() {
        let (mut v, _d) = vault("chat-purge-attachment-only");
        let root = v.root.clone();
        let theirs = crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &root, "theirs.png", b"the message's own file", (2026, 11, 20)).unwrap();
        let owners = crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &root, "owners.png", b"somebody else's file", (2026, 11, 20)).unwrap();
        let owners_linked = crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &root, "linked.png", b"linked from a note", (2026, 11, 20)).unwrap();
        std::fs::write(root.join("Mine.md"), format!("a [picture](<{}>)\n", crate::vault::rel_to_string(&owners_linked).replace(' ', "%20"))).unwrap();
        // an older block whose text has a link line of its own: the one the archive wrote last is the attachment
        let body = format!("![[{}]]\n\n![[{}]]", crate::vault::rel_to_string(&owners), crate::vault::rel_to_string(&theirs));
        let note = Path::new("Chat/Day.md");
        std::fs::create_dir_all(root.join("Chat")).unwrap();
        std::fs::write(root.join(note), "x\n").unwrap();
        after_deletion(&mut v, note, "$e:x", &body).unwrap();
        assert!(!root.join(&theirs).exists() && root.join(&owners).exists(), "only the attachment of the message goes");
        let linked = format!("![[{}]]", crate::vault::rel_to_string(&owners_linked));
        after_deletion(&mut v, note, "$f:x", &linked).unwrap();
        assert!(root.join(&owners_linked).exists(), "a Markdown link of another note keeps the file");
        // a line that climbs out of the folder names nothing
        let outside = root.parent().unwrap().join("outside-sec033.txt");
        std::fs::write(&outside, "x").unwrap();
        after_deletion(&mut v, note, "$g:x", "![[z_media/../../outside-sec033.txt]]").unwrap();
        assert!(outside.exists());
        let _ = std::fs::remove_file(outside);
    }

    // spec: CHAT-444, SEC-033
    #[test]
    fn chat_444_a_file_that_a_short_link_a_relative_link_a_canvas_or_a_drawing_uses_stays_when_its_message_is_deleted() {
        let (mut v, _d) = vault("chat-purge-1375");
        let root = v.root.clone();
        let note = Path::new("Chat/Day.md");
        std::fs::create_dir_all(root.join("Chat")).unwrap();
        std::fs::write(root.join(note), "x\n").unwrap();
        // (the file that links, what it says: `{rel}` is the file's path in the vault, `{name}` its name)
        let cases = [
            ("Short.md", "see ![[{name}]]\n"),
            ("z_media/2026/11/Beside.md", "![picture]({name})\n"),
            ("Board.canvas", "{\"nodes\": [{\"id\": \"1\", \"type\": \"file\", \"file\": \"{rel}\"}]}"),
            ("Sketch.excalidraw.md", "# Excalidraw Data\n![[{name}]]\n"),
            ("Old sketch.excalidraw", "{\"files\": {\"a\": {\"name\": \"{name}\"}}}"),
        ];
        // the line that undoes the fix: let `linked_elsewhere` look for the full path in the notes only, as it did
        for (i, (linking, text)) in cases.iter().enumerate() {
            let rel = crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &root, &format!("p{i}.png"), b"picture", (2026, 11, 20)).unwrap();
            let (rel_text, name) = (crate::vault::rel_to_string(&rel), rel.file_name().unwrap().to_string_lossy().into_owned());
            std::fs::write(root.join(linking), text.replace("{rel}", &rel_text).replace("{name}", &name)).unwrap();
            after_deletion(&mut v, note, &format!("$e{i}:x"), &format!("![[{rel_text}]]")).unwrap();
            assert!(root.join(&rel).exists(), "{linking} uses the file, so it stays");
        }
        // nothing uses this one: it goes
        let lone = crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &root, "lone.png", b"picture", (2026, 11, 20)).unwrap();
        after_deletion(&mut v, note, "$z:x", &format!("![[{}]]", crate::vault::rel_to_string(&lone))).unwrap();
        assert!(!root.join(&lone).exists());
    }

    // spec: SEC-033
    #[test]
    fn the_text_of_a_message_escapes_double_brackets_once() {
        assert_eq!(crate::remote_text::escape_links("a [[b]] \\[[c]]"), "a \\[[b]] \\[[c]]");
    }

    // spec: CHAT-444
    #[test]
    fn a_block_is_read_before_it_is_deleted_and_a_deleted_one_is_not_read_again() {
        let events = demo_events("Back from lunch", "Merged");
        let (mut v, _d) = vault("chat-purge-block");
        let mut entry = consenting();
        entry.auto_archive.push(super::super::AutoRoom { room: DEV.into(), since: 0, attachments: None });
        let room = Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 };
        let note = sync_room(&mut v, &room, &events).unwrap()[0].path.clone();
        let body = block_of(&v, &note, &events[0].event_id).unwrap();
        assert!(body.contains("Back from lunch"), "{body}");
        assert!(block_of(&v, &note, "$nobody:x").is_none() && block_of(&v, Path::new("No.md"), &events[0].event_id).is_none());
        super::super::follow::redact_block(&mut v, &note, &events[0].event_id).unwrap();
        assert!(block_of(&v, &note, &events[0].event_id).is_none());
    }
    // spec: CHAT-534, CHAT-438, CHAT-444, CHAT-513, CHAT-538
    #[test]
    fn chat_534_an_own_deletion_purges_only_when_the_sync_brings_the_redaction() {
        use super::super::follow::{Acct, Follow};
        use crate::chat::state::testing::state_with;
        use crate::chat::{ChatCommand, ChatRef, ChatUpdate, Content};
        use std::time::Instant;
        let events = demo_events("Back from lunch", "Merged");
        let (mut v, _d) = vault("chat-534-purge");
        let mut entry = consenting();
        entry.auto_archive.push(super::super::AutoRoom { room: DEV.into(), since: 0, attachments: None });
        let room = Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 };
        let note = sync_room(&mut v, &room, &events).unwrap()[0].path.clone();
        let before = std::fs::read_to_string(v.root.join(&note)).unwrap();
        let victim = events[0].clone();
        // the window of the account that archives it deletes the message: only the command leaves
        let (mut st, script) = state_with("ada");
        st.accounts[0].entry = entry.clone();
        let chat = ChatRef { account: entry.id.clone(), room: DEV.into() };
        st.delete_message(&chat, &victim.event_id, Some("oops".into()));
        assert_eq!(script.commands(), vec![ChatCommand::Delete { room: DEV.into(), item: victim.event_id.clone(), reason: Some("oops".into()) }]);
        // nothing is purged by the click: the note is as it was, nothing is queued, the archive has nothing to look at
        assert_eq!(std::fs::read_to_string(v.root.join(&note)).unwrap(), before);
        assert!(crate::git::purge::pending(&NoteIo::purge_store(&v).unwrap()).is_empty() && !st.archive.follow.busy());
        // a refusal (the sync brings no redaction) leaves the archive alone too
        script.push(ChatUpdate::DeleteFailed { room: DEV.into(), item: victim.event_id.clone(), why: "no right".into() });
        st.poll();
        assert!(!st.archive.follow.busy() && std::fs::read_to_string(v.root.join(&note)).unwrap() == before);
        // the sync brings the redaction: the archive is told, asks for the event, and what it gets is deleted and purged
        script.push(ChatUpdate::ArchiveTouched { room: DEV.into(), events: vec![victim.event_id.clone()] });
        st.poll();
        assert!(st.archive.follow.busy(), "the redaction of the sync is what the archive follows");
        let mut follow = Follow::default();
        follow.touched(&entry.id, DEV, vec![victim.event_id.clone()]);
        let plan = follow.plan(&v, &[Acct { entry: &entry, ready: true }], Instant::now());
        assert!(plan.iter().any(|(_, c)| matches!(c, ChatCommand::ArchiveRefresh { events, .. } if events.contains(&victim.event_id))), "{plan:?}");
        let mut gone = victim.clone();
        gone.content = Content::Redacted;
        super::super::follow::apply(&mut v, &entry, &[gone]).unwrap();
        let after = std::fs::read_to_string(v.root.join(&note)).unwrap();
        assert!(after.contains("*Message deleted*") && !after.contains("Back from lunch") && after.contains("Merged"), "{after}");
        assert_eq!(crate::git::purge::pending(&NoteIo::purge_store(&v).unwrap()).len(), 1, "queued for the history (CHAT-446)");
    }
}
