//! The merge of a person or group note by its properties, on the bytes of the three versions (SYNC-130 to SYNC-136). What the sync does with the answer is tested in
//! `people_sync_tests`, many notes and devices in `random_people_tests`.

use super::people_merge::{merge, properties_changed, reads_clearly, Outcome, FAULT};

fn note(front: &str, body: &str) -> String {
    format!("---\n{front}---\n{body}")
}

fn person(front: &str) -> String {
    note(front, "Notes.\n")
}

fn run(base: &str, ours: &str, theirs: &str) -> Outcome {
    merge(base.as_bytes(), ours.as_bytes(), theirs.as_bytes())
}

/// The merged text and the keys that differ; panics on anything else.
fn merged(base: &str, ours: &str, theirs: &str) -> (String, Vec<String>) {
    match run(base, ours, theirs) {
        Outcome::Merged { bytes, differ, .. } => (String::from_utf8(bytes).unwrap(), differ),
        other => panic!("not merged: {other:?}\n{ours}\n{theirs}"),
    }
}

/// The merged text, nothing differing.
fn clean(base: &str, ours: &str, theirs: &str) -> String {
    let (text, differ) = merged(base, ours, theirs);
    assert!(differ.is_empty(), "{differ:?} {text}");
    text
}

fn refused(base: &str, ours: &str, theirs: &str) -> Vec<String> {
    match run(base, ours, theirs) {
        Outcome::Refused { differ } => differ,
        other => panic!("merged or not looked at: {other:?}\n{base}\n{ours}\n{theirs}"),
    }
}

// spec: SYNC-130
#[test]
fn sync_130_only_a_person_or_a_group_note_in_all_three_versions_is_merged() {
    let a = person("aliases: [Ann]\n");
    // no properties in one of the three: not this merge's business
    for (b, o, t) in [("Ann\n", a.as_str(), a.as_str()), (&a, "Ann\n", &a), (&a, &a, "Ann\n"), (&a, "---\nunclosed\n", &a)] {
        assert_eq!(run(b, o, t), Outcome::Other, "{b:?} {o:?} {t:?}");
    }
    // a group on one side, a person on the other: no guess
    let group = person("type: group\nmembers: []\n");
    for (b, o, t) in [(&a, &group, &a), (&a, &a, &group), (&group, &a, &group)] {
        assert_eq!(refused(b, o, t), ["type"]);
    }
    // all three a group: merged
    let ours = person("type: group\nmembers:\n  - '[[Ann]]'\n");
    let theirs = person("type: group\nmembers:\n  - '[[Bert]]'\n");
    assert_eq!(clean(&group, &ours, &theirs), person("type: group\nmembers:\n  - '[[Bert]]'\n  - '[[Ann]]'\n"));
}

// spec: SYNC-131
#[test]
fn sync_131_every_key_is_merged_three_way_from_the_common_version() {
    let base = person("title: Dr\ncity: Ulm\nshoe: 40\nold: x\n");
    let ours = person("title: Prof\ncity: Ulm\nshoe: 40\nold: x\nnick: Annie\n");
    let theirs = person("title: Dr\ncity: Bonn\nshoe: 40\nbirthday: 1980-01-02\n");
    // ours changed `title` and added `nick`, theirs changed `city`, removed `old` and added `birthday`
    assert_eq!(clean(&base, &ours, &theirs), person("title: Prof\ncity: Bonn\nshoe: 40\nbirthday: 1980-01-02\nnick: Annie\n"));
    // removed by one side and unchanged by the other: removed; removed against changed: the changed value
    let gone = person("city: Ulm\nshoe: 40\nold: x\n");
    let changed = person("title: Prof\ncity: Ulm\nshoe: 40\nold: x\n");
    assert_eq!(clean(&base, &gone, &base), gone);
    assert_eq!(clean(&base, &base, &gone), gone);
    assert_eq!(clean(&base, &gone, &changed), changed);
    assert_eq!(clean(&base, &changed, &gone), person("city: Ulm\nshoe: 40\nold: x\ntitle: Prof\n"));
    // both made the same change: once
    assert_eq!(clean(&base, &changed, &changed), changed);
}

