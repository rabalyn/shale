//! The cases of ZAM-089 against the seeded stack, each a function of a [`Mode`] and run twice (EXT-109): in process, and on Linux as the
//! real helper in the sandbox. What a later phase brings (the marks of a vanished or merged ticket, ZAM-042, ZAM-043, and the notes of
//! the people, ZAM-061) is tested here as the add-on is today: the note stays as it was, and the run ends well.

use super::throttle::Throttle;
use super::*;

const TITLE_OLD: &str = "Wiederkehrender Druckerfehler im Lager";
const TITLE_BIG: &str = "Festplatte fileserver01 zu 95% voll";
const TITLE_VPN: &str = "VPN bricht nach 5 Minuten ab";

/// Makes the two tests of a case: `<name>::in_process` and, on Linux, `<name>::in_the_sandbox`. The name carries the spec row.
macro_rules! both {
    ($name:ident, $case:ident) => {
        mod $name {
            use super::*;

            // spec: ZAM-089, EXT-109
            #[test]
            #[ignore = "needs tests/zammad-env/zammad-env.sh up"]
            fn in_process() {
                crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034); the case's `Zammad::start` asks again, which is free
                $case(Mode::InProcess);
            }

            // spec: ZAM-089, EXT-107, EXT-109
            #[cfg(target_os = "linux")]
            #[test]
            #[ignore = "needs tests/zammad-env/zammad-env.sh up and cargo build -p shale-addon-zammad"]
            fn in_the_sandbox() {
                crate::env_lock::hold(); // see `in_process`
                $case(Mode::Sandbox);
            }
        }
    };
}

