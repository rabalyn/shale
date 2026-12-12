//! XWIKI-095 to XWIKI-099: the derivation of each state, the roll-up of a folder, the ghost rows and the time of the status.

use super::marks::{compute, derive, Inputs, Mark};
use super::model::{Entry, State, Status, MAX_ORPHANS};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

fn entry(key: &str, state: State, sent: Option<&str>) -> Entry {
    Entry { entry: key.into(), state, sent: sent.map(str::to_string), text: format!("text of {key}"), url: None }
}

fn p(s: &str) -> PathBuf {
    s.split('/').collect()
}

/// A vault of the tests: its notes with the hash each would be sent with now (none: not chosen by the rules), and its folders.
struct World {
    notes: Vec<(&'static str, Option<&'static str>)>,
    folders: Vec<&'static str>,
}

impl World {
    fn marks(&self, status: &Status, scope: &'static str) -> super::marks::Marks {
        let hashes: HashMap<PathBuf, &str> = self.notes.iter().filter_map(|(n, h)| h.map(|h| (p(n), h))).collect();
        let all: HashSet<PathBuf> = self.notes.iter().map(|(n, _)| p(n)).collect();
        let folders: HashSet<PathBuf> = self.folders.iter().map(|f| p(f)).collect();
        let notes: Vec<PathBuf> = self.notes.iter().map(|(n, _)| p(n)).collect();
        let inputs =
            Inputs { status, notes: &notes, scope: &|x| x.starts_with(scope), current: &|x| hashes.get(x).map(|h| h.to_string()), chosen: &|x| hashes.contains_key(x), exists: &|x| all.contains(x), folder_shown: &|x| folders.contains(x) };
        compute(&inputs, "XWiki")
    }
}

fn status(entries: Vec<Entry>) -> Status {
    Status { at: 1_700_000_000, entries }
}

// spec: XWIKI-095, XWIKI-097
#[test]
fn xwiki_095_the_state_of_a_note_is_derived_from_its_entry_its_current_hash_and_the_rules() {
    let sent = entry("a.md", State::InSync, Some("h1"));
    // sent, nothing changed: no mark
    assert_eq!(derive(Some(&sent), Some("h1"), true), None);
    // changed since the last push: M
    assert_eq!(derive(Some(&sent), Some("h2"), true), Some(Mark::Changed));
    // never sent: no entry, or an entry with no sent hash: N
    assert_eq!(derive(None, Some("h1"), true), Some(Mark::New));
    assert_eq!(derive(Some(&entry("a.md", State::Failed, None)), Some("h1"), true), Some(Mark::New));
    // N needs no current hash
    assert_eq!(derive(None, None, true), Some(Mark::New));
    // edited in the wiki by somebody else: !
    assert_eq!(derive(Some(&entry("a.md", State::Refused, Some("h1"))), Some("h1"), true), Some(Mark::Refused));
    assert_eq!(derive(Some(&entry("a.md", State::Refused, None)), None, true), Some(Mark::Refused));
    // a failed page that was sent before is judged by its hash
    assert_eq!(derive(Some(&entry("a.md", State::Failed, Some("h1"))), Some("h1"), true), None);
    assert_eq!(derive(Some(&entry("a.md", State::Failed, Some("h1"))), Some("h3"), true), Some(Mark::Changed));
    // not chosen by the host's rules: grey, whatever the entry says
    assert_eq!(derive(Some(&sent), Some("h2"), false), Some(Mark::Grey));
    assert_eq!(derive(None, None, false), Some(Mark::Grey));
    assert_eq!(derive(Some(&entry("a.md", State::Refused, Some("h1"))), None, false), Some(Mark::Grey));
    // M cannot be told while the current hash is not worked out: nothing is said
    assert_eq!(derive(Some(&sent), None, true), None);
    // an orphan entry is about a page whose note is gone, not about this note
    assert_eq!(derive(Some(&entry("a.md", State::Orphan, None)), Some("h1"), true), Some(Mark::New));
}