// spec: SYNC-132
#[test]
fn sync_132_lists_are_sets_and_an_entry_is_told_by_what_it_names() {
    let list = |entries: &[&str]| person(&format!("emails:\n{}", entries.iter().map(|e| format!("  - {e}\n")).collect::<String>()));
    let base = list(&["a@x.de", "b@x.de"]);
    // what one side removed is removed, what either added is added; the server's order, then this device's additions
    let ours = list(&["b@x.de", "c@x.de"]);
    let theirs = list(&["d@x.de", "a@x.de", "b@x.de"]);
    assert_eq!(clean(&base, &ours, &theirs), list(&["d@x.de", "b@x.de", "c@x.de"]));
    // an address is the same in capitals; the changed spelling wins over the old one
    assert_eq!(clean(&base, &list(&["A@X.de", "b@x.de"]), &list(&["a@x.de", "b@x.de", "c@x.de"])), list(&["A@X.de", "b@x.de", "c@x.de"]));
    assert_eq!(clean(&base, &list(&["a@x.de", "b@x.de", "n@x.de"]), &list(&["a@x.de", "b@x.de", "N@X.DE"])), list(&["a@x.de", "b@x.de", "N@X.DE"]));
    // a single value is a list of one
    assert_eq!(clean(&person("phones: 1\n"), &person("phones: [1, 2]\n"), &person("phones: [1, 3]\n")), person("phones: [1, 3, 2]\n"));
    // links: the same note written with and without its folder is one entry
    let links = |entries: &[&str]| person(&format!("links:\n{}", entries.iter().map(|e| format!("  - \"{e}\"\n")).collect::<String>()));
    assert_eq!(clean(&links(&[]), &links(&["[[Anna]]"]), &links(&["[[Adressbuch/Anna]]"])), links(&["[[Adressbuch/Anna]]"]));
    // two notes of one name in two folders stay two
    assert_eq!(clean(&links(&["[[a/Anna]]"]), &links(&["[[a/Anna]]", "[[b/Anna]]"]), &links(&["[[a/Anna]]", "[[Bert]]"])), links(&["[[a/Anna]]", "[[Bert]]", "[[b/Anna]]"]));
}

// spec: SYNC-132
#[test]
fn sync_132_identities_are_told_by_source_account_and_id_and_the_later_synced_one_wins() {
    let ids = |entries: &[(&str, &str)]| person(&format!("identities:\n{}", entries.iter().map(|(id, at)| format!("  - source: zammad\n    account: home\n    id: {id}\n    synced: {at}\n")).collect::<String>()));
    let base = ids(&[("1", "2026-01-01")]);
    let older = ids(&[("1", "2026-02-01"), ("2", "2026-02-01")]);
    let newer = ids(&[("1", "2026-03-01")]);
    let want = ids(&[("1", "2026-03-01"), ("2", "2026-02-01")]);
    assert_eq!(clean(&base, &older, &newer), want);
    assert_eq!(clean(&base, &newer, &older), want);
    // a tie: the server's
    let mine = base.replace("synced: 2026-01-01", "synced: 2026-02-02\n    url: mine");
    let theirs = base.replace("synced: 2026-01-01", "synced: 2026-02-02\n    url: theirs");
    assert_eq!(clean(&base, &mine, &theirs), theirs);
    // the same identity twice in one note: not clear
    refused(&base, &ids(&[("1", "2026-02-01"), ("1", "2026-02-02")]), &newer);
    // an entry that names no identity: not clear
    refused(&base, &person("identities:\n  - source: zammad\n"), &newer);
}

// spec: SYNC-133
#[test]
fn sync_133_a_field_set_differently_keeps_the_servers_value_and_names_it() {
    let base = person("Title: Dr\ncity: Ulm\n");
    let ours = person("Title: Prof\ncity: Ulm\nnick: a\n");
    let theirs = person("Title: Mag\ncity: Bonn\nnick: b\n");
    let (text, differ) = merged(&base, &ours, &theirs);
    assert_eq!(text, theirs);
    assert_eq!(differ, ["Title", "nick"]);
    // the other way round the other value is the server's: the first on the server stays
    let (text, _) = merged(&base, &theirs, &ours);
    assert_eq!(text, ours.replace("city: Ulm", "city: Bonn"));
}

