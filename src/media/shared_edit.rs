//! A file that more than one note links to is not changed or deleted without asking (VAULT-063 to
//! VAULT-066, ADR-0063 §5, #999). Everything that decides is pure and tested here: who links a file,
//! whether to ask, where "Make a copy for this note" saves, and what a batch remembers. The dialog
//! ([`show`]) only draws a [`Question`] and returns the person's [`Reply`]; `app/shared_edit.rs`
//! holds the state, writes after the answer and rewrites the one note's link.
//!
//! The question is for what Shale writes itself. A change another program makes to the file
//! cannot be asked about (the hash index sees it afterwards).

use crate::addons::layout;
use crate::dialog::Dialog;
use crate::media::folder::MediaFolder;
use crate::vault::rel_to_string;
use crate::vault_cache::Mentions;
use eframe::egui::Context;
use std::path::{Path, PathBuf};

/// The notes (and drawings) that link to a file, sorted as the backlinks are (VAULT-063).
pub fn linkers_of(backlinks: &Mentions) -> Vec<PathBuf> {
    backlinks.iter().map(|(p, _)| p.clone()).collect()
}

/// Whether an edit of the file must ask first: more than one note links to it (VAULT-063).
pub fn edit_needs_question(linkers: &[PathBuf]) -> bool {
    linkers.len() > 1
}

/// Whether the deletion of the file must ask first: any other note links to it (VAULT-065).
/// A note (`.md`) is not a file of this question: only attachments and media are.
pub fn delete_needs_question(file: &Path, linkers: &[PathBuf]) -> bool {
    !linkers.is_empty() && !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))
}

/// The linkers that are Markdown notes (not drawings), the ones whose link "Make a copy" can rewrite (VAULT-064).
pub fn copyable_for(linkers: &[PathBuf]) -> Vec<PathBuf> {
    linkers.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) && !crate::drawing::excalidraw_md::is_drawing_path(p)).cloned().collect()
}

/// The note a copy is made for when the edit was opened from one of its linkers: the one the person
/// came from (`from`), when it links the file; None when it is unknown (the dialog then lets the
/// person pick the note).
pub fn context_note(linkers: &[PathBuf], from: Option<&Path>) -> Option<PathBuf> {
    let from = from?;
    copyable_for(linkers).into_iter().find(|p| p == from)
}

/// The two answers of the question, and Cancel (VAULT-063).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// "Change it for all these notes": the file is changed in place.
    All,
    /// "Make a copy for this note": the edit goes into a new file and only this note's link follows (VAULT-064).
    Copy(PathBuf),
    Cancel,
}

/// What is asked: a file, the notes that link to it, and the person's tick of "the same for the rest of this batch".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub file: PathBuf,
    pub linkers: Vec<PathBuf>,
    /// The note a copy is for, when known ([`context_note`]).
    pub context: Option<PathBuf>,
    /// Asked within a batch edit: the dialog offers "the same for the rest of this batch" (VAULT-066).
    pub in_batch: bool,
    /// The tick of "the same for the rest of this batch": never set before the person ticks it (VAULT-066).
    pub remember: bool,
}

/// What a batch edit remembers between its files (VAULT-066).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    remembered: Option<Reply>,
    stopped: bool,
}

/// What an edit of one file does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing to ask: write the file in place.
    Write,
    /// Ask the person.
    Ask,
    /// The batch remembered "a copy for this note": make it without asking.
    CopyFor(PathBuf),
    /// The batch was cancelled: write nothing more.
    Stop,
}

impl Batch {
    /// The next file of the batch, with the notes that link to it: ask, or do what the person asked
    /// to do for the rest of the batch (VAULT-066). "A copy for this note" is only remembered for
    /// files that note links to; any other file asks again.
    pub fn verdict(&self, linkers: &[PathBuf]) -> Verdict {
        if self.stopped {
            return Verdict::Stop;
        }
        if !edit_needs_question(linkers) {
            return Verdict::Write;
        }
        match &self.remembered {
            Some(Reply::All) => Verdict::Write,
            Some(Reply::Copy(note)) if linkers.contains(note) => Verdict::CopyFor(note.clone()),
            _ => Verdict::Ask,
        }
    }

