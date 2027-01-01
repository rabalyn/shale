//! The update of the group blocks through the whole window (PPL-044 to PPL-046, PPL-041, #1314), headless: a save of a group or a person
//! looked at, the open note changed in its buffer, the closed notes written by the job, and the insert of a group at the cursor. The
//! decisions are tested without the window in `people/groups/groups_tests.rs`; work is counted, nothing is timed (DEV-130).

use crate::app::{Options, ShaleApp};
use crate::palette::{Answer, Context, Flow};
use crate::people::groups::insert::How;
use crate::ui_test_support::Headless;
use std::path::{Path, PathBuf};

const GROUP: &str = "---\ntype: group\nmembers:\n  - \"[[Anna]]\"\n  - \"[[Ben]]\"\n---\n\n# Team A\n";
const PERSON: &str = "---\ntype: person\n---\n\n# Anna\n";
pub(super) const MEETING: &str = "# Meeting\n\n> [!group] [[Team A]]\n> - [[Anna]]\n> - [[Ben]]\n\nEnd\n";
const PLAN: &str = "> [!group] [[Team A]]\n> - [[Anna]]\n> - [[Ben]]\n";
const UNRELATED: &str = "No group here.\n";

pub(super) struct W {
    pub(super) app: ShaleApp,
    pub(super) hl: Headless,
    pub(super) dir: test_dir::TestDir,
    /// the day of the markers, with the clock pinned at midday UTC so that every time zone has the same day
    pub(super) day: String,
    _clock: crate::time::PinGuard,
}

impl W {
    pub(super) fn new(tag: &str) -> W {
        W::with(tag, &[])
    }

    /// The window with the notes above, and `more` written over them or beside them.
    pub(super) fn with(tag: &str, more: &[(&str, &str)]) -> W {
        let clock = crate::time::pin_now(crate::time::days_from_civil(2026, 12, 14) * 86_400 + 12 * 3600);
        let dir = test_dir::TestDir::new(&format!("group-update-{tag}"));
        let files = [
            ("Adressbuch/Anna.md", PERSON),
            ("Adressbuch/Ben.md", "---\ntype: person\n---\n\n# Ben\n"),
            ("Adressbuch/Cara.md", "---\ntype: person\n---\n\n# Cara\n"),
            ("Adressbuch/Team A.md", GROUP),
            ("Meeting.md", MEETING),
            ("Plan.md", PLAN),
            ("Unrelated.md", UNRELATED),
            ("Host.md", "First line\n"),
        ];
        for (rel, text) in files.iter().chain(more) {
            let path = dir.join(Path::new(rel));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new_held(), dir, day: crate::today::today_string(), _clock: clock };
        w.hl.settle(&mut w.app);
        w.hl.frames(&mut w.app, 3);
        w
    }

    pub(super) fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.join(Path::new(rel))).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    pub(super) fn buffer(&self, rel: &str) -> String {
        self.app.notes[Path::new(rel)].text.to_string()
    }

    /// Change the note `rel` in its buffer by `f` and save it, as the editor's autosave does; then wait for the jobs it started.
    fn edit(&mut self, rel: &str, f: impl Fn(&str) -> String) {
        let rel = Path::new(rel);
        if !self.app.notes.contains_key(rel) {
            self.app.open(rel, false);
        }
        let new = f(&self.buffer(&rel.to_string_lossy()));
        let doc = self.app.notes.get_mut(rel).unwrap();
        doc.text = new.clone().into();
        doc.dirty = true;
        self.app.vault.as_mut().unwrap().set_note_text(rel, &new);
        self.app.save_note(crate::git::TreeGuard::shared_test(), rel);
        // the typing is over (PPL-073)
        self.app.groups_typing_over(crate::git::TreeGuard::shared_test(), true);
        self.hl.settle(&mut self.app);
        self.hl.frames(&mut self.app, 2);
        self.hl.settle(&mut self.app);
    }

    /// [`Self::edit`] without the frames: the note is saved, and the update it makes is left waiting (no tick runs, #1431).
    pub(super) fn quiet_edit(&mut self, rel: &str, f: impl Fn(&str) -> String) {
        let rel = Path::new(rel);
        self.dirty_edit(rel, f);
        self.app.save_note(crate::git::TreeGuard::shared_test(), rel);
        self.app.groups_typing_over(crate::git::TreeGuard::shared_test(), true);
    }

    /// The buffer of `rel` changed by `f`, not saved.
    pub(super) fn dirty_edit(&mut self, rel: &Path, f: impl Fn(&str) -> String) {
        if !self.app.notes.contains_key(rel) {
            self.app.open(rel, false);
        }
        let new = f(&self.buffer(&rel.to_string_lossy()));
        let doc = self.app.notes.get_mut(rel).unwrap();
        doc.text = new.clone().into();
        doc.dirty = true;
        self.app.vault.as_mut().unwrap().set_note_text(rel, &new);
    }

    pub(super) fn removed(&self, name: &str) -> String {
        format!("> - ~~[[{name}]]~~ (removed {})", self.day)
    }

    pub(super) fn added(&self, name: &str) -> String {
        format!("> - <mark style=\"background: #c6efce;\">[[{name}]] (added {})</mark>", self.day)
    }

    fn changed(&self, name: &str) -> String {
        format!("> - <mark style=\"background: #ffeb9c;\">[[{name}]] (changed {})</mark>", self.day)
    }
}

