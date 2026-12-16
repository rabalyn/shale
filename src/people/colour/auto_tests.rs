//! The automatic colours (PPL-007, PPL-008): the count of the last 90 days, the 12 and their indices, the cache and the interval. No test
//! reads the clock or asserts how long something takes (DEV-130): "today" and "now" are given, and the waiting is counted in rounds.

use super::*;

const TODAY: &str = "2026-12-11";

fn today() -> i64 {
    crate::time::parse_ymd(TODAY).unwrap()
}

/// A path of the vault from its `/` form, built the way the vault builds its own.
fn pb(s: &str) -> PathBuf {
    s.split('/').collect()
}

fn note(path: &str, text: &str, links: &[&str], modified_day: Option<i64>) -> InputNote {
    InputNote { path: pb(path), note: Arc::new(NoteIndex { text: text.into(), resolved: links.iter().map(|l| Some(pb(l))).collect(), ..Default::default() }), modified_day }
}

fn input(notes: Vec<InputNote>) -> Input {
    Input { notes, books: vec!["Adressbuch".into()], today: today() }
}

/// The day `days_ago` days before today, as written in a `date` property.
fn day(days_ago: i64) -> String {
    let (y, m, d) = crate::time::civil_from_days(today() - days_ago);
    format!("{y:04}-{m:02}-{d:02}")
}

fn dated(days_ago: i64) -> String {
    format!("---\ndate: {}\n---\n\nText\n", day(days_ago))
}

fn counts(of: &[(&str, usize)]) -> BTreeMap<String, usize> {
    of.iter().map(|(p, c)| (p.to_string(), *c)).collect()
}

fn made(of: &[(&str, u8)]) -> Assigned {
    Assigned { people: of.iter().map(|(p, i)| (p.to_string(), *i)).collect() }
}

// spec: PPL-007
#[test]
fn ppl_007_a_person_counts_the_distinct_notes_of_the_last_90_days_that_link_to_them() {
    let people = ["Adressbuch/Anna.md", "Adressbuch/Bob.md"].map(|p| note(p, "", &[], None));
    let mut notes: Vec<InputNote> = people.into_iter().collect();
    // Anna: two notes in the window (one links her twice: once), one too old, one of her own that links herself
    notes.push(note("Notes/a.md", &dated(10), &["Adressbuch/Anna.md", "Adressbuch/Anna.md", "Adressbuch/Bob.md"], None));
    notes.push(note("Notes/b.md", &dated(52), &["Adressbuch/Anna.md"], None));
    notes.push(note("Notes/old.md", &dated(91), &["Adressbuch/Anna.md", "Adressbuch/Bob.md"], None));
    notes.push(note("Adressbuch/Self.md", &dated(1), &["Adressbuch/Self.md"], None));
    // a note that is no person is not counted, and a link that resolves to nothing is none
    notes.push(note("Notes/c.md", &dated(3), &["Notes/a.md"], None));
    let found = compute(&input(notes), &Assigned::default(), &Cancel::default()).unwrap();
    // Anna 2, Bob 1: the order of the count is the order of the indices
    assert_eq!(found, made(&[("Adressbuch/Anna.md", 0), ("Adressbuch/Bob.md", 1)]));
}

