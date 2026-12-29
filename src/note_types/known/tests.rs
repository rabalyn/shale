use super::*;

// spec: EDIT-460, SITE-056
#[test]
fn edit_460_the_one_list_names_each_value_once_and_says_which_are_private() {
    let mut seen = std::collections::HashSet::new();
    assert!(KNOWN.iter().all(|k| seen.insert(k.value)));
    let private: std::collections::BTreeSet<_> = KNOWN.iter().filter(|k| k.private).map(|k| k.value).collect();
    let before = ["email", "event", "post", "social-post", "person", "chat-messages", "chat-thread", "chat-archive", "zammad-ticket"];
    assert_eq!(private, before.into_iter().collect());
    assert_eq!(offered_types().map(|(v, _)| v).collect::<Vec<_>>(), ["note", "person", "meeting", "journal", "board"]);
}

// spec: EDIT-461
#[test]
fn edit_461_retype_sets_the_type_adds_the_missing_keys_and_keeps_every_other_byte() {
    let text = "---\r\n# mine\r\ntitle: \"Ada: a life\"   # keep\r\ntags: [b, a]\r\nTel: '1'\r\ntype: note\r\nzeta:\r\n  - 1\r\n---\r\nbody\r\n";
    let out = retype(text, "person").unwrap();
    let want = "---\r\n# mine\r\ntitle: \"Ada: a life\"   # keep\r\ntags: [b, a]\r\nTel: '1'\r\ntype: person\r\nzeta:\r\n  - 1\r\nemail:\r\norganization:\r\nrole:\r\n---\r\nbody\r\n";
    assert_eq!(out, want);
    assert_eq!(retype(&out, "person").unwrap(), out, "nothing is added twice");
}

// spec: EDIT-461
#[test]
fn edit_461_a_note_without_front_matter_gets_one_and_a_note_stays_a_note() {
    assert_eq!(retype("hi\n", "journal").unwrap(), "---\ntype: journal\ndate:\n---\nhi\n");
    assert_eq!(retype("hi\n", "note").unwrap(), "hi\n");
    assert_eq!(retype("---\ndate: 2026-01-01\n---\nhi\n", "meeting").unwrap(), "---\ndate: 2026-01-01\ntype: meeting\nlocation:\n---\nhi\n");
    assert_eq!(retype("\u{feff}---\na: 1\n---\n", "board").unwrap(), "\u{feff}---\na: 1\ntype: board\n---\n");
}

// spec: EDIT-462
#[test]
fn edit_462_damaged_front_matter_is_refused() {
    let damaged = [
        "---\ntype: note\nbody without an end\n",
        "---\n---x\n",
        "---\njust words\n---\n",
        "---\n- a\n- b\n---\n",
        "---\ntitle: \"open\n---\n",
        "---\ntags: [a, b\n---\n",
        "---\ntype: note\ntype: person\n---\n",
        "---\ntype: [a, b]\n---\n",
        "---\ntype:\n  - note\n---\n",
        "---\n{a: 1}\n---\n",
    ];
    for text in damaged {
        assert_eq!(may_change(text), Err(Refused::Damaged), "{text:?}");
        assert_eq!(retype(text, "meeting"), Err(Refused::Damaged), "{text:?}");
    }
}

// spec: EDIT-462
#[test]
fn edit_462_the_type_of_an_imported_note_is_not_changed() {
    for v in ["email", "event", "social-post", "web-clip", "chat-thread", "zammad-ticket"] {
        assert_eq!(retype(&format!("---\ntype: {v}\n---\n"), "note"), Err(Refused::Imported), "{v}");
    }
    assert!(retype("---\ntype: recipe\n---\n", "note").is_ok(), "a type of the person's own");
    assert!(retype("---\ntype: contact\n---\n", "note").is_ok());
    assert_eq!(retype("x\n", "email"), Err(Refused::Imported), "no imported type is offered");
}