/// Team A without Ben and with Cara.
pub(super) fn swapped(text: &str) -> String {
    text.replace("  - \"[[Ben]]\"", "  - \"[[Cara]]\"")
}

// spec: PPL-045, PPL-046
#[test]
fn ppl_046_a_changed_group_updates_only_the_closed_notes_that_link_it_and_hold_a_block_one_write_each() {
    let mut w = W::new("closed");
    w.edit("Adressbuch/Team A.md", swapped);
    for rel in ["Meeting.md", "Plan.md"] {
        let text = w.read(rel);
        assert!(text.contains(&w.removed("Ben")) && text.contains(&w.added("Cara")) && text.contains("> - [[Anna]]\n"), "{rel}: {text}");
    }
    assert_eq!(w.read("Meeting.md").replace(&w.removed("Ben"), "> - [[Ben]]").replace(&format!("{}\n", w.added("Cara")), ""), MEETING, "everything else is as it was");
    assert_eq!(w.read("Unrelated.md"), UNRELATED, "a note without a link to the group is not touched");
    assert_eq!((w.app.history.groups.totals.read, w.app.history.groups.totals.written), (2, 2), "the two notes with a block are read once and written once, no other note is read");
    assert!(!w.app.history.groups.running());
}

// spec: PPL-046
#[test]
fn ppl_046_an_open_note_gets_the_change_in_its_buffer_as_one_undo_step_and_is_saved_as_usual() {
    let mut w = W::new("open");
    w.app.open(Path::new("Meeting.md"), false);
    w.hl.frames(&mut w.app, 2);
    w.edit("Adressbuch/Team A.md", swapped);
    let buffer = w.buffer("Meeting.md");
    assert!(buffer.contains(&w.removed("Ben")) && buffer.contains(&w.added("Cara")), "{buffer}");
    assert_eq!(w.read("Meeting.md"), buffer, "saved as usual");
    assert!(!w.app.notes[Path::new("Meeting.md")].dirty);
    assert_eq!((w.app.history.groups.totals.read, w.app.history.groups.totals.written), (1, 1), "only the closed note Plan.md went through the job");
    assert!(w.read("Plan.md").contains(&w.added("Cara")));
    // one undo takes both markers back
    let mut text = buffer;
    assert!(w.app.undo.of(Path::new("Meeting.md")).undo(&mut text).is_some());
    assert!(!text.contains("removed") && !text.contains("added") && text.contains("> - [[Ben]]\n"), "{text}");
}

// spec: PPL-045
#[test]
fn ppl_045_a_real_change_of_a_member_marks_the_member_changed_in_every_block_of_a_group_it_is_in() {
    let mut w = W::new("member");
    w.edit("Adressbuch/Anna.md", |t| format!("{t}\nA new phone number.\n"));
    for rel in ["Meeting.md", "Plan.md"] {
        let text = w.read(rel);
        assert!(text.contains(&w.changed("Anna")) && text.contains("> - [[Ben]]\n"), "{rel}: {text}");
    }
    assert_eq!((w.app.history.groups.totals.read, w.app.history.groups.totals.written), (2, 2));
}

// spec: PPL-044
#[test]
fn ppl_044_a_save_without_edits_or_with_only_a_stamp_changed_alters_no_note() {
    let mut w = W::new("stamps");
    // dirty, but the text is the same: the save adds `created` and `modified` and nothing else
    w.edit("Adressbuch/Anna.md", |t| t.to_string());
    // a stamp with another value
    w.edit("Adressbuch/Anna.md", |t| if t.contains("modified: ") { t.replace("modified: ", "modified: 1999-") } else { t.replace("type: person\n", "type: person\nmodified: 1999-01-01\n") });
    assert!(w.buffer("Adressbuch/Anna.md").contains("modified:"));
    for (rel, text) in [("Meeting.md", MEETING), ("Plan.md", PLAN)] {
        assert_eq!(w.read(rel), text, "{rel}");
    }
    assert_eq!((w.app.history.groups.totals.read, w.app.history.groups.totals.written), (0, 0), "no note was even read");
    // a save of a note that is not dirty does nothing at all
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Adressbuch/Anna.md"));
    w.hl.settle(&mut w.app);
    assert_eq!(w.app.history.groups.totals.read, 0);
}