// spec: SYNC-133
#[test]
fn sync_133_two_aliases_of_one_link_keep_the_servers_and_name_the_key() {
    let list = |alias: &str| person(&format!("members:\n  - '[[Ann{alias}]]'\n"));
    // the break: let `links_differ` answer false
    for (base, ours, theirs) in [("", "|Annie", "|Boss"), ("|A", "|Annie", "|Boss"), ("", "#Work", "|Boss")] {
        assert_eq!(merged(&list(base), &list(ours), &list(theirs)), (list(theirs), vec!["members".to_string()]), "{base} {ours} {theirs}");
    }
    // one side only, or the same on both: nothing to tell
    assert_eq!(clean(&list(""), &list("|Annie"), &list("")), list("|Annie"));
    assert_eq!(clean(&list(""), &list(""), &list("|Boss")), list("|Boss"));
    assert_eq!(clean(&list(""), &list("|Annie"), &list("|Annie")), list("|Annie"));
}

// spec: SYNC-134
#[test]
fn sync_134_created_is_the_earliest_and_the_other_stamps_the_latest() {
    let at = |c: &str, m: &str| person(&format!("created: {c}\nmodified: {m}\n"));
    let base = at("2026-01-05", "2026-01-05");
    let a = at("2026-01-03T10:00:00", "2026-02-01T09:00:00");
    let b = at("2026-01-04T10:00:00", "2026-03-01T09:00:00");
    let want = at("2026-01-03T10:00:00", "2026-03-01T09:00:00");
    assert_eq!(clean(&base, &a, &b), want);
    assert_eq!(clean(&base, &b, &a), want);
    // time zones are read: 11:00+02:00 is before 10:00Z
    let z = |v: &str| person(&format!("updated: {v}\n"));
    assert_eq!(clean(&z("2026-01-01T00:00:00Z"), &z("2026-01-02T11:00:00+02:00"), &z("2026-01-02T10:00:00Z")), z("2026-01-02T10:00:00Z"));
    assert_eq!(clean(&z("2026-01-01T00:00:00Z"), &z("2026-01-02T10:00:00Z"), &z("2026-01-02T11:00:00+02:00")), z("2026-01-02T10:00:00Z"));
    // what cannot be compared is a value like any other: the server's, and ours is kept
    let (text, differ) = merged(&z("2026-01-01"), &z("yesterday"), &z("2026-01-02"));
    assert_eq!((text, differ), (z("2026-01-02"), vec!["updated".to_string()]));
    let (_, differ) = merged(&z("2026-01-01"), &z("2026-01-02T10:00:00"), &z("2026-01-02T10:00:00Z"));
    assert_eq!(differ, ["updated"]);
}

// spec: SYNC-134
#[test]
fn sync_134_the_keys_of_one_source_are_taken_together_and_never_make_a_copy() {
    let at = |synced: &str, id: &str, org: &str| person(&format!("synced: {synced}\nzammad-id: {id}\nzammad-org: {org}\n"));
    let base = at("2026-01-01", "1", "old");
    let older = at("2026-02-01", "2", "old");
    let newer = at("2026-03-01", "1", "new");
    // from the side that synced later, all of them (no mix of the two)
    assert_eq!(clean(&base, &older, &newer), newer);
    assert_eq!(clean(&base, &newer, &older), newer);
    // a tie: the server's
    let one = at("2026-02-01", "3", "x");
    let two = at("2026-02-01", "4", "y");
    assert_eq!(clean(&base, &one, &two), two);
    // one side left them alone: the other's, however old
    assert_eq!(clean(&base, &at("2025-01-01", "9", "z"), &base), at("2026-01-01", "9", "z"));
    // a side without them gives way to the side with them
    let without = person("synced: 2026-05-01\n");
    assert_eq!(clean(&person("synced: 2026-01-01\n"), &without, &older), older.replace("2026-02-01", "2026-05-01"));
}

