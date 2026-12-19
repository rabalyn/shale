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

use super::render::{self, anchor};
use super::{transcript, NoteIo};
use crate::git::holding;
use crate::git::purge::{self, Redaction};
use std::io;
use std::path::{Path, PathBuf};

/// The block of an event as the note has it now (its text and links, without the block id), before it is deleted.
pub fn block_of(io: &dyn NoteIo, rel: &Path, event_id: &str) -> Option<String> {
    let text = match io.open_text(rel) {
        Some(t) => t.to_string(),
        None => crate::vault::read_note_file(&io.vault().root.join(rel)).ok()?.0,
    };
    let id = anchor(event_id);
    transcript::parse(&text).msgs.into_iter().find(|m| m.anchor == id).map(|m| m.body).filter(|b| b != render::DELETED)
}

/// Remove what Shale kept of the text of a deleted message. A step that fails does not stop the others; the first
/// failure is returned at the end (the deletion is queued for the history in any case).
pub fn after_deletion(io: &mut dyn NoteIo, rel: &Path, event_id: &str, old_body: &str) -> io::Result<()> {
    let root = io.vault().root.clone();
    let mut failure: Option<io::Error> = None;
    let mut note = |r: io::Result<()>| {
        if let Err(e) = r {
            failure.get_or_insert(e);
        }
    };
    let mut files: Vec<String> = vec![];
    // only the file the archive saved for this message: its own line, never a link the sender's text holds (SEC-033)
    let media = crate::media::MediaFolder::load(&root);
    for f in render::saved_attachment_line(old_body, &media).iter().filter_map(|l| render::saved_link(l, &media)) {
        // `saved_link` checked the shape (plain names, the media folder or a files folder of the chat data, SEC-033); `confined` that no link is followed (SEC-032)
        let Some(abs) = purge::confined(&root, &f) else { continue };
        if !linked_elsewhere(io, &root, &f) {
            note(remove_file(&abs));
            files.push(crate::vault::rel_to_string(&f));
        }
    }
    let mut also: Vec<String> = vec![];
    note(scrub_other_notes(io, &root, rel, event_id, &mut also));
    note(scrub_trash(&root, rel, event_id, &mut files, &mut also));
    io.forget_undo(rel);
    io.forget_text(&texts_of(old_body));
    let queued = io.purge_store().and_then(|dir| purge::queue(&dir, Redaction { note: crate::vault::rel_to_string(rel), event_id: event_id.to_string(), also, files, blocks_of: None, blocks: vec![], answered: 0 }));
    note(queued);
    failure.map_or(Ok(()), Err)
}

/// Every other note that holds the block id of the message (a reply on another day quotes it with a link, a note
/// saved by hand has the message itself) loses the text the same way; the history is purged of them too.
fn scrub_other_notes(io: &mut dyn NoteIo, root: &Path, rel: &Path, event_id: &str, also: &mut Vec<String>) -> io::Result<()> {
    scrub_notes_holding(io, root, rel, &anchor(event_id), &|t| super::follow::redact_keeping(t, event_id), also)
}

/// Every note but `rel` that holds the block id `anchor` is changed by `f` (the text of a note, the new text or None); the notes it changed are added to `also`.
pub(super) fn scrub_notes_holding(io: &mut dyn NoteIo, root: &Path, rel: &Path, anchor: &str, f: &dyn Fn(&str) -> Option<String>, also: &mut Vec<String>) -> io::Result<()> {
    let key = format!("^{anchor}");
    let mut notes = vec![];
    holding::notes_below(root, Path::new(""), &mut notes);
    let mut failure = None;
    for n in notes.iter().filter(|n| n.as_path() != rel) {
        let text = io.open_text(n).map(String::from).or_else(|| crate::fsutil::read_to_string(root.join(n)).ok());
        if !text.is_some_and(|t| t.contains(&key)) {
            continue;
        }
        if let Err(e) = io.edit(n, f) {
            failure.get_or_insert(e);
        }
        also.push(crate::vault::rel_to_string(n));
    }
    failure.map_or(Ok(()), Err)
}