// spec: PPL-044
#[test]
fn ppl_044_a_group_note_saved_with_its_members_reordered_alters_no_note() {
    let mut w = W::new("reorder");
    w.edit("Adressbuch/Team A.md", |t| t.replace("  - \"[[Anna]]\"\n  - \"[[Ben]]\"", "  - \"[[Ben]]\"\n  - \"[[Anna]]\""));
    assert_eq!((w.read("Meeting.md"), w.read("Plan.md")), (MEETING.to_string(), PLAN.to_string()));
    assert_eq!(w.app.history.groups.totals.read, 0);
}

// spec: PPL-045
#[test]
fn ppl_045_the_update_of_an_open_person_note_is_no_change_of_that_person_so_the_markers_do_not_ripple() {
    // Cara's own note holds a block of Team A, which the update marks when Cara joins the group
    let cara = format!("---\ntype: person\n---\n\n# Cara\n\n{PLAN}");
    let mut w = W::with("ripple", &[("Adressbuch/Cara.md", cara.as_str())]);
    w.app.open(Path::new("Adressbuch/Cara.md"), false);
    w.hl.frames(&mut w.app, 2);
    w.edit("Adressbuch/Team A.md", swapped);
    assert!(w.buffer("Adressbuch/Cara.md").contains(&w.added("Cara")), "{}", w.buffer("Adressbuch/Cara.md"));
    let meeting = w.read("Meeting.md");
    assert!(meeting.contains(&w.added("Cara")) && !meeting.contains("changed"), "a save the update made is no change of Cara: {meeting}");
}

/// The path of the group note.
fn group() -> PathBuf {
    Path::new("Adressbuch").join("Team A.md")
}

// spec: PPL-041
#[test]
fn ppl_041_the_group_is_inserted_at_the_cursor_as_its_link_or_as_the_block_with_its_people() {
    let mut w = W::new("insert");
    w.app.open(Path::new("Host.md"), false);
    w.hl.frames(&mut w.app, 3);
    w.app.insert_group(Path::new("Host.md"), &group(), How::People);
    w.hl.frames(&mut w.app, 3);
    let text = w.buffer("Host.md");
    assert!(text.contains("> [!group] [[Team A]]\n> - [[Anna]]\n> - [[Ben]]"), "{text}");
    assert!(text.contains("First line"), "{text}");
    w.app.insert_group(Path::new("Host.md"), &group(), How::Link);
    w.hl.frames(&mut w.app, 3);
    assert!(w.buffer("Host.md").contains("[[Team A]]"), "{}", w.buffer("Host.md"));
}

// spec: PPL-041
#[test]
fn ppl_041_the_command_insert_group_asks_the_group_then_the_link_or_the_people_and_writes_after_the_last_answer() {
    let mut w = W::new("command");
    w.app.open(Path::new("Host.md"), false);
    w.hl.frames(&mut w.app, 3);
    // started as the palette starts it: the group is asked first, in the box
    let ctx = w.app.ctx.clone().expect("a frame ran");
    w.app.register_palette_builtins();
    let context = w.app.palette_context(&ctx);
    w.app.run_palette_command(&ctx, Flow::new("shale", "group.insert", context));
    let listed = w.app.palette.open.as_ref().and_then(|o| o.step.as_ref()).map(|s| s.lines_for_test(""));
    assert_eq!(listed, Some(vec!["Team A".to_string()]));
    assert_eq!(w.buffer("Host.md"), "First line\n", "nothing is written before the last answer");
    // each answer calls the handler again with the answers so far
    let mut flow = Flow::new("shale", "group.insert", Context::default());
    flow.answers.push(Answer::Choice(0));
    w.app.palette_insert_group(&flow);
    assert_eq!(w.buffer("Host.md"), "First line\n", "the link or the people is still to answer");
    flow.answers.push(Answer::Choice(1));
    w.app.palette_insert_group(&flow);
    w.hl.frames(&mut w.app, 3);
    assert!(w.buffer("Host.md").contains("> [!group] [[Team A]]\n> - [[Anna]]\n> - [[Ben]]"), "{}", w.buffer("Host.md"));
}