// spec: SYNC-134, SYNC-131
#[test]
fn sync_134_an_update_of_a_source_never_brings_back_what_was_forgotten() {
    let ids = "identities:\n  - source: zammad\n    account: home\n    id: 7\n    synced: 2026-01-01\n";
    let base = person(&format!("{ids}zammad-id: 7\nzammad-org: Acme\n"));
    let forgotten = person("");
    let updated = base.replace("synced: 2026-01-01", "synced: 2026-09-01").replace("Acme", "Bcme");
    for (ours, theirs) in [(&forgotten, &updated), (&updated, &forgotten)] {
        let text = clean(&base, ours, theirs);
        assert!(!text.contains("zammad") && !text.contains("identities"), "{text}");
    }
    // anonymized: the source's keys stay as the anonymizing side has them
    let anonymized = person("zammad-anonymized: 2026-02-01\n");
    for (ours, theirs) in [(&anonymized, &updated), (&updated, &anonymized)] {
        let text = clean(&base, ours, theirs);
        assert!(text.contains("zammad-anonymized") && !text.contains("zammad-org") && !text.contains("zammad-id") && !text.contains("identities"), "{text}");
    }
    // both removed something of the source: neither side's removal is undone
    let half = person(&format!("{ids}zammad-id: 7\n")).replace("identities:\n  - source: zammad\n    account: home\n    id: 7\n    synced: 2026-01-01\n", "");
    for (ours, theirs) in [(&half, &forgotten), (&forgotten, &half)] {
        let text = clean(&base, ours, theirs);
        assert!(!text.contains("zammad"), "{text}");
    }
}

// spec: SYNC-134, SYNC-131
#[test]
fn sync_134_forgetting_against_an_own_edit_cannot_be_told_and_is_left_to_the_person() {
    let ids = "identities:\n  - source: ldap\n    id: 7\n";
    let base = person(&format!("{ids}City: Ulm\n"));
    let forgotten = person("");
    let edited = person(&format!("{ids}City: Bonn\n"));
    assert_eq!(refused(&base, &forgotten, &edited), ["City"]);
    assert_eq!(refused(&base, &edited, &forgotten), ["City"]);
    // anonymized with a changed own value against an edit of it
    let changed = person("ldap-anonymized: 2026-02-01\nCity: removed\n");
    assert_eq!(refused(&base, &changed, &edited), ["City"]);
    // forgetting that leaves the edited key alone is no doubt; an ordinary removal against an edit keeps the edit
    let kept = person("City: Ulm\n");
    assert_eq!(clean(&base, &kept, &edited), person("City: Bonn\n"));
    let removed = person(ids);
    assert_eq!(clean(&base, &removed, &edited), edited);
}

// spec: SYNC-135
#[test]
fn sync_135_the_text_stays_as_the_server_wrote_it_and_only_changed_keys_are_written() {
    let base = person("# head\ncity:   Ulm # where\nnick: 'a'\nemails:\n  # work\n  - a@x.de\n\nnote: \"q\"\n");
    let theirs = person("# head\ncity:   Bonn # moved\nnick: 'a'\nemails:\n  # work\n  - a@x.de # main\n\nnote: \"q\"\n# end\n");
    let ours = person("# head\ncity: Ulm\nnick: \"b\"  # mine\nemails:\n  - a@x.de\n  - 'b@x.de'\nnote: q\n");
    let want = person("# head\ncity:   Bonn # moved\nnick: \"b\"  # mine\nemails:\n  # work\n  - a@x.de # main\n  - 'b@x.de'\n\nnote: \"q\"\n# end\n");
    assert_eq!(clean(&base, &ours, &theirs), want);
    // CRLF, and a byte order mark, as the server has them
    let crlf = |s: &str| format!("\u{feff}{}", s.replace('\n', "\r\n"));
    assert_eq!(clean(&crlf(&base), &crlf(&ours), &crlf(&theirs)), crlf(&want));
    // ours with other line ends: the changed lines get the server's
    let lf_theirs = theirs.clone();
    assert_eq!(clean(&base, &ours.replace('\n', "\r\n"), &lf_theirs), want);
    // a list in the flow form stays in it
    let flow = |v: &str| person(&format!("emails: [{v}]  # all\n"));
    assert_eq!(clean(&flow("a"), &flow("a, b"), &flow("a, c")), flow("a, c, b"));
}