// spec: PPL-007
#[test]
fn ppl_007_the_date_of_a_note_is_its_date_property_else_the_day_of_its_file_and_the_window_ends_90_days_back_and_today() {
    // (the text of the linking note, the day of its file, whether it counts): one person for each case
    let cases: [(String, Option<i64>, bool); 10] = [
        (dated(WINDOW_DAYS), None, true),
        (dated(WINDOW_DAYS + 1), None, false),
        (dated(0), None, true),
        (dated(-1), None, false),
        // the date property wins over the file time, whichever is newer
        (dated(WINDOW_DAYS + 1), Some(today()), false),
        (dated(5), Some(today() - 500), true),
        // without a date the file time is the date
        ("no front matter".into(), Some(today() - WINDOW_DAYS), true),
        ("no front matter".into(), Some(today() - WINDOW_DAYS - 1), false),
        ("---\ndate: someday\n---\n".into(), Some(today() - 1), true),
        ("no front matter".into(), None, false),
    ];
    let mut notes = vec![];
    for (i, (text, modified, _)) in cases.iter().enumerate() {
        notes.push(note(&format!("Adressbuch/c{i}.md"), "", &[], None));
        notes.push(note(&format!("Notes/n{i}.md"), text, &[&format!("Adressbuch/c{i}.md")], *modified));
    }
    let found = compute(&input(notes), &Assigned::default(), &Cancel::default()).unwrap();
    let counted: Vec<usize> = (0..cases.len()).filter(|i| found.people.contains_key(&format!("Adressbuch/c{i}.md"))).collect();
    let expected: Vec<usize> = (0..cases.len()).filter(|i| cases[*i].2).collect();
    assert_eq!(counted, expected);
}

// spec: PPL-007
#[test]
fn ppl_007_links_in_the_front_matter_and_through_an_alias_count_in_a_real_vault() {
    let d = test_dir::TestDir::new("person-colours-count");
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(d.join(rel).parent().unwrap()).unwrap();
        std::fs::write(d.join(rel), text).unwrap();
    };
    write("Adressbuch/Anna Berg.md", "---\naliases: [Annie]\n---\n\n# Anna\n");
    write("Adressbuch/Bob.md", "---\ntype: person\n---\n\n# Bob\n");
    write("Other/Carl.md", "---\ntype: person\ncolour: red\n---\n\n# Carl\n");
    write("Notes/body.md", &format!("{}\n[[Anna Berg]] and [[Bob]]\n", dated(1).trim_end()));
    write("Notes/alias.md", &format!("{}\n[[Annie]] and [[Carl]]\n", dated(2).trim_end()));
    write("Notes/front.md", &format!("---\ndate: {}\npeople: \"[[Bob]]\"\n---\n\nNothing here\n", day(3)));
    write("Notes/third.md", &format!("{}\n[[Bob]]\n", dated(4).trim_end()));
    let v = Vault::open(&d).unwrap();
    let found = compute(&Input::of(&v, &["Adressbuch".to_string()], today()), &Assigned::default(), &Cancel::default()).unwrap();
    // Bob: the body, the front matter and a third note; Anna: the body and the alias; Carl has an own colour and no slot
    assert_eq!(found, made(&[("Adressbuch/Anna Berg.md", 1), ("Adressbuch/Bob.md", 0)]));
}

// spec: PPL-007
#[test]
fn ppl_007_the_12_most_linked_get_a_colour_and_a_tie_goes_by_name() {
    let mut all = counts(&[]);
    // thirteen people with one note each: the last by name is left out
    for n in 1..=13 {
        all.insert(format!("Adressbuch/p{n:02}.md"), 1);
    }
    let found = assign(&Assigned::default(), &all);
    assert_eq!(found.people.len(), SLOTS);
    assert!(!found.people.contains_key("Adressbuch/p13.md"));
    let mut indices: Vec<u8> = found.people.values().copied().collect();
    indices.sort_unstable();
    assert_eq!(indices, (0..12).collect::<Vec<u8>>(), "every colour of the palette once");
    assert_eq!(found.people["Adressbuch/p01.md"], 0, "newcomers take the free indices in the order of the ranking");
    // more links beat the name; no link, no colour
    all.insert("Adressbuch/p13.md".into(), 5);
    all.insert("Adressbuch/nobody.md".into(), 0);
    let found = assign(&Assigned::default(), &all);
    assert_eq!(found.people["Adressbuch/p13.md"], 0);
    assert!(!found.people.contains_key("Adressbuch/p12.md") && !found.people.contains_key("Adressbuch/nobody.md"));
    // the names are compared in lower case, by the file name
    let mixed = assign(&Assigned::default(), &counts(&[("A/Zed.md", 1), ("B/alma.md", 1)]));
    assert_eq!((mixed.people["B/alma.md"], mixed.people["A/Zed.md"]), (0, 1));
}