    /// Take the answer: Cancel stops the batch (the files done so far stay as they are); an answer
    /// with the tick is kept for the rest of the batch.
    pub fn answer(&mut self, reply: &Reply, remember: bool) {
        match reply {
            Reply::Cancel => self.stopped = true,
            r if remember => self.remembered = Some(r.clone()),
            _ => {}
        }
    }
}

/// Today as a date, in this computer's time zone.
fn today() -> (i32, u32, u32) {
    let (days, _) = crate::time::utc_to_local(crate::time::now());
    crate::time::civil_from_days(days)
}

/// The files folder of a note of a source (ADR-0058 layout, `<source>/data/<YYYY>/<MM>/<note> files`), or None for
/// a note that is not in one of the `sources` (the source folders of the vault's settings,
/// [`crate::source_folders::source_folders`]): its `<YYYY>/<MM>` folders lie below a source folder.
fn own_files_dir(note: &Path, sources: &[PathBuf]) -> Option<PathBuf> {
    let name = note.file_name()?.to_str()?;
    let month_dir = note.parent()?;
    let month: u32 = month_dir.file_name()?.to_str()?.parse().ok().filter(|m| (1..=12).contains(m))?;
    let year_dir = month_dir.parent()?;
    let year_text = year_dir.file_name()?.to_str()?;
    let year: i32 = year_text.parse().ok().filter(|_| year_text.len() == 4)?;
    // the source whose folder the date folders lie below (the Import dialog's free subfolders sit between)
    let source = sources.iter().filter(|s| !s.as_os_str().is_empty() && year_dir.starts_with(s) && year_dir != s.as_path()).max_by_key(|s| s.components().count())?;
    Some(layout::item_files_dir(source, (year, month), name))
}

/// The vault path of the copy that "Make a copy for this note" makes of `file` (VAULT-064): in the
/// files folder of `note` by its source's layout (`sources` are the vault's source folders), else in the media folder
/// of the vault (`z_media/…`, the person's own note); the file's own name, numbered when taken (DATA-013), never an
/// existing file.
pub fn copy_path(root: &Path, note: &Path, file: &Path, sources: &[PathBuf]) -> PathBuf {
    copy_path_on(root, note, file, sources, &MediaFolder::load(root), today())
}

/// [`copy_path`] for a media folder setting and a day.
fn copy_path_on(root: &Path, note: &Path, file: &Path, sources: &[PathBuf], media: &MediaFolder, date: (i32, u32, u32)) -> PathBuf {
    let dir = own_files_dir(note, sources).unwrap_or_else(|| media.rel_dir(date));
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let free = layout::free_name(&root.join(&dir), &name, false);
    dir.join(free)
}