// spec: SYNC-135
#[test]
fn sync_135_no_comment_is_lost_without_a_copy() {
    // ours wrote a comment that the merged note has no place for: merged, and ours is kept
    let base = person("city: Ulm\nx: 1\n");
    let (text, differ) = merged(&base, &person("city: Ulm # ours\nx: 1\n"), &person("city: Ulm\nx: 2\n"));
    assert_eq!((text, differ), (person("city: Ulm\nx: 2\n"), vec!["comments".to_string()]));
    // the server's comment on a key that ours changed would go: not merged
    assert_eq!(refused(&base, &person("city: Kiel\nx: 1\n"), &person("city: Ulm # theirs\nx: 1\n")), Vec::<String>::new());
}

// spec: PPL-062, SYNC-135
#[test]
fn ppl_062_values_only_stand_for_our_side_when_they_hold_every_difference() {
    let base = person("city: Ulm\nx: 1\n");
    let theirs = person("city: Bonn\nx: 2\n");
    let values = |ours: &str| match run(&base, &person(ours), &theirs) {
        Outcome::Merged { values, differ, .. } => (values.map(|v| v.len()), differ),
        other => panic!("not merged: {other:?}"),
    };
    assert_eq!(values("city: Kiel\nx: 1\n"), (Some(1), vec!["city".to_string()]));
    // our comment has no place in the merged note: the waiting value alone would lose it, so the copy is made
    assert_eq!(values("city: Kiel\nx: 1 # ours\n"), (None, vec!["city".to_string(), "comments".to_string()]));
}

// spec: SYNC-135
#[test]
fn sync_135_anything_that_is_not_clear_is_not_merged() {
    let base = person("city: Ulm\nmap:\n  a: 1\n");
    let theirs = person("city: Bonn\nmap:\n  a: 1\n");
    for ours in [
        person("city: Ulm\ncity: Kiel\nmap:\n  a: 1\n"),
        person("city: &c Ulm\nmap:\n  a: 1\n"),
        person("city: *c\nmap:\n  a: 1\n"),
        person("city: !x Ulm\nmap:\n  a: 1\n"),
        person("city: \"Ulm\nmap:\n  a: 1\n"),
        person("city: Ulm: Kiel\nmap:\n  a: 1\n"),
    ] {
        refused(&base, &ours, &theirs);
        refused(&base, &theirs, &ours);
    }
    // a nested value that both changed; changed by one side only it is taken whole
    let nested = |v: u8| person(&format!("city: Ulm\nmap:\n  a: {v}\n"));
    refused(&base, &nested(2), &nested(3));
    assert_eq!(clean(&base, &nested(2), &theirs), person("city: Bonn\nmap:\n  a: 2\n"));
    // two encodings, and bytes that are no text
    let single: Vec<u8> = person("city: M\u{fc}nster\n").chars().map(|c| c as u8).collect();
    assert!(matches!(merge(base.as_bytes(), &single, theirs.as_bytes()), Outcome::Refused { .. }));
    assert!(matches!(merge(base.as_bytes(), &[b'-', b'-', b'-', b'\n', 0xff, 0xfe, 0, 0x81], theirs.as_bytes()), Outcome::Refused { .. } | Outcome::Other));
    // one encoding in all three: the merged note has it
    let latin = |s: &str| s.chars().map(|c| c as u8).collect::<Vec<u8>>();
    let (b, o, t) = (person("city: M\u{fc}nster\nx: 1\n"), person("city: M\u{fc}nchen\nx: 1\n"), person("city: M\u{fc}nster\nx: 2\n"));
    let Outcome::Merged { bytes, .. } = merge(&latin(&b), &latin(&o), &latin(&t)) else { panic!("not merged") };
    assert_eq!(bytes, latin(&person("city: M\u{fc}nchen\nx: 2\n")));
}

// spec: SYNC-135
#[test]
fn sync_135_a_written_result_that_does_not_read_as_computed_is_thrown_away() {
    let (base, ours, theirs) = (person("a: 1\nb: 1\n"), person("a: 2\nb: 1\n"), person("a: 1\nb: 2\n"));
    assert_eq!(clean(&base, &ours, &theirs), person("a: 2\nb: 2\n"));
    for fault in [(|t: String| t.replace("a: 2", "a: 3")) as fn(String) -> String, |t| t.replace("a: 2\n", ""), |t| t.replace("a: 2\n", "a: 2\nc: 1\n"), |t| t.replace("a: 2\n", "a: 2\na: 2\n")] {
        FAULT.set(Some(fault));
        let got = run(&base, &ours, &theirs);
        FAULT.set(None);
        assert_eq!(got, Outcome::Refused { differ: vec![] });
    }
}