// spec: PPL-007
#[test]
fn ppl_007_people_with_an_own_colour_and_notes_that_are_no_person_take_no_slot() {
    let notes = vec![
        note("Adressbuch/Anna.md", "", &[], None),
        note("Adressbuch/Red.md", "---\ncolour: red\n---\n", &[], None),
        note("Adressbuch/Odd.md", "---\ncolour: #12\n---\n", &[], None),
        note("Notes/Plain.md", "", &[], None),
        note("Notes/a.md", &dated(1), &["Adressbuch/Anna.md", "Adressbuch/Red.md", "Adressbuch/Odd.md", "Notes/Plain.md"], None),
    ];
    let found = compute(&input(notes), &Assigned::default(), &Cancel::default()).unwrap();
    // a value that is no colour is no own colour: the person is counted
    assert_eq!(found, made(&[("Adressbuch/Anna.md", 1), ("Adressbuch/Odd.md", 0)]));
}

// spec: PPL-007, JOB-023
#[test]
fn ppl_007_a_cancelled_count_gives_nothing() {
    let notes = vec![note("Adressbuch/Anna.md", "", &[], None), note("Notes/a.md", &dated(1), &["Adressbuch/Anna.md"], None)];
    let stop = Cancel::default();
    assert!(compute(&input(notes), &Assigned::default(), &stop).is_some());
    stop.cancel();
    let notes = vec![note("Adressbuch/Anna.md", "", &[], None)];
    assert_eq!(compute(&input(notes), &Assigned::default(), &stop), None, "looked at between two notes");
}

// spec: PPL-008
#[test]
fn ppl_008_a_person_keeps_the_index_while_among_the_12_and_a_newcomer_takes_the_lowest_free_one() {
    let before = made(&[("a.md", 0), ("b.md", 1), ("c.md", 2)]);
    // b leaves, a and c stay with their indices whatever the order of the counts, d and e come
    let after = assign(&before, &counts(&[("c.md", 9), ("a.md", 4), ("e.md", 3), ("d.md", 3)]));
    assert_eq!(after, made(&[("a.md", 0), ("c.md", 2), ("d.md", 1), ("e.md", 3)]));
    // a person who gets an own colour is not in the counts: the slot is free for the next one
    let after = assign(&after, &counts(&[("c.md", 9), ("e.md", 3), ("d.md", 3), ("f.md", 1)]));
    assert_eq!(after, made(&[("c.md", 2), ("d.md", 1), ("e.md", 3), ("f.md", 0)]));
    // twelve people and a newcomer who beats the last: they take the index of the one who left, nobody else moves
    let twelve: Vec<(String, usize)> = (0..12).map(|i| (format!("p{i:02}.md"), 20 - i)).collect();
    let full = Assigned { people: twelve.iter().enumerate().map(|(i, (p, _))| (p.clone(), i as u8)).collect() };
    let mut next: BTreeMap<String, usize> = twelve.iter().cloned().collect();
    next.insert("new.md".into(), 100);
    next.remove("p07.md");
    let moved = assign(&full, &next);
    assert_eq!(moved.people["new.md"], 7);
    assert!(full.people.iter().filter(|(p, _)| *p != "p07.md").all(|(p, i)| moved.people[p] == *i));
    // nothing changed, nothing moves
    let counted: BTreeMap<String, usize> = full.people.keys().map(|p| (p.clone(), 3)).collect();
    assert_eq!(assign(&full, &counted), full);
}

// spec: PPL-008
#[test]
fn ppl_008_a_cache_that_makes_no_sense_is_not_believed() {
    // an index of 12 or more, and an index two people claim
    let odd = made(&[("a.md", 12), ("b.md", 200), ("c.md", 1), ("d.md", 1)]);
    let found = assign(&odd, &counts(&[("a.md", 4), ("b.md", 3), ("c.md", 2), ("d.md", 1)]));
    let mut indices: Vec<u8> = found.people.values().copied().collect();
    indices.sort_unstable();
    indices.dedup();
    assert_eq!((found.people.len(), indices.len()), (4, 4), "four people, four different indices");
    assert!(found.people.values().all(|i| usize::from(*i) < SLOTS));
    assert_eq!(found.people["c.md"], 1, "the first claim of an index stays");
}