// spec: PPL-080, PPL-045
#[test]
fn ppl_080_the_third_choice_of_insert_group_writes_tick_boxes_and_a_member_added_later_gets_one_too() {
    // the break: in `How::of_choice` answer `How::People` for 2
    let mut w = W::new("boxes");
    w.app.open(Path::new("Host.md"), false);
    w.hl.frames(&mut w.app, 3);
    let mut flow = Flow::new("shale", "group.insert", Context::default());
    flow.answers.push(Answer::Choice(0));
    flow.answers.push(Answer::Choice(2));
    w.app.palette_insert_group(&flow);
    w.hl.frames(&mut w.app, 3);
    assert!(w.buffer("Host.md").contains("> - [ ] [[Anna]]\n> - [ ] [[Ben]]"), "{}", w.buffer("Host.md"));
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Host.md"));
    w.edit("Adressbuch/Team A.md", swapped);
    let added = format!("> - [ ] <mark style=\"background: #c6efce;\">[[Cara]] (added {})</mark>", w.day);
    assert!(w.buffer("Host.md").contains(&added), "{}", w.buffer("Host.md"));
}

// spec: PPL-039, PPL-041
#[test]
fn ppl_041_the_template_question_lists_the_groups_marked_as_groups_and_no_group_is_a_person() {
    let w = W::new("listed");
    let listed = w.app.template_people();
    assert_eq!(listed, ["Anna", "Ben", "Cara", "Team A (group)"], "the people first, the group marked and not among them");
}

// spec: PPL-044
#[test]
fn ppl_044_the_update_of_a_block_inside_an_open_person_note_changes_no_other_note() {
    // Ben's own note is open and holds a block of Team A; Anna leaves the group
    let ben = format!("---\ntype: person\n---\n\n# Ben\n\n{PLAN}");
    let mut w = W::with("block-in-person", &[("Adressbuch/Ben.md", ben.as_str())]);
    w.app.open(Path::new("Adressbuch/Ben.md"), false);
    w.hl.frames(&mut w.app, 2);
    w.edit("Adressbuch/Team A.md", |t| t.replace("  - \"[[Anna]]\"\n", ""));
    assert!(w.buffer("Adressbuch/Ben.md").contains(&w.removed("Anna")));
    assert_eq!(w.read("Adressbuch/Ben.md"), w.buffer("Adressbuch/Ben.md"));
    // Meeting and Plan only: Ben's note is open, so it went through its buffer, not the job; no round of "changed" followed
    assert_eq!((w.app.history.groups.totals.read, w.app.history.groups.totals.written), (2, 2));
    assert!(!w.read("Meeting.md").contains("changed") && !w.read("Plan.md").contains("changed"));
}

// spec: PPL-071
#[test]
fn ppl_071_inserting_all_people_names_the_members_that_were_not_found() {
    let mut w = W::with("not-found", &[("Adressbuch/Team A.md", "---\ntype: group\nmembers: [[Anna]], [[Nobody]]\n---\n")]);
    w.app.open(Path::new("Host.md"), false);
    w.hl.frames(&mut w.app, 3);
    w.app.insert_group(Path::new("Host.md"), &group(), How::People);
    w.hl.frames(&mut w.app, 3);
    assert!(w.buffer("Host.md").contains("> - [[Anna]]"), "{}", w.buffer("Host.md"));
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("left out: 1 (Nobody)")), "{:?}", w.hl.text);
}

/// The note typed in and saved, as the autosave does, while it stays in front.
fn typed(w: &mut W, f: impl Fn(&str) -> String) {
    let rel = group();
    w.dirty_edit(&rel, f);
    w.app.save_note(crate::git::TreeGuard::shared_test(), &rel);
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 3);
    w.hl.settle(&mut w.app);
}

fn without_ben(text: &str) -> String {
    text.replace("  - \"[[Ben]]\"\n", "")
}

fn with_ben(text: &str) -> String {
    text.replace("  - \"[[Anna]]\"\n", "  - \"[[Anna]]\"\n  - \"[[Ben]]\"\n")
}

/// Leave the note that is in front.
fn leave(w: &mut W) {
    w.app.open(Path::new("Host.md"), false);
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 3);
    w.hl.settle(&mut w.app);
}