// spec: XWIKI-094, XWIKI-095, XWIKI-097
#[test]
fn xwiki_094_only_the_notes_of_the_scope_show_a_mark_and_each_gets_its_own() {
    let world = World { notes: vec![("Wiki/Sent.md", Some("s")), ("Wiki/New.md", Some("n")), ("Wiki/Edited.md", Some("e2")), ("Wiki/Grey.md", None), ("Wiki/Theirs.md", Some("t")), ("Outside.md", Some("o"))], folders: vec!["Wiki"] };
    let st = status(vec![entry("Wiki/Sent.md", State::InSync, Some("s")), entry("Wiki/Edited.md", State::InSync, Some("e1")), entry("Wiki/Theirs.md", State::Refused, Some("t"))]);
    let m = world.marks(&st, "Wiki");
    let mark = |n: &str| m.notes.get(&p(n)).map(|x| x.mark);
    assert_eq!(mark("Wiki/Sent.md"), None);
    assert_eq!(mark("Wiki/New.md"), Some(Mark::New));
    assert_eq!(mark("Wiki/Edited.md"), Some(Mark::Changed));
    assert_eq!(mark("Wiki/Grey.md"), Some(Mark::Grey));
    assert_eq!(mark("Wiki/Theirs.md"), Some(Mark::Refused));
    assert_eq!(mark("Outside.md"), None, "a note outside the home folder shows nothing");
    assert_eq!(m.notes[&p("Wiki/Theirs.md")].text, "text of Wiki/Theirs.md", "the source's words are kept for the hover");
    assert_eq!(m.at, Some(1_700_000_000));
    assert_eq!(m.source, "XWiki");
}

// spec: XWIKI-096
#[test]
fn xwiki_096_a_folder_takes_the_strongest_state_of_its_notes_in_the_order_bang_d_m_n() {
    let notes = |extra: Vec<(&'static str, Option<&'static str>)>| World { notes: extra, folders: vec!["F", "F/Sub"] };
    let folder = |w: &World, st: &Status, f: &str| w.marks(st, "").folders.get(&p(f)).copied();
    let none = status(vec![]);
    // only N notes: N
    let w = notes(vec![("F/a.md", Some("1")), ("F/b.md", Some("1"))]);
    assert_eq!(folder(&w, &none, "F"), Some(Mark::New));
    // an M beats N
    let w = notes(vec![("F/a.md", Some("1")), ("F/b.md", Some("new"))]);
    let st = status(vec![entry("F/b.md", State::InSync, Some("old"))]);
    assert_eq!(folder(&w, &st, "F"), Some(Mark::Changed));
    // a D beats M
    let st_d = status(vec![entry("F/b.md", State::InSync, Some("old")), entry("F/gone.md", State::Orphan, None)]);
    assert_eq!(folder(&w, &st_d, "F"), Some(Mark::Gone));
    // a ! beats D
    let st_bang = status(vec![entry("F/b.md", State::InSync, Some("old")), entry("F/gone.md", State::Orphan, None), entry("F/a.md", State::Refused, None)]);
    assert_eq!(folder(&w, &st_bang, "F"), Some(Mark::Refused));
    // all in sync: no mark on the folder
    let w = notes(vec![("F/a.md", Some("1"))]);
    assert_eq!(folder(&w, &status(vec![entry("F/a.md", State::InSync, Some("1"))]), "F"), None);
    // the mark goes up through every folder above the note, not to the top of the vault
    let w = notes(vec![("F/Sub/deep.md", Some("1"))]);
    let m = w.marks(&none, "");
    assert_eq!((m.folders.get(&p("F")).copied(), m.folders.get(&p("F/Sub")).copied(), m.folders.len()), (Some(Mark::New), Some(Mark::New), 2));
}

// spec: XWIKI-096
#[test]
fn xwiki_096_a_folder_is_grey_only_when_all_its_notes_are_not_chosen() {
    let w = World { notes: vec![("F/a.md", None), ("F/b.md", None), ("G/a.md", None), ("G/b.md", Some("1")), ("H/a.md", None), ("H/b.md", Some("same"))], folders: vec!["F", "G", "H"] };
    let st = status(vec![entry("H/b.md", State::InSync, Some("same"))]);
    let m = w.marks(&st, "");
    assert_eq!(m.folders.get(&p("F")), Some(&Mark::Grey), "every note is not chosen");
    assert_eq!(m.folders.get(&p("G")), Some(&Mark::New), "a chosen note that is new beats grey");
    assert_eq!(m.folders.get(&p("H")), None, "a chosen note that is in sync is something to say: not dimmed");
}