// spec: PPL-008
#[test]
fn ppl_008_the_choice_is_kept_in_the_vaults_shale_folder_and_a_cache_that_cannot_be_read_is_empty() {
    let d = test_dir::TestDir::new("person-colours-cache");
    assert_eq!(file_in(&d), d.join(".shale").join("person-colours.json"));
    assert_eq!(load(&d), Assigned::default(), "no file");
    let a = made(&[("Adressbuch/Anna.md", 4)]);
    save(&d, &a).unwrap();
    assert_eq!(load(&d), a);
    std::fs::write(file_in(&d), "{ nonsense").unwrap();
    assert_eq!(load(&d), Assigned::default(), "a damaged file only loses the stickiness");
    assert_eq!(a.index_of(&pb("Adressbuch/Anna.md")), Some(4));
    assert_eq!(a.index_of(&pb("Adressbuch/Bob.md")), None);
}

// spec: PPL-008
#[test]
fn ppl_008_the_count_runs_in_the_background_the_result_is_kept_and_a_second_state_reads_the_cache() {
    let d = test_dir::TestDir::new("person-colours-tick");
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(d.join(rel).parent().unwrap()).unwrap();
        std::fs::write(d.join(rel), text).unwrap();
    };
    write("Adressbuch/Anna.md", "# Anna\n");
    write("Notes/a.md", &format!("{}\n[[Anna]]\n", dated(1).trim_end()));
    // the vault has a `.shale/` of its own, so that the choice is written (VAULT-033)
    std::fs::create_dir_all(d.join(".shale")).unwrap();
    let v = Vault::open(&d).unwrap();
    let books = vec!["Adressbuch".to_string()];
    let busy = Busy::default();
    let mut state = State::new();
    let now = Instant::now();
    assert!(state.pending(Some(&v), Mode::Auto) && !state.pending(Some(&v), Mode::Set), "a vault not seen yet is counted at once, in auto only");
    let mut rounds = 0;
    loop {
        assert!(state.tick(Some(&v), Mode::Auto, &books, &busy, now, today()).is_empty());
        if state.job.is_none() && state.at.is_some() {
            break;
        }
        rounds += 1;
        assert!(rounds < 10_000, "the count ends");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!busy.is_running(&PERSON_COLOURS), "the task ends with the job");
    assert_eq!(state.assigned, made(&[("Adressbuch/Anna.md", 0)]));
    assert_eq!(load(&d), state.assigned, "written when the count has ended");
    // a window that starts later takes what was kept, and does not count in the setting `set`
    let mut second = State::new();
    assert!(second.tick(Some(&v), Mode::Set, &books, &busy, now, today()).is_empty());
    assert_eq!((second.assigned.clone(), second.job.is_none()), (state.assigned.clone(), true));
    // a deleted cache (Data usage) is forgotten and counted again at once
    second.forget();
    assert_eq!((second.assigned.people.len(), second.due_at(v.generation, now)), (0, true));
}