/// Syncs until `done` is true of the rig (the search index follows a change a few seconds later); the counts of the run that did it.
fn sync_until(rig: &mut EnvRig, what: &str, done: impl Fn(&EnvRig) -> bool) -> SyncCounts {
    let end = Instant::now() + Duration::from_secs(90);
    loop {
        let counts = rig.counts();
        if done(rig) {
            return counts;
        }
        assert!(Instant::now() < end, "gave up waiting for {what}");
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn title_query(title: &str) -> String {
    format!("title:\"{title}\"")
}

// spec: ZAM-088
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_088_the_stack_answers_with_its_seeded_people_and_tickets() {
    let z = Zammad::start();
    // the seed: 22 tickets (and Zammad's own welcome ticket in the group Users, which Julia may not read either), 4 of them in the group
    // Netzwerk, which Julia is not in
    let all = z.admin("GET", "/api/v1/tickets/search?query=state.name%3A*&only_total_count=true", None);
    assert_eq!(all["total_count"], 23, "the seed makes 22 tickets, Zammad one more");
    assert_eq!(z.admin_search(&format!("{ALL} AND (group.name:\"1st Level\" OR group.name:\"2nd Level\")")).len() as u32, READABLE, "Julia sees the tickets of 1st and 2nd Level");
    let groups = z.admin("GET", "/api/v1/groups", None);
    let names: Vec<&str> = groups.as_array().unwrap().iter().filter_map(|g| g["name"].as_str()).collect();
    for g in ["1st Level", "2nd Level", "Netzwerk"] {
        assert!(names.contains(&g), "group {g} in {names:?}");
    }
    let orgs = z.admin("GET", "/api/v1/organizations", None);
    let org_names: Vec<&str> = orgs.as_array().unwrap().iter().filter_map(|o| o["name"].as_str()).collect();
    for o in ["Kunde GmbH", "Stadtwerke Musterstadt", "Beispiel AG"] {
        assert!(org_names.contains(&o), "organisation {o} in {org_names:?}");
    }
}

both!(zam_089_the_seed_run_writes_one_note_per_ticket_with_front_matter_headings_attachments_and_tags, seed_run);

/// The person's heading is the last thing before exactly one check line, and that line is the last line of the note (OWN-003).
fn heading_then_one_line(n: &str) -> bool {
    let lines: Vec<&str> = n.strip_suffix('\n').unwrap_or(n).split('\n').collect();
    let checks = lines.iter().filter(|l| l.starts_with("<!-- shale: check ")).count();
    let [.., heading, blank, last] = &lines[..] else { return false };
    checks == 1 && n.ends_with('\n') && *heading == "## My notes" && blank.is_empty() && last.starts_with("<!-- shale: check 1 ") && last.ends_with(" -->")
}

// spec: ZAM-089, ZAM-031, ZAM-050, ZAM-051, ZAM-053, ZAM-055
fn seed_run(mode: Mode) {
    let z = Zammad::start();
    let mut rig = EnvRig::new(mode, "seed", z.agent_token(), ALL);
    let counts = rig.counts();
    assert_eq!((counts.new, counts.changed, counts.failed), (READABLE, 0, 0), "{counts:?}");
    assert!(counts.lacked.is_empty(), "the agent's token reads users and tags: {counts:?}");
    assert_eq!(rig.all_notes().len() as u32, READABLE, "one note per ticket");
    // the VPN ticket: the front matter, the headings, the tags and its files
    let vpn = z.by_title(TITLE_VPN);
    let n = rig.note(vpn.id);
    assert!(n.starts_with(&format!("---\ntype: zammad-ticket\nzammad-account: {ACCOUNT}\nzammad-id: {}\nzammad-url: {}/#ticket/zoom/{}\nnumber: \"{}\"\ntitle: {TITLE_VPN}\n", vpn.id, server(), vpn.id, vpn.number)), "{n}");
    assert!(n.contains("\ntags: [zammad/vpn, zammad/zertifikat]\n") && n.contains(&format!("\ncustomer: \"{}\"\n", rig.link_to("Max Mustermann"))) && n.contains("\ngroup: ") && n.contains("\nzammad-queries: [env]\n"), "{n}");
    assert!(n.contains(&format!("\n# {TITLE_VPN}\n\n## 1. ")) && n.contains("```zammad-article\nid: ") && heading_then_one_line(&n), "{n}");
    let articles = z.articles(vpn.id);
    assert!(n.contains(&format!("articles: {articles}\n")) && n.matches("\n```zammad-article\n").count() == articles, "one section per article");
    let files = rig.files();
    let log = files.iter().find(|f| f.ends_with("-vpn-client.log")).unwrap_or_else(|| panic!("the log is saved: {files:?}"));
    assert!(std::fs::read_to_string(rig.root.join(log)).unwrap().contains("TLS handshake failed"));
    assert!(n.contains(&format!("[[{log}]]")), "the note links the file: {n}");
    // the note and its files are in the month of the ticket's creation (ZAM-050, ZAM-053)
    let (year, month) = &vpn.month;
    assert!(log.starts_with(&format!("addons/{FOLDER}/data/{year}/{month}/")), "{log}");
    let (path, _) = rig.note_with_path(vpn.id);
    assert!(path.starts_with(&format!("addons/{FOLDER}/{year}/{month}/")), "{path}");
    // the 1.2 MB CSV is under the cap of 25 MB and saved
    assert!(files.iter().any(|f| f.ends_with("-monitoring-export.csv")), "{files:?}");
    // a second run asks for nothing again and writes nothing
    let before = rig.all_notes();
    let again = rig.counts();
    assert_eq!((again.new, again.changed, again.files), (0, 0, 0), "{again:?}");
    assert_eq!(rig.all_notes(), before);
}

both!(zam_089_a_file_over_the_cap_is_not_downloaded_and_the_note_links_back_to_the_ticket, over_the_cap);

// spec: ZAM-089, ZAM-053
fn over_the_cap(mode: Mode) {
    let z = Zammad::start();
    let mut rig = EnvRig::new(mode, "cap", z.agent_token(), &title_query(TITLE_BIG));
    rig.set_account(|a| {
        a.values.insert("max_file_mb".into(), json!(1));
    });
    let counts = rig.counts();
    assert_eq!((counts.new, counts.too_big), (1, 1), "{counts:?}");
    let big = z.by_title(TITLE_BIG);
    let n = rig.note(big.id);
    assert!(n.contains("- Not downloaded: monitoring-export.csv, 1.2 MB, [open in Zammad]("), "{n}");
    assert!(!rig.files().iter().any(|f| f.ends_with("monitoring-export.csv")), "{:?}", rig.files());
}

both!(zam_089_an_incremental_run_rewrites_only_the_changed_note_and_a_new_article_is_appended_with_the_others_byte_identical, incremental);

// spec: ZAM-089, ZAM-032, ZAM-034, ZAM-037
fn incremental(mode: Mode) {
    let z = Zammad::start();
    let (a, b) = z.scratch_pair("incremental");
    let mut rig = EnvRig::new(mode, "incremental", z.agent_token(), SCRATCH_QUERY);
    let counts = rig.counts();
    assert_eq!((counts.new, counts.failed), (2, 0), "{counts:?}");
    let (note_a, note_b) = (rig.note(a.id), rig.note(b.id));
    // nothing changed: nothing is fetched or written
    let counts = rig.counts();
    assert_eq!((counts.new, counts.changed, counts.unchanged), (0, 0, 2), "{counts:?}");
    // a new article on b only
    z.admin("POST", "/api/v1/ticket_articles", Some(json!({"ticket_id": b.id, "subject": "Nachtrag", "body": "Ein Nachtrag zum Ticket.", "type": "note", "internal": true, "content_type": "text/plain"})));
    let counts = sync_until(&mut rig, "the new article in the note", |r| r.note(b.id).contains("articles: 2\n"));
    assert_eq!((counts.new, counts.changed, counts.unchanged), (0, 1, 1), "{counts:?}");
    assert_eq!(rig.note(a.id), note_a, "the other note is the same bytes");
    let after = rig.note(b.id);
    let first = note_b.split("\n\n## My notes").next().unwrap();
    assert!(after.contains(first.split("\n\n## 1. ").nth(1).unwrap()), "the first article is untouched");
    assert!(after.contains("\n\n## 2. ") && after.contains("Ein Nachtrag zum Ticket.\n\n## My notes\n") && heading_then_one_line(&after), "{after}");
}

both!(zam_089_a_state_title_tag_and_owner_change_in_zammad_reaches_the_note, fields_change);

// spec: ZAM-089, ZAM-037, ZAM-055, ZAM-040
fn fields_change(mode: Mode) {
    let z = Zammad::start();
    let (a, _b) = z.scratch_pair("fields");
    let mut rig = EnvRig::new(mode, "fields", z.agent_token(), SCRATCH_QUERY);
    rig.counts();
    let note = rig.note(a.id);
    assert!(note.contains("state: ") && !note.contains("\nowner: ") && !note.contains("zammad/env-tag"), "{note}");
    let names_before: Vec<String> = rig.all_notes().into_keys().collect();
    let julia = z.user_id("j.agent@example.com");
    z.admin("PUT", &format!("/api/v1/tickets/{}", a.id), Some(json!({"title": format!("{} (neu betitelt)", a.title), "state": "closed", "owner_id": julia})));
    z.admin("POST", "/api/v1/tags/add", Some(json!({"item": "env tag", "object": "Ticket", "o_id": a.id})));
    let counts = sync_until(&mut rig, "the changes in the note", |r| r.note(a.id).contains("\nstate: closed\n"));
    assert_eq!((counts.changed, counts.failed), (1, 0), "{counts:?}");
    let now = rig.note(a.id);
    assert!(now.contains(&format!("\nowner: \"{}\"\n", rig.link_to("Julia Agent"))) && now.contains("\ntags: [zammad/env-tag]\n"), "{now}");
    assert!(now.contains(&format!("\ntitle: {} (neu betitelt)\n", a.title)) && now.contains(&format!("\n# {} (neu betitelt)\n", a.title)), "{now}");
    assert!(now.contains("\nclosed: "), "the closing time follows: {now}");
    assert_eq!(rig.all_notes().into_keys().collect::<Vec<_>>(), names_before, "the file name is frozen at creation");
    // and back: the owner is gone and the tag too
    z.admin("PUT", &format!("/api/v1/tickets/{}", a.id), Some(json!({"state": "open", "owner_id": 1})));
    z.admin("DELETE", "/api/v1/tags/remove", Some(json!({"item": "env tag", "object": "Ticket", "o_id": a.id})));
    sync_until(&mut rig, "the changes back in the note", |r| r.note(a.id).contains("\nstate: open\n"));
    let back = rig.note(a.id);
    assert!(!back.contains("\nowner: ") && !back.contains("zammad/"), "{back}");
}

both!(zam_089_a_ticket_that_left_its_query_is_kept_and_not_marked_and_not_deleted, left_its_query);

// spec: ZAM-089, ZAM-017, ZAM-042
fn left_its_query(mode: Mode) {
    let z = Zammad::start();
    let (a, b) = z.scratch_pair("leaves");
    let mut rig = EnvRig::new(mode, "leaves", z.agent_token(), SCRATCH_QUERY);
    rig.counts();
    let kept = rig.note(a.id);
    // a is renamed so that the query no longer finds it
    z.admin("PUT", &format!("/api/v1/tickets/{}", a.id), Some(json!({"title": "Umbenannt, ohne das Wort der Abfrage"})));
    wait_until("the index to forget the ticket for the query", || (!z.admin_search(SCRATCH_QUERY).contains(&a.id)).then_some(()));
    let counts = rig.counts();
    assert_eq!((counts.new, counts.changed, counts.failed, counts.gone), (0, 0, 0, 0), "{counts:?}");
    assert_eq!(rig.note(a.id), kept, "the note stays as it was: kept, not marked as removed");
    assert!(!kept.contains("zammad-removed") && rig.note(b.id).contains("zammad-id"), "and the other one is there too");
    assert_eq!(rig.all_notes().len(), 2);
}

both!(zam_089_a_ticket_deleted_in_zammad_keeps_its_note_and_the_run_ends_well, deleted_ticket);

// spec: ZAM-089, ZAM-042, ZAM-036
fn deleted_ticket(mode: Mode) {
    let z = Zammad::start();
    let (a, b) = z.scratch_pair("vanishes");
    let mut rig = EnvRig::new(mode, "vanishes", z.agent_token(), SCRATCH_QUERY);
    rig.counts();
    let kept = rig.note(a.id);
    z.admin("DELETE", &format!("/api/v1/tickets/{}", a.id), None);
    wait_until("the index to forget the deleted ticket", || (!z.admin_search(SCRATCH_QUERY).contains(&a.id)).then_some(()));
    // the run never deletes a note (ZAM-036); the mark of a vanished ticket comes with ZAM-042
    let counts = rig.counts();
    assert_eq!((counts.new, counts.changed, counts.failed), (0, 0, 0), "{counts:?}");
    assert_eq!(rig.note(a.id), kept, "the note of the deleted ticket is as it was");
    assert!(rig.note(b.id).contains("zammad-id"), "the other note is there");
    assert_eq!(rig.all_notes().len(), 2);
}

both!(zam_089_a_merged_ticket_keeps_its_note_and_the_target_gets_the_merged_articles, merged_ticket);

// spec: ZAM-089, ZAM-043
fn merged_ticket(mode: Mode) {
    let z = Zammad::start();
    let (source, target) = z.scratch_pair("merge");
    let mut rig = EnvRig::new(mode, "merge", z.agent_token(), SCRATCH_QUERY);
    rig.counts();
    assert!(rig.note(target.id).contains("articles: 1\n"));
    // Zammad 7.2 takes the number of the target and not its id, and answers 200 with `"result": "failed"` for a wrong one
    let merged = z.admin("PUT", &format!("/api/v1/ticket_merge/{}/{}", source.id, target.number), None);
    assert_eq!(merged["result"], "success", "{merged}");
    // the articles of the source moved into the target; the source keeps its note (the link to the target comes with ZAM-043)
    sync_until(&mut rig, "the merged articles in the note of the target", |r| r.note(target.id).contains("articles: 2\n"));
    sync_until(&mut rig, "the state of the source in its note", |r| r.note(source.id).contains("\nstate: merged\n"));
    assert!(!rig.note(source.id).contains("zammad-removed"), "a merged ticket is not a removed one");
    assert_eq!(rig.all_notes().len(), 2);
}

both!(zam_089_a_ticket_older_than_six_months_that_gets_a_new_article_is_found_and_updated, old_ticket_new_article);

// spec: ZAM-089, ZAM-040
fn old_ticket_new_article(mode: Mode) {
    let z = Zammad::start();
    let mut rig = EnvRig::new(mode, "old", z.agent_token(), &title_query(TITLE_OLD));
    let counts = rig.counts();
    assert_eq!((counts.new, counts.failed), (1, 0), "{counts:?}");
    let old = z.by_title(TITLE_OLD);
    let note = rig.note(old.id);
    let articles_before = note.matches("\n```zammad-article\n").count();
    let marker = format!("Neue Rückmeldung {}", now());
    z.admin("POST", "/api/v1/ticket_articles", Some(json!({"ticket_id": old.id, "subject": "Rückmeldung", "body": marker, "type": "note", "internal": true, "content_type": "text/plain"})));
    let counts = sync_until(&mut rig, "the new article in the note", |r| r.note(old.id).contains(&marker));
    assert_eq!((counts.new, counts.changed), (0, 1), "{counts:?}");
    let after = rig.note(old.id);
    assert_eq!(after.matches("\n```zammad-article\n").count(), articles_before + 1);
    assert!(after.contains(&format!("{marker}\n\n## My notes\n")) && heading_then_one_line(&after), "{after}");
}

both!(zam_089_the_six_month_window_syncs_exactly_the_tickets_updated_inside_it_and_keeps_the_old_one_that_was_reopened, six_month_window);

// spec: ZAM-089, ZAM-049
fn six_month_window(mode: Mode) {
    use std::collections::BTreeSet;
    let z = Zammad::start();
    let mut rig = EnvRig::new(mode, "window", z.agent_token(), ALL);
    rig.app.set_horizon(shale_addon_zammad::ID, Some(6));
    // what is inside the window, from the database record of each ticket (GET /tickets/<id>), not from a search with `updated_at`: the add-on
    // asks the search for the range, so the search is not an independent witness (ZAM-124)
    let ids = z.admin_search(&format!("{ALL} AND (group.name:\"1st Level\" OR group.name:\"2nd Level\")"));
    assert_eq!(ids.len() as u32, READABLE, "{ids:?}");
    let updated: Vec<(u64, i64)> = ids
        .iter()
        .map(|id| {
            let t = z.admin("GET", &format!("/api/v1/tickets/{id}"), None);
            (*id, shale_addon_zammad::clock::parse_iso_utc(t["updated_at"].as_str().expect("an updated_at")).expect("a time"))
        })
        .collect();
    let (before, counts, after) = (now(), rig.counts(), now());
    // (the run takes its own time: a ticket within the seconds between `before` and `after` of the edge may go either way)
    let sure_in: BTreeSet<u64> = updated.iter().filter(|(_, u)| *u >= shale_addon_zammad::clock::months_before(after, 6)).map(|(id, _)| *id).collect();
    let maybe_in: BTreeSet<u64> = updated.iter().filter(|(_, u)| *u >= shale_addon_zammad::clock::months_before(before, 6)).map(|(id, _)| *id).collect();
    let written: BTreeSet<u64> = rig.all_notes().values().filter_map(|n| n.lines().find_map(|l| l.strip_prefix("zammad-id: ")).and_then(|v| v.trim().parse().ok())).collect();
    let dates: Vec<String> = updated.iter().map(|(id, u)| format!("{id}: {}", shale_addon_zammad::clock::iso_utc(*u))).collect();
    assert_eq!((counts.failed, counts.skipped), (0, 0), "{counts:?}");
    assert!(
        sure_in.is_subset(&written) && written.is_subset(&maybe_in),
        "the notes are the tickets inside 6 months. inside: {sure_in:?}, notes: {written:?}, cutoff {} for {dates:?}",
        shale_addon_zammad::clock::iso_utc(shale_addon_zammad::clock::months_before(before, 6))
    );
    assert!(!written.is_empty() && written.len() < ids.len(), "the seed has tickets outside the window, and some inside: {} of {} in, {dates:?}", written.len(), ids.len());
    assert_eq!(counts.new as usize, written.len(), "{counts:?}");
    // the ticket made 9 months ago and reopened since is in the window by its last change
    let old = z.by_title(TITLE_OLD);
    assert!(written.contains(&old.id) && rig.note(old.id).contains(&format!("zammad-id: {}\n", old.id)), "the reopened old ticket is in: {written:?}");
}

both!(zam_089_the_people_of_a_ticket_are_named_in_its_note_from_what_the_token_may_read, people);

// spec: ZAM-089, ZAM-008
fn people(mode: Mode) {
    let z = Zammad::start();
    let mut rig = EnvRig::new(mode, "people", z.agent_token(), &title_query(TITLE_VPN));
    let counts = rig.counts();
    assert_eq!((counts.new, counts.failed), (1, 0), "{counts:?}");
    assert!(counts.lacked.is_empty(), "the agent's token reads other users: {counts:?}");
    let note = rig.note(z.by_title(TITLE_VPN).id);
    // the people are links to the notes of the contacts (ZAM-056): the add-on proposes the contacts, the host writes the links
    let (max, julia, admin) = (rig.link_to("Max Mustermann"), rig.link_to("Julia Agent"), rig.link_to("Archive Admin"));
    assert!(note.contains(&format!("\ncustomer: \"{max}\"\n")) && note.contains(&format!("\nowner: \"{julia}\"\n")), "{note}");
    let line = note.lines().find(|l| l.starts_with("people: ")).unwrap_or_else(|| panic!("no people: {note}"));
    assert!(line.contains(&max) && line.contains(&julia) && line.contains(&admin), "{line}");
    // the system address of the mails is no user of Zammad that the token knows: text and no link
    assert!(line.contains(", Support]") && !rig.contact_names().iter().any(|n| n == "Support"), "{line} {:?}", rig.contact_names());
    let contact = rig.contact("Julia Agent");
    assert!(contact.contains("type: person\nsource: zammad\n") && contact.contains("j.agent@example.com"), "{contact}");
}

both!(zam_089_a_throttled_run_goes_through_and_a_run_that_is_refused_for_good_fails_and_writes_nothing, throttled);

// spec: ZAM-089, ZAM-006, ZAM-032
fn throttled(mode: Mode) {
    let z = Zammad::start();
    // one refusal: waited out, the run is complete
    let proxy = Throttle::start(1, None);
    let mut rig = EnvRig::new(mode, "throttle", z.agent_token(), &title_query(TITLE_OLD));
    rig.set_account(|a| a.url = proxy.address());
    let counts = rig.counts();
    assert_eq!((counts.new, counts.failed), (1, 0), "{counts:?}");
    assert_eq!(proxy.refused.load(std::sync::atomic::Ordering::SeqCst), 1);
    // refused for good: nothing is written and no sync point is kept
    let proxy = Throttle::start(usize::MAX, Some("1"));
    let mut rig = EnvRig::new(mode, "refused", z.agent_token(), &title_query(TITLE_OLD));
    rig.set_account(|a| a.url = proxy.address());
    let done = rig.sync();
    assert!(matches!(&done.outcome, Outcome::Failed(why) if why.contains("429")), "{:?}", done.outcome);
    assert!(rig.all_notes().is_empty());
    assert_eq!(proxy.forwarded.load(std::sync::atomic::Ordering::SeqCst), 0);
    // no partial run was recorded: the stack itself then gives the whole seed
    rig.set_account(|a| a.url = server());
    let counts = rig.counts();
    assert_eq!((counts.new, counts.failed), (1, 0), "{counts:?}");
}

both!(zam_089_a_wrong_token_fails_the_run_and_a_token_without_ticket_agent_finds_nothing, tokens_refused);

// spec: ZAM-089, ZAM-002
fn tokens_refused(mode: Mode) {
    let z = Zammad::start();
    // a token the server does not know: the run fails and says what the token needs
    let mut rig = EnvRig::new(mode, "wrong", "0123456789abcdef", ALL);
    let done = rig.sync();
    assert!(matches!(&done.outcome, Outcome::Failed(why) if why.contains("ticket.agent")), "{:?}", done.outcome);
    assert!(rig.all_notes().is_empty());
    // the agent's token WITHOUT the permission `ticket.agent`: a search is no error, it finds nothing
    let mut rig = EnvRig::new(mode, "noagent", z.noagent_token(), ALL);
    let counts = rig.counts();
    assert_eq!((counts.new, counts.changed, counts.failed), (0, 0, 0), "{counts:?}");
    assert!(rig.all_notes().is_empty(), "nothing is written for a token that sees no ticket");
}

both!(zam_089_every_note_has_the_type_of_its_ticket_state_from_the_ticket_states_the_agent_may_read, state_types);

// spec: ZAM-089, ZAM-059
fn state_types(mode: Mode) {
    let z = Zammad::start();
    // the agent's token may read the list of the states, and every state has a type of the six that ZAM-059 maps
    let (status, states) = admin_call(z.agent_token(), "GET", "/api/v1/ticket_states", None).expect("the list of the states is asked for");
    assert_eq!(status, 200, "an agent token reads ticket_states: {states}");
    let list = states.as_array().expect("a list of states");
    assert!(list.len() >= 6, "{states}");
    assert!(list.iter().all(|s| s["id"].is_u64() && s["name"].is_string() && (1..=6).contains(&s["state_type_id"].as_u64().unwrap_or(0))), "{states}");
    // the types as Zammad documents them, by the name of its own states
    let expected = |name: &str| match name {
        "new" | "open" => Some("open"),
        "pending reminder" | "pending close" => Some("pending"),
        "closed" | "merged" => Some("closed"),
        _ => None,
    };
    let mut rig = EnvRig::new(mode, "statetype", z.agent_token(), ALL);
    let counts = rig.counts();
    assert_eq!((counts.new, counts.failed), (READABLE, 0), "{counts:?}");
    let mut seen = std::collections::BTreeSet::new();
    for (path, text) in rig.all_notes() {
        let line = |key: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{key}: "))).map(str::to_string);
        let (state, kind) = (line("state").unwrap_or_else(|| panic!("{path} has no state")), line("zammad-state-type"));
        // compared with the ticket as the API has it: its state id leads to the type in the list
        let id: u64 = line("zammad-id").and_then(|i| i.parse().ok()).expect("a ticket id");
        let ticket = z.admin("GET", &format!("/api/v1/tickets/{id}?expand=true"), None);
        let by_list = list.iter().find(|s| s["id"] == ticket["state_id"]).and_then(|s| s["state_type_id"].as_u64()).and_then(shale_addon_zammad::state_type::type_name);
        assert_eq!(kind.as_deref(), by_list, "{path}: state {state}");
        if let Some(want) = expected(&state) {
            assert_eq!(kind.as_deref(), Some(want), "{path}: state {state}");
        }
        seen.extend(kind);
    }
    assert!(seen.contains("open") && seen.contains("closed"), "the seed has open and closed tickets: {seen:?}");
    // the full run is done: nothing is proposed again
    let again = rig.counts();
    assert_eq!((again.new, again.changed), (0, 0), "{again:?}");
}

both!(zam_123_the_data_the_tree_view_needs_is_in_the_notes_of_a_real_zammad, view_data);

// spec: ZAM-089, ZAM-123
fn view_data(mode: Mode) {
    use crate::addon_ui::filters::model::{declared_of, via_values, Spec};
    use crate::addon_ui::tree::item::{fields_of, StateType};
    use crate::markdown::front_matter_values;
    let z = Zammad::start();
    let manifest: shale_source_protocol::Manifest = toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the Zammad add-on");
    let spec = Spec::of(manifest.note_layout.as_ref().expect("the ticket layout")).expect("the view of the tickets");
    let department = &spec.view.filters[3];
    assert!(department.via.is_some(), "the fourth filter is the department through the customer");
    let mut rig = EnvRig::new(mode, "viewdata", z.agent_token(), ALL);
    let counts = rig.counts();
    assert_eq!((counts.new, counts.failed), (READABLE, 0), "{counts:?}");
    let contacts = rig.contacts();
    assert!(!contacts.is_empty(), "the people the tickets name have notes");
    // every note, read the way the host's tree reads it: group, creation, state and its type, and a customer link that leads to a contact note
    for (path, text) in rig.all_notes() {
        let values = front_matter_values(&text);
        let f = fields_of(&spec.view, &values);
        assert!(!f.group.is_empty(), "{path}: no group\n{text}");
        assert!(f.date.is_some(), "{path}: no readable creation date\n{text}");
        assert!(!f.state.is_empty() && f.state_type != StateType::Unknown, "{path}: state {:?} of type {:?}", f.state, f.state_type);
        let (declared, links) = declared_of(&spec, &values);
        assert!(!declared[0].is_empty(), "{path}: no person");
        let target = links[3].clone().unwrap_or_else(|| panic!("{path}: the customer is no link\n{text}"));
        let (_, contact) = contacts.iter().find(|(p, _)| p.strip_suffix(".md") == Some(target.as_str())).unwrap_or_else(|| panic!("{path}: the customer link {target} leads to no contact note: {:?}", contacts.keys()));
        assert!(contact.contains("\nzammad-user-id: "), "{path}: {target} is a contact note of the add-on");
        assert_eq!(via_values(department, &front_matter_values(contact)).len(), 1, "{path}: the customer's contact note has a department\n{contact}");
    }
    // the VPN ticket: Max Mustermann of the department Einkauf, in the group 2nd Level
    let n = rig.note(z.by_title(TITLE_VPN).id);
    let values = front_matter_values(&n);
    assert_eq!(fields_of(&spec.view, &values).group, ["2nd Level"]);
    let (declared, links) = declared_of(&spec, &values);
    assert!(declared[0].contains(&"Max Mustermann".to_string()) && declared[2] == ["vpn", "zertifikat"], "{declared:?}");
    let (_, contact) = contacts.iter().find(|(p, _)| p.strip_suffix(".md") == links[3].as_deref()).expect("the customer's contact note");
    assert_eq!(via_values(department, &front_matter_values(contact)), ["Einkauf"]);
    // a pending ticket has the type pending (the seed has none: a scratch ticket is put in a pending state)
    let (a, _b) = z.scratch_pair("viewdata");
    let mut scratch = EnvRig::new(mode, "viewdata-pending", z.agent_token(), SCRATCH_QUERY);
    scratch.counts();
    z.admin("PUT", &format!("/api/v1/tickets/{}", a.id), Some(json!({"state": "pending reminder", "pending_time": "2099-01-01T08:00:00Z"})));
    sync_until(&mut scratch, "the pending state in the note", |r| r.note(a.id).contains("\nzammad-state-type: pending\n"));
    let f = fields_of(&spec.view, &front_matter_values(&scratch.note(a.id)));
    assert_eq!((f.state.as_str(), f.state_type), ("pending reminder", StateType::Pending));
}