// spec: XWIKI-099
#[test]
fn xwiki_099_an_orphan_is_a_ghost_row_only_in_a_folder_that_exists_and_never_where_the_note_is() {
    let w = World { notes: vec![("Wiki/Here.md", Some("h"))], folders: vec!["Wiki"] };
    let st = status(vec![
        entry("Wiki/Gone.md", State::Orphan, None),
        entry("Top.md", State::Orphan, None),
        entry("Wiki/Here.md", State::Orphan, None),
        entry("Wiki/Missing folder/Deep.md", State::Orphan, None),
        entry("Elsewhere/Gone.md", State::Orphan, None),
    ]);
    // the scope is "Wiki": a ghost outside it, in a folder that is not there, or at the path of a note that exists, is not drawn
    let m = w.marks(&st, "Wiki");
    let ghosts: Vec<&Path> = m.ghosts.iter().map(|g| g.rel.as_path()).collect();
    assert_eq!(ghosts, [p("Wiki/Gone.md")], "{ghosts:?}");
    assert_eq!(m.ghosts[0].text, "text of Wiki/Gone.md");
    assert_eq!(m.ghosts_in(Path::new("Wiki")).count(), 1);
    assert_eq!(m.ghosts_in(Path::new("")).count(), 0);
    assert_eq!(m.folders.get(&p("Wiki")), Some(&Mark::Gone), "the folder shows the D of its ghost");
    assert!(!m.folders.contains_key(&p("Wiki/Missing folder")), "no folder is made or marked for a path that is not there");
    // the top of the vault is a folder that is always there
    let top = w.marks(&st, "");
    assert!(top.ghosts.iter().any(|g| g.rel == Path::new("Top.md")));
    assert_eq!(top.ghosts_in(Path::new("")).count(), 1);
}

// spec: XWIKI-099
#[test]
fn xwiki_099_at_most_2000_ghost_rows_are_drawn_and_the_rest_are_counted_in_one_line() {
    let w = World { notes: vec![], folders: vec!["Gone"] };
    let names: Vec<String> = (0..MAX_ORPHANS + 7).map(|i| format!("Gone/n{i:05}.md")).collect();
    let st = status(names.iter().map(|n| entry(n, State::Orphan, None)).collect());
    let m = w.marks(&st, "");
    assert_eq!(m.ghosts.len(), MAX_ORPHANS);
    assert_eq!(m.more_ghosts, 7);
    assert_eq!(m.more_line().unwrap(), "7 more pages of notes that are gone are not shown");
    assert!(m.ghosts.windows(2).all(|w| w[0].rel < w[1].rel), "in the order of the paths");
    let few = w.marks(&status(vec![entry("Gone/a.md", State::Orphan, None)]), "");
    assert_eq!(few.more_line(), None);
}

// spec: XWIKI-098
#[test]
fn xwiki_098_the_time_of_the_last_run_is_shown_and_a_vault_that_was_never_pushed_shows_none() {
    let w = World { notes: vec![("a.md", Some("1"))], folders: vec![] };
    let now = 1_700_000_000;
    let _pin = crate::time::pin_now(now);
    let at = |secs: i64| w.marks(&Status { at: secs, entries: vec![] }, "").as_of();
    let hhmm = |secs: i64| crate::time::hhmm(crate::time::utc_to_local(secs).1);
    assert_eq!(at(now - 60), Some(format!("Status of the XWiki as of {}", hhmm(now - 60))));
    assert_eq!(at(now - 86_400), Some(format!("Status of the XWiki as of yesterday {}", hhmm(now - 86_400))));
    assert_eq!(at(now - 3 * 86_400), Some(format!("Status of the XWiki as of 3 days ago, {}", hhmm(now - 3 * 86_400))));
    assert_eq!(at(0), None, "no run yet: no time");
    // the local states need no run: N is there with no status at all
    let m = w.marks(&Status::default(), "");
    assert_eq!(m.notes[&p("a.md")].mark, Mark::New);
    assert!(!m.is_empty());
    assert!(w.marks(&Status::default(), "nothing below here").is_empty());
}

// spec: XWIKI-158
#[test]
fn xwiki_158_a_note_with_the_property_outside_every_home_has_a_mark_of_its_own_that_is_no_strength() {
    let world = World { notes: vec![("Wiki/New.md", Some("n"))], folders: vec!["Wiki", "Sub"] };
    let mut m = world.marks(&status(vec![]), "Wiki");
    m.add_outside([p("Loose.md"), p("Sub/Deep.md"), p("Wiki/New.md")]);
    assert_eq!(m.notes[&p("Loose.md")].mark, Mark::Outside);
    assert_eq!(m.notes[&p("Sub/Deep.md")].mark, Mark::Outside);
    assert_eq!(m.notes[&p("Wiki/New.md")].mark, Mark::New, "a mark the note has stays");
    assert_eq!(Mark::Outside.letter(), "-");
    assert_eq!(m.note_hint(&p("Loose.md")).as_deref(), Some("Outside the home folder, not published"));
    assert!(!m.folders.contains_key(&p("Sub")), "an outside note adds no strength to its folder");
    let look = super::look::look(&crate::theme::Palette::shale(), Mark::Outside);
    assert!(look.tint.is_none() && look.dim && look.letter == "-", "the grey tone with the letter -: {look:?}");
}