// spec: PPL-008, NET-016
#[test]
fn ppl_008_in_a_vault_that_another_app_syncs_the_cache_is_outside_the_vault_and_an_export_without_a_window_finds_it() {
    let (d, base) = (test_dir::TestDir::new("person-colours-synced"), test_dir::TestDir::new("person-colours-base"));
    let a = made(&[("Adressbuch/Anna.md", 4)]);
    // a vault that nobody syncs: in the vault
    save(&d, &a).unwrap();
    assert_eq!(load_unplaced(&d, &base), a);
    std::fs::remove_file(file_in(&d)).unwrap();
    // found synced: below the folder of this device, and nothing in the vault
    assert_eq!(crate::device_local::place(&d, true, &base), None);
    let b = made(&[("Adressbuch/Bob.md", 2)]);
    save(&d, &b).unwrap();
    assert!(file_in(&d).starts_with(&*base) && file_in(&d).is_file());
    assert!(!d.join(".shale").join(FILE).exists(), "the names do not travel with the vault");
    assert_eq!(load(&d), b);
    // the command line does not place the vault: it finds the choice by the ID of the vault
    assert_eq!(crate::device_local::place(&d, false, &base), None);
    assert_eq!(load(&d), Assigned::default());
    assert_eq!(load_unplaced(&d, &base), b);
}

// spec: PPL-008
#[test]
fn ppl_008_a_vault_without_a_shale_folder_keeps_the_choice_in_memory_until_it_has_one() {
    let d = test_dir::TestDir::new("person-colours-memory");
    std::fs::write(d.join("Anna.md"), "# Anna\n").unwrap();
    let v = Vault::open(&d).unwrap();
    let mut state = State::new();
    state.assigned = made(&[("Anna.md", 2)]);
    state.root = Some(v.root.clone());
    state.unsaved = true;
    state.generation = v.generation;
    let busy = Busy::default();
    let books = vec![];
    assert!(state.tick(Some(&v), Mode::Set, &books, &busy, Instant::now(), today()).is_empty());
    assert!(!file_in(&d).exists(), "a folder that is only opened gets no .shale/ for the colours");
    std::fs::create_dir_all(d.join(".shale")).unwrap();
    assert!(state.tick(Some(&v), Mode::Set, &books, &busy, Instant::now(), today()).is_empty());
    assert_eq!(load(&d), made(&[("Anna.md", 2)]));
}

// spec: PPL-008
#[test]
fn ppl_008_the_count_is_made_again_only_after_a_change_and_ten_minutes() {
    let mut state = State::new();
    let started = Instant::now();
    assert!(state.due_at(1, started), "a vault not seen yet is counted at once");
    state.generation = 1;
    state.at = Some(started);
    let ten = Duration::from_secs(10 * 60);
    assert_eq!(RECOUNT_AFTER, ten);
    assert!(!state.due_at(1, started + ten + Duration::from_secs(60)), "no change of the vault: nothing to count again");
    assert!(!state.due_at(2, started + Duration::from_secs(60)), "changed, but the last count is younger than ten minutes");
    assert!(!state.due_at(2, started + ten), "ten minutes are not yet more than ten minutes");
    assert!(state.due_at(2, started + ten + Duration::from_secs(1)), "changed and older than ten minutes");
}

// spec: PPL-008
#[test]
fn ppl_008_a_rename_done_in_shale_moves_the_entry_and_a_folder_moves_its_people() {
    let mut state = State::new();
    state.assigned = made(&[("Adressbuch/Anna.md", 3), ("Adressbuch/Bob.md", 5), ("Other/Carl.md", 0)]);
    let gen = state.assigned_gen;
    // Anna is renamed
    let remap = |p: &Path| (p == pb("Adressbuch/Anna.md")).then(|| pb("Adressbuch/Anna Berg.md"));
    assert!(state.moved(remap));
    assert_eq!(state.assigned, made(&[("Adressbuch/Anna Berg.md", 3), ("Adressbuch/Bob.md", 5), ("Other/Carl.md", 0)]));
    assert!(state.unsaved && state.assigned_gen > gen, "saved with the next tick, and the snapshot is made again");
    // the folder is moved
    let remap = |p: &Path| p.strip_prefix("Adressbuch").ok().map(|rest| pb("People").join(rest));
    assert!(state.moved(remap));
    assert_eq!(state.assigned, made(&[("People/Anna Berg.md", 3), ("People/Bob.md", 5), ("Other/Carl.md", 0)]));
    // nothing of it moved: nothing changed
    let gen = state.assigned_gen;
    assert!(!state.moved(|_| None) && state.assigned_gen == gen);
}