/// Draw the question and return the person's answer, if they gave one this frame (VAULT-063,
/// VAULT-066). No button is selected and Enter answers nothing; Esc and ✕ are Cancel.
pub fn show(ctx: &Context, q: &mut Question) -> Option<Reply> {
    let mut reply = None;
    let notes = copyable_for(&q.linkers);
    let resp = Dialog::new(("shared-edit", q.file.clone()), "Change a shared file?").width(480.0).show(ctx, |ui| {
        crate::theme::paragraph(ui, format!("“{}” is linked by {} notes:", rel_to_string(&q.file), q.linkers.len()));
        for n in &q.linkers {
            ui.label(rel_to_string(n));
        }
        ui.add_space(6.0);
        crate::theme::hint(ui, "A copy is saved next to this note's files; the other notes keep the file as it was.");
        if q.in_batch {
            ui.checkbox(&mut q.remember, "The same for the rest of this batch");
        }
        ui.add_space(6.0);
        if ui.button("Change it for all these notes").clicked() {
            reply = Some(Reply::All);
        }
        match &q.context {
            Some(note) => {
                if ui.button("Make a copy for this note").clicked() {
                    reply = Some(Reply::Copy(note.clone()));
                }
            }
            None => {
                for n in &notes {
                    ui.horizontal(|ui| {
                        if ui.button("Make a copy for this note").clicked() {
                            reply = Some(Reply::Copy(n.clone()));
                        }
                        ui.label(rel_to_string(n));
                    });
                }
            }
        }
        if ui.button("Cancel").clicked() {
            reply = Some(Reply::Cancel);
        }
    });
    if resp.should_close() {
        reply = Some(Reply::Cancel);
    }
    reply
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::Vault;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn files(tag: &str, files: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
        let dir = test_dir::TestDir::new(&format!("shared-edit-{tag}"));
        for (rel, text) in files {
            let f = dir.join(rel);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        (Vault::open(&dir).unwrap(), dir)
    }

    // spec: VAULT-063
    #[test]
    fn vault_063_only_a_file_that_more_than_one_note_links_to_asks() {
        let (v, _dir) = files("who", &[("A.md", "![[pic.png]]\n"), ("B.md", "[[pic.png]]\n"), ("C.md", "nothing\n"), ("pic.png", "x"), ("solo.png", "x"), ("D.md", "![[solo.png]]\n")]);
        let linkers = linkers_of(&v.backlinks(Path::new("pic.png")));
        assert_eq!(linkers, [p("A.md"), p("B.md")]);
        assert!(edit_needs_question(&linkers));
        assert!(!edit_needs_question(&linkers_of(&v.backlinks(Path::new("solo.png")))), "one note: no question");
        assert!(!edit_needs_question(&[]), "no note: no question");
    }

    // spec: VAULT-063
    #[test]
    fn vault_063_the_copy_is_for_the_note_the_person_came_from_when_it_links_the_file() {
        let linkers = [p("A.md"), p("B.md"), p("Sketch.excalidraw.md")];
        assert_eq!(context_note(&linkers, Some(Path::new("B.md"))), Some(p("B.md")));
        assert_eq!(context_note(&linkers, Some(Path::new("Z.md"))), None, "a note that does not link it");
        assert_eq!(context_note(&linkers, None), None);
        assert_eq!(copyable_for(&linkers), [p("A.md"), p("B.md")], "a drawing's link is not rewritten");
    }

    // spec: VAULT-064
    #[test]
    fn vault_064_the_copy_of_a_note_of_a_source_goes_to_its_files_folder_a_taken_name_gets_a_number() {
        let (_v, dir) = files("src", &[("addons/Mail/2026/12/Hello.md", "x"), ("addons/Mail/data/2026/12/Hello files/pic.png", "old"), ("addons/Mail/data/2026/12/Hello files/pic 2.png", "old"), ("z_media/2026/12/pic.png", "own")]);
        let at = copy_path_on(&dir, Path::new("addons/Mail/2026/12/Hello.md"), Path::new("z_media/2026/12/pic.png"), &[PathBuf::from("addons").join("Mail")], &MediaFolder::default(), (2026, 12, 3));
        assert_eq!(at, Path::new("addons/Mail/data/2026/12").join("Hello files").join("pic 3.png"));
        assert!(!dir.join(&at).exists());
    }

    // spec: VAULT-064
    #[test]
    fn vault_064_the_copy_for_the_persons_own_note_goes_to_the_media_folder_and_a_drawing_keeps_its_ending() {
        let (_v, dir) = files("own", &[("Notes/My note.md", "x"), ("z_media/2026/12/Plan.excalidraw.md", "d")]);
        let at = copy_path_on(&dir, Path::new("Notes/My note.md"), Path::new("z_media/2026/12/Plan.excalidraw.md"), &[], &MediaFolder::default(), (2026, 12, 3));
        assert_eq!(at, Path::new("z_media/2026/12").join("Plan 2.excalidraw.md"));
        let undated = MediaFolder { dir: "z_media".into(), dated: false };
        let at = copy_path_on(&dir, Path::new("Notes/My note.md"), Path::new("z_media/2026/12/Plan.excalidraw.md"), &[], &undated, (2026, 12, 3));
        assert_eq!(at, Path::new("z_media").join("Plan.excalidraw.md"), "the folder of the setting, free there");
        // a dated-looking folder that is no source folder of the settings is no source, even with a `data` folder beside it
        let (_v, dir) = files("nosrc", &[("Journal/2026/12/Day.md", "x"), ("Journal/data/2026/12/x.txt", "d"), ("pic.png", "p")]);
        let at = copy_path_on(&dir, Path::new("Journal/2026/12/Day.md"), Path::new("pic.png"), &[], &MediaFolder::default(), (2026, 12, 3));
        assert_eq!(at, Path::new("z_media/2026/12").join("pic.png"));
    }

    // spec: VAULT-064
    #[test]
    fn vault_064_only_the_links_of_this_note_are_rewritten_and_their_display_text_stays() {
        let (mut v, dir) = files("link", &[("A.md", "see ![[pic.png|300]] and [look](pic.png)\n"), ("B.md", "![[pic.png]]\n"), ("pic.png", "old")]);
        std::fs::write(dir.join("pic 2.png"), "new").unwrap();
        v.rescan();
        let (old, new) = v.retargeted_note_text(Path::new("A.md"), Path::new("pic.png"), Path::new("pic 2.png")).unwrap();
        assert_eq!(old, "see ![[pic.png|300]] and [look](pic.png)\n");
        assert!(new.starts_with("see ![[pic 2.png|300]] and [look]("), "{new}");
        assert!(!new.contains("(pic.png)") && !new.contains("[[pic.png"), "{new}");
        assert!(v.retargeted_note_text(Path::new("C.md"), Path::new("pic.png"), Path::new("pic 2.png")).is_none(), "no such note");
        assert!(v.retargeted_note_text(Path::new("A.md"), Path::new("other.png"), Path::new("pic 2.png")).is_none(), "no link to it");
    }

    // spec: VAULT-065
    #[test]
    fn vault_065_a_file_with_a_linking_note_asks_before_it_is_deleted_an_unlinked_one_does_not() {
        assert!(delete_needs_question(Path::new("z_media/a.png"), &[p("A.md")]), "one note is enough");
        assert!(!delete_needs_question(Path::new("z_media/a.png"), &[]), "unlinked files trash as before");
        assert!(!delete_needs_question(Path::new("Note.md"), &[p("A.md")]), "a note is no attachment");
    }

    // spec: VAULT-066
    #[test]
    fn vault_066_a_batch_asks_per_shared_file_until_the_person_ticks_the_same_for_the_rest() {
        let shared = [p("A.md"), p("B.md")];
        let mut b = Batch::default();
        assert_eq!(b.verdict(&[p("A.md")]), Verdict::Write, "a file one note links to is no question");
        assert_eq!(b.verdict(&shared), Verdict::Ask);
        b.answer(&Reply::All, false);
        assert_eq!(b.verdict(&shared), Verdict::Ask, "an answer without the tick is for that file only");
        b.answer(&Reply::All, true);
        assert_eq!(b.verdict(&shared), Verdict::Write);
    }

    // spec: VAULT-066
    #[test]
    fn vault_066_a_remembered_copy_is_for_that_note_and_cancel_stops_the_batch() {
        let mut b = Batch::default();
        b.answer(&Reply::Copy(p("A.md")), true);
        assert_eq!(b.verdict(&[p("A.md"), p("B.md")]), Verdict::CopyFor(p("A.md")));
        assert_eq!(b.verdict(&[p("C.md"), p("B.md")]), Verdict::Ask, "a file that note does not link asks again");
        b.answer(&Reply::Cancel, false);
        assert_eq!(b.verdict(&[p("A.md"), p("B.md")]), Verdict::Stop);
        assert_eq!(b.verdict(&[]), Verdict::Stop, "nothing more is written, not even an unshared file");
    }
}