// spec: PPL-073
#[test]
fn ppl_073_members_retyped_with_a_save_in_between_mark_nothing() {
    let mut w = W::new("retyped");
    w.app.open(&group(), false);
    w.hl.frames(&mut w.app, 3);
    typed(&mut w, without_ben);
    assert_eq!((w.read("Meeting.md"), w.read("Plan.md")), (MEETING.to_string(), PLAN.to_string()), "nothing is compared while it is typed");
    typed(&mut w, with_ben);
    leave(&mut w);
    assert_eq!((w.read("Meeting.md"), w.read("Plan.md")), (MEETING.to_string(), PLAN.to_string()));
}

// spec: PPL-073
#[test]
fn ppl_073_a_group_note_is_compared_when_it_is_left_or_rests_with_no_half_typed_name() {
    let mut w = W::new("left");
    w.app.open(&group(), false);
    w.hl.frames(&mut w.app, 3);
    typed(&mut w, without_ben);
    assert_eq!(w.read("Meeting.md"), MEETING);
    leave(&mut w);
    assert!(w.read("Meeting.md").contains(&w.removed("Ben")), "{}", w.read("Meeting.md"));

    let mut w = W::new("rests");
    w.app.open(&group(), false);
    w.hl.frames(&mut w.app, 3);
    typed(&mut w, |t| t.replace("[[Ben]]", "[[Car]]"));
    crate::scheduler::advance(super::group_update::GROUP_QUIET);
    w.hl.frames(&mut w.app, 3);
    w.hl.settle(&mut w.app);
    assert_eq!(w.read("Meeting.md"), MEETING, "a name of nobody is still being typed");
    typed(&mut w, |t| t.replace("[[Car]]", "[[Cara]]"));
    crate::scheduler::advance(super::group_update::GROUP_QUIET);
    w.hl.frames(&mut w.app, 3);
    w.hl.settle(&mut w.app);
    let text = w.read("Meeting.md");
    assert!(text.contains(&w.removed("Ben")) && text.contains(&w.added("Cara")), "{text}");
}

// spec: PPL-073
#[test]
fn ppl_073_a_change_still_being_typed_is_not_lost_when_shale_ends() {
    let mut w = W::new("ends");
    w.app.open(&group(), false);
    w.hl.frames(&mut w.app, 3);
    typed(&mut w, without_ben);
    assert_eq!(w.read("Meeting.md"), MEETING);
    w.app = ShaleApp::build(Options { screenshot: None, vault: Some(w.dir.to_path_buf()), view: None, keys: None }, false);
    w.hl = Headless::new_held();
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 3);
    w.hl.settle(&mut w.app);
    assert!(w.read("Meeting.md").contains(&w.removed("Ben")), "{}", w.read("Meeting.md"));
}

// spec: PPL-074
#[test]
fn ppl_074_a_person_removed_and_back_before_the_answer_has_the_line_as_it_was() {
    let mut w = W::new("back");
    w.edit("Adressbuch/Team A.md", without_ben);
    assert!(w.read("Meeting.md").contains(&w.removed("Ben")));
    w.edit("Adressbuch/Team A.md", with_ben);
    assert_eq!((w.read("Meeting.md"), w.read("Plan.md")), (MEETING.to_string(), PLAN.to_string()));
}

/// A window with a second address book that has its own Team A, of Dana only.
fn two_teams(tag: &str) -> W {
    let mut w = W::with(tag, &[("Work/Dana.md", "---\ntype: person\n---\n"), ("Work/Team A.md", "---\ntype: group\nmembers:\n  - \"[[Dana]]\"\n---\n")]);
    let book = |name: &str, folder: &str| crate::vault_state::AddressBook { name: name.into(), folder: folder.into(), ..Default::default() };
    w.app.vdata.settings.address_books = vec![book("Home", "Adressbuch"), book("Work", "Work")];
    w
}

// spec: PPL-041
#[test]
fn ppl_041_the_command_lists_two_groups_of_one_name_with_their_books_and_the_second_inserts_its_own_people() {
    // the break: in `labelled` let `shared` answer false
    let mut w = two_teams("same-command");
    w.app.open(Path::new("Host.md"), false);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.app.groups_to_pick().into_iter().map(|(_, label)| label).collect::<Vec<_>>(), ["Team A (Home)", "Team A (Work)"]);
    let mut flow = Flow::new("shale", "group.insert", Context::default());
    flow.answers.push(Answer::Choice(1));
    flow.answers.push(Answer::Choice(1));
    w.app.palette_insert_group(&flow);
    w.hl.frames(&mut w.app, 3);
    let text = w.buffer("Host.md");
    assert!(text.contains("> - [[Dana]]") && !text.contains("[[Anna]]"), "{text}");
}