fn remove_file(p: &Path) -> io::Result<()> {
    match std::fs::remove_file(p) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Does anything else in the vault name the file (SEC-033, #1375)? In doubt it does, and the file stays. Any note, also the note of the message itself (another
/// message may link it), counts when
/// - its text holds the file's path or its name, plain or percent-encoded (`](z_media/a%20b.png)`), anywhere, or
/// - one of its links, **resolved by the vault** from the note (`![[photo.png]]`, a short name, `../z_media/photo.png`, a Markdown link), is the file.
///
/// A drawing or a canvas (a board of cards on a canvas) counts when the vault's index of it resolves a link to the file, or its text holds the name. A base and
/// a text file count when their text holds the name. A note or a drawing that cannot be read counts as naming it.
fn linked_elsewhere(io: &dyn NoteIo, root: &Path, file: &Path) -> bool {
    let plain = crate::vault::rel_to_string(file);
    let encoded = plain.replace(' ', "%20");
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name_encoded = name.replace(' ', "%20");
    let names = |t: &str| t.contains(&plain) || t.contains(&encoded) || (!name.is_empty() && (t.contains(&name) || t.contains(&name_encoded)));
    let v = io.vault();
    let mut notes = vec![];
    holding::notes_below(root, Path::new(""), &mut notes);
    // (the text is the open buffer's, or the file's: the note of the message was changed a moment ago)
    let resolves = |n: &Path, t: &str| {
        crate::markdown::find_links(t).iter().any(|l| {
            let decoded = l.target.replace("%20", " ");
            [l.target.as_str(), decoded.as_str()].iter().any(|target| v.resolve(target, Some(n)).as_deref() == Some(file))
        })
    };
    let in_notes = notes.iter().any(|n| match io.open_text(n).map(String::from).or_else(|| crate::fsutil::read_to_string(root.join(n)).ok()) {
        Some(t) => names(&t) || resolves(n, &t),
        None => true,
    });
    if in_notes {
        return true;
    }
    use crate::vault::FileKind;
    let mut others = vec![];
    others_below(root, Path::new(""), &mut others);
    others.iter().any(|f| {
        let drawing = crate::vault::kind_of(f) == FileKind::Drawing;
        (drawing && v.outgoing(f).iter().any(|(_, _, r)| r.as_deref() == Some(file))) || crate::fsutil::read_small_to_string(root.join(f), 64 << 20).map_or(drawing, |t| names(&t))
    })
}

/// The drawings, canvases, bases and text files below `dir` (not the hidden ones, no link followed), as paths below `rel`: what can name a file besides a note.
fn others_below(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if name.starts_with('.') || kind.is_symlink() {
            continue;
        }
        let child = rel.join(&name);
        if kind.is_dir() {
            others_below(&e.path(), &child, out);
        } else if matches!(crate::vault::kind_of(&child), crate::vault::FileKind::Drawing | crate::vault::FileKind::Base | crate::vault::FileKind::Text) {
            out.push(child);
        }
    }
}

/// The copies of the note and of the files in `.trash/<day>/` (also those the trash numbered): the note loses the text
/// where it is, the files go. Their paths are added to what the history is purged of.
fn scrub_trash(root: &Path, rel: &Path, event_id: &str, files: &mut Vec<String>, also: &mut Vec<String>) -> io::Result<()> {
    scrub_trash_with(root, rel, &|t| super::follow::redact_text(t, event_id), files, also)
}

/// [`scrub_trash`] for any change `f` of the text of a note's copy.
pub(super) fn scrub_trash_with(root: &Path, rel: &Path, f: &dyn Fn(&str) -> Option<String>, files: &mut Vec<String>, also: &mut Vec<String>) -> io::Result<()> {
    // nothing is read or removed through a link: not the trash, not a day, not a folder of a copy (SEC-032, SEC-047)
    let Some(trash) = purge::confined(root, Path::new(crate::vault::TRASH_DIR)) else { return Ok(()) };
    let Ok(days) = std::fs::read_dir(&trash) else { return Ok(()) };
    let mut failure = None;
    let mut trashed_files = vec![];
    for day in days.flatten().filter(|d| d.file_type().is_ok_and(|t| t.is_dir())) {
        let day_rel = Path::new(crate::vault::TRASH_DIR).join(day.file_name());
        if purge::confined(root, &day_rel).is_none() {
            continue;
        }
        let in_trash = |copy: &Path| crate::vault::rel_to_string(&day_rel.join(copy.strip_prefix(day.path()).unwrap_or(copy)));
        for copy in variants(root, &day.path(), rel) {
            // a conflict copy that a replace of a copy made holds the deleted text as well: it is scrubbed too, and listed (#1433)
            let mut todo = vec![copy];
            while let Some(copy) = todo.pop() {
                match scrub_copy(root, &copy, f, &mut todo) {
                    Ok(false) => {}
                    Ok(true) => also.push(in_trash(&copy)),
                    Err(e) => {
                        failure.get_or_insert(e);
                        also.push(in_trash(&copy));
                    }
                }
            }
        }
        for f in files.iter() {
            for copy in variants(root, &day.path(), Path::new(f)) {
                if let Err(e) = remove_file(&copy) {
                    failure.get_or_insert(e);
                }
                trashed_files.push(in_trash(&copy));
            }
        }
    }
    files.extend(trashed_files);
    failure.map_or(Ok(()), Err)
}

/// Take the text out of one copy of a note in the trash: `f` makes the new text from the text that was read (`None`: nothing to take out). The copy is replaced only if it
/// still holds the bytes that were read (`vault::replace_file_bytes`, #1433), in its own byte order mark or encoding (#1479); when another program saved it meanwhile its
/// version stays, the copy is read again and `f` is applied to the new text, at most `NOTE_TRIES` times in all, then it is an error that says the text may still be in it. A third
/// version that the replace kept as a conflict copy goes to `todo` (absolute). True: the copy was changed. A copy that cannot be read or is gone is left.
fn scrub_copy(root: &Path, copy: &Path, f: &dyn Fn(&str) -> Option<String>, todo: &mut Vec<PathBuf>) -> io::Result<bool> {
    let rel = copy.strip_prefix(root).map_err(|_| io::Error::other(format!("“{}” is not in the vault", copy.display())))?;
    for _ in 0..crate::vault::NOTE_TRIES {
        let Ok(read) = crate::vault::read_note_bytes(copy) else { return Ok(false) };
        let Some(new) = f(&read.text) else { return Ok(false) };
        let bytes = crate::vault::encode_note(&new, read.form)?;
        match crate::vault::replace_file_bytes(root, rel, &read.bytes, &bytes) {
            Ok(crate::vault::BytesWrite::Written) => return Ok(true),
            Ok(crate::vault::BytesWrite::Changed { copy: made }) => todo.extend(made.map(|m| root.join(m))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(format!("“{}” was changed by another program again and again while the deleted text was taken out; it may still be in it", copy.display())))
}

/// The file `rel` below `base` (in the vault `root`) and the copies the trash numbered (`name (2).md`) and its conflict copies (`name (conflict …).md`); none when a folder
/// of the way is a link, and never a link as a file.
fn variants(root: &Path, base: &Path, rel: &Path) -> Vec<PathBuf> {
    let (Some(parent), Some(name)) = (rel.parent(), rel.file_name().map(|n| n.to_string_lossy().into_owned())) else { return vec![] };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.clone(), String::new()),
    };
    let dir = base.join(parent);
    match dir.strip_prefix(root) {
        Ok(dir_rel) if purge::confined(root, dir_rel).is_some() => {}
        _ => return vec![],
    }
    let Ok(entries) = std::fs::read_dir(&dir) else { return vec![] };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            // the note, the copies the trash numbered, and the copies of the sync and of the rule of OWN-019 (`Name (conflict …).md`): a copy holds the text too
            n == name
                || n.strip_prefix(&format!("{stem} (")).and_then(|r| r.strip_suffix(&format!("){ext}"))).is_some_and(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()))
                || crate::conflict::original_of(&n).is_some_and(|(_, base)| base == name)
        })
        .map(|e| e.path())
        .collect();
    out.sort();
    out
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
        scrub_trash_with(&d, &Path::new("Chat").join("Day.md"), &f, &mut files, &mut also).unwrap();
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
        scrub_trash_with(d, &Path::new("Chat").join("Day.md"), &f, files, also)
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
        let names: Vec<String> = variants(&d, &d.join("2026-11-28"), &Path::new("Chat").join("Day.md")).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, vec!["Day (2).md", "Day.md"]);
        assert!(variants(&d, &d.join("2026-11-28"), Path::new("Nowhere/Day.md")).is_empty());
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
        let mut names: Vec<String> = variants(&d, &d.join("2026-11-28"), &Path::new("Chat").join("Day.md")).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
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
        scrub_trash(&d, Path::new("Chat/Day.md"), "$e:x", &mut files, &mut also).unwrap();
        assert!(outside.join("a.png").exists(), "the file behind the link is not removed");
        assert!(variants(&d, &d.join(".trash").join("2026-11-28"), Path::new("z_media/a.png")).is_empty());
    }

    // spec: CHAT-444, SEC-033
    #[test]
    fn only_the_attachment_line_of_the_archive_names_the_file_to_delete_and_a_file_named_elsewhere_stays() {
        let (mut v, _d) = vault("chat-purge-attachment-only");
        let root = v.root.clone();
        let theirs = crate::media::save_bytes(&root, "theirs.png", b"the message's own file", (2026, 11, 20)).unwrap();
        let owners = crate::media::save_bytes(&root, "owners.png", b"somebody else's file", (2026, 11, 20)).unwrap();
        let owners_linked = crate::media::save_bytes(&root, "linked.png", b"linked from a note", (2026, 11, 20)).unwrap();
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
            let rel = crate::media::save_bytes(&root, &format!("p{i}.png"), b"picture", (2026, 11, 20)).unwrap();
            let (rel_text, name) = (crate::vault::rel_to_string(&rel), rel.file_name().unwrap().to_string_lossy().into_owned());
            std::fs::write(root.join(linking), text.replace("{rel}", &rel_text).replace("{name}", &name)).unwrap();
            after_deletion(&mut v, note, &format!("$e{i}:x"), &format!("![[{rel_text}]]")).unwrap();
            assert!(root.join(&rel).exists(), "{linking} uses the file, so it stays");
        }
        // nothing uses this one: it goes
        let lone = crate::media::save_bytes(&root, "lone.png", b"picture", (2026, 11, 20)).unwrap();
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