// spec: SYNC-136
#[test]
fn sync_136_the_text_below_the_properties_is_merged_by_lines() {
    let at = |city: &str, body: &str| note(&format!("city: {city}\n"), body);
    let base = at("Ulm", "one\ntwo\nthree\nfour\nfive\n");
    let ours = at("Kiel", "one by us\ntwo\nthree\nfour\nfive\n");
    let theirs = at("Ulm", "one\ntwo\nthree\nfour\nfive by them\n");
    assert_eq!(clean(&base, &ours, &theirs), at("Kiel", "one by us\ntwo\nthree\nfour\nfive by them\n"));
    // the same place changed twice: a copy of the whole note
    refused(&base, &ours, &at("Ulm", "one by them\ntwo\nthree\nfour\nfive\n"));
    // the server's line ends
    let crlf = |s: &str| s.replace('\n', "\r\n");
    assert_eq!(clean(&crlf(&base), &ours, &crlf(&theirs)), crlf(&at("Kiel", "one by us\ntwo\nthree\nfour\nfive by them\n")));
}

// spec: SYNC-137
#[test]
fn sync_137_the_check_of_a_clean_merge_asks_whether_both_changed_the_properties() {
    let a = person("city: Ulm\n");
    assert!(!properties_changed(a.as_bytes(), a.replace('\n', "\r\n").as_bytes()));
    assert!(!properties_changed(a.as_bytes(), a.replace("Notes.", "Other.").as_bytes()));
    assert!(properties_changed(a.as_bytes(), a.replace("Ulm", "Kiel").as_bytes()));
    assert!(reads_clearly(a.as_bytes()));
    assert!(!reads_clearly(person("city: Ulm\ncity: Kiel\n").as_bytes()));
    assert!(!reads_clearly(b"no properties\n"));
}

// spec: SYNC-138
#[test]
fn sync_138_two_devices_that_merge_the_other_way_round_hold_the_same_values() {
    let base = person("title: Dr\nemails:\n  - a\n  - b\ncity: Ulm\ncreated: 2026-01-01\n");
    let a = person("title: Dr\nemails:\n  - a\n  - c\ncity: Kiel\ncreated: 2026-01-01\nnick: n\n");
    let b = person("title: Prof\nemails:\n  - d\n  - a\n  - b\ncity: Ulm\ncreated: 2025-12-01\n");
    // the same values, whichever was on the server first (the order of a list may differ: the server's stays)
    let values = |text: &str| {
        let mut out: Vec<String> = text.lines().map(str::to_string).collect();
        out.sort();
        out
    };
    let (ab, ba) = (clean(&base, &a, &b), clean(&base, &b, &a));
    assert_eq!(values(&ab), values(&ba), "{ab}\n{ba}");
    // the same three versions give the same bytes
    assert_eq!(clean(&base, &a, &b), ab);
}

// spec: SYNC-130, EDIT-478
#[test]
fn edit_478_a_members_row_written_by_hand_is_merged_byte_for_byte_or_refused_never_rewritten() {
    let base = person("type: group\nmembers: [[Anna]], [[Ben]]\ncity: Kiel\n");
    let ours = person("type: group\nmembers: [[Anna]], [[Ben]]\ncity: Bonn\n");
    let theirs = person("type: group\nmembers: [[Anna]], [[Ben]]\ncity: Kiel\nnote: x\n");
    let out = clean(&base, &ours, &theirs);
    assert!(out.contains("members: [[Anna]], [[Ben]]\n") && out.contains("city: Bonn") && out.contains("note: x"), "{out}");
    let a = person("type: group\nmembers: [[Anna]]\n");
    let b = person("type: group\nmembers: [[Anna]], [[Carl]]\n");
    let c = person("type: group\nmembers: [[Anna]], [[Dana]]\n");
    // the strict reader of the merge does not read two rows: the note is left to the person, no field named
    // (that both versions are then kept: `edit_478_a_members_row_the_merge_refuses_keeps_both_versions`)
    assert_eq!(run(&a, &b, &c), Outcome::Refused { differ: vec![] });
}
