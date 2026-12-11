//! The target as names and the split of a pasted page address (XWIKI-054 to XWIKI-056).

use super::address::{check_part, check_parts, parse_typed, show, split};

fn parts(a: &str) -> Vec<String> {
    split(a).unwrap().space
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

// spec: XWIKI-055
#[test]
fn xwiki_055_a_page_address_is_split_into_the_server_the_wiki_and_the_space_path() {
    let s = split("https://host/xwiki/bin/view/Main/Departments/Team%20X/").unwrap();
    assert_eq!((s.server.as_str(), s.wiki.as_str()), ("https://host/xwiki", "xwiki"));
    assert_eq!(s.space, names(&["Main", "Departments", "Team X"]));
    // no context path: the server is the host alone
    let s = split("https://wiki.example.org/bin/view/Main/").unwrap();
    assert_eq!((s.server.as_str(), s.space), ("https://wiki.example.org", names(&["Main"])));
    // a port, a deeper context path and a capital in the scheme
    let s = split("HTTPS://host:8443/a/b/bin/view/Main/Team").unwrap();
    assert_eq!((s.server.as_str(), s.space), ("https://host:8443/a/b", names(&["Main", "Team"])));
    // the address of the page in the editor
    assert_eq!(parts("https://host/xwiki/bin/edit/Main/Team/WebHome"), names(&["Main", "Team"]));
}

// spec: XWIKI-055
#[test]
fn xwiki_055_a_trailing_web_home_a_query_and_a_fragment_are_left_out() {
    for a in [
        "https://host/xwiki/bin/view/A/B/WebHome",
        "https://host/xwiki/bin/view/A/B/WebHome?viewer=code&sheet=x",
        "https://host/xwiki/bin/view/A/B/?language=de#HSection",
        "https://host/xwiki/bin/view/A/B#HSection",
        "https://host/xwiki/bin/view/A/B/WebHome?x=/bin/view/Other#a/b",
        "  https://host/xwiki/bin/view/A/B/  ",
    ] {
        assert_eq!(parts(a), names(&["A", "B"]), "{a}");
    }
    // a page that only looks like WebHome in the middle is a name
    assert_eq!(parts("https://host/xwiki/bin/view/WebHome/B/"), names(&["WebHome", "B"]));
}

// spec: XWIKI-055
#[test]
fn xwiki_055_a_wiki_of_its_own_comes_from_the_wiki_address() {
    let s = split("https://host/xwiki/wiki/sales/view/Main/Team%20X/WebHome").unwrap();
    assert_eq!((s.server.as_str(), s.wiki.as_str()), ("https://host/xwiki", "sales"));
    assert_eq!(s.space, names(&["Main", "Team X"]));
    let s = split("https://host/wiki/hr_2/view/Docs/").unwrap();
    assert_eq!((s.server.as_str(), s.wiki.as_str(), s.space), ("https://host", "hr_2", names(&["Docs"])));
    assert!(split("https://host/xwiki/wiki/bad%20name/view/Docs/").is_err(), "a wiki name has letters, digits, - and _");
    assert!(split("https://host/xwiki/wiki//view/Docs/").is_err());
    // a space named `wiki` or `bin` after the marker is a name, the first marker counts
    assert_eq!(parts("https://host/xwiki/bin/view/wiki/x/view/y"), names(&["wiki", "x", "view", "y"]));
}

// spec: XWIKI-055
#[test]
fn xwiki_055_encoded_names_and_a_dot_or_slash_of_a_names_own_are_taken_from_the_address_correctly() {
    assert_eq!(parts("https://host/bin/view/Team%20X/Caf%C3%A9/"), names(&["Team X", "Café"]));
    // %2E and %2F belong to the name, they do not split it
    assert_eq!(parts("https://host/bin/view/A%2EB/C%2FD/"), names(&["A.B", "C/D"]));
    assert_eq!(parts("https://host/bin/view/a%2eb/"), names(&["a.b"]), "the hex digits are of either case");
    // the escape of a reference
    assert_eq!(parts(r"https://host/bin/view/A\.B/C\\D/"), names(&["A.B", r"C\D"]));
    assert_eq!(parts("https://host/bin/view/A%5C.B/"), names(&["A.B"]), "an encoded backslash escapes too");
    // a plus is a plus in a path
    assert_eq!(parts("https://host/bin/view/C++/"), names(&["C++"]));
    // those names are no page names: the check of the parts refuses them, the split does not decide that
    assert!(check_parts(&parts("https://host/bin/view/A%2EB/")).is_err());
    assert!(check_parts(&parts("https://host/bin/view/C%2FD/")).is_err());
    assert!(check_parts(&parts("https://host/bin/view/Team%20X/")).is_ok());
}

// spec: XWIKI-055, SEC-001
#[test]
fn xwiki_055_http_is_only_for_a_server_on_this_computer() {
    assert_eq!(split("http://localhost:8080/xwiki/bin/view/Main/").unwrap().server, "http://localhost:8080/xwiki");
    assert_eq!(split("http://127.0.0.1:8080/bin/view/Main/").unwrap().server, "http://127.0.0.1:8080");
    let e = split("http://wiki.example.org/xwiki/bin/view/Main/").unwrap_err();
    assert!(e.contains("https"), "{e}");
}

// spec: XWIKI-055
#[test]
fn xwiki_055_what_is_no_page_address_of_an_xwiki_is_refused_with_a_sentence_that_does_not_repeat_it() {
    let secret = "hunter2-secret";
    for a in [
        "",
        "   ",
        "Main / Team",
        "ftp://host/xwiki/bin/view/Main/",
        "file:///etc/passwd",
        "https://host/",
        "https://host/xwiki/",
        "https://host/xwiki/bin/view/",
        "https://host/xwiki/bin/view/WebHome",
        "https://host/xwiki/bin/get/Main/",
        "https://host/xwiki/rest/wikis/xwiki/spaces/Main",
        "https:///bin/view/Main/",
        "https://host:notaport/bin/view/Main/",
        "https://exa mple/bin/view/Main/",
        "https://host/bin/view/Bad%ZZ/",
        "https://host/bin/view/Bad%/",
        "https://host/bin/view/Bad%FF/",
        "https://host/bin/view/Bad\\",
        "https://host/bin?x=/bin/view/Main/",
        "https://host/bin/view?x=1#/Main/",
        "https://hunter2-secret:hunter2-secret@host/bin/view/Main/",
        "https://user@host/bin/view/Main/",
    ] {
        let e = split(a).unwrap_err();
        assert!(!e.is_empty() && !e.contains(secret) && !e.contains("host/"), "{a}: {e}");
    }
    let e = split(&format!("https://ada:{secret}@host/bin/view/Main/")).unwrap_err();
    assert!(!e.contains(secret) && !e.contains("ada"), "{e}");
    assert!(split("https://host/xwiki/bin/view/A//B/").map(|s| check_parts(&s.space)).unwrap().is_err(), "an empty middle name is refused as a part");
}

// spec: XWIKI-054
#[test]
fn xwiki_054_a_typed_target_is_split_at_the_slashes_and_shown_the_same_way() {
    assert_eq!(parse_typed("Main / Departments / Infrastructure / Team X"), names(&["Main", "Departments", "Infrastructure", "Team X"]));
    assert_eq!(parse_typed("Main/Team"), names(&["Main", "Team"]));
    assert_eq!(parse_typed("  Main  "), names(&["Main"]));
    assert_eq!(parse_typed(""), Vec::<String>::new());
    assert_eq!(parse_typed("   "), Vec::<String>::new());
    assert_eq!(parse_typed("Main / "), names(&["Main", ""]), "the empty part is kept so that it can be refused");
    assert_eq!(show(&names(&["Main", "Team X"])), "Main / Team X");
    assert_eq!(show(&parse_typed("A/B")), "A / B");
}

// spec: XWIKI-054, XWIKI-056
#[test]
fn xwiki_056_each_part_is_checked_like_a_page_name_and_a_refusal_names_the_place_not_the_text() {
    assert_eq!(check_parts(&names(&["Main", " Team X ", "Café 2"])).unwrap(), names(&["Main", "Team X", "Café 2"]));
    assert_eq!(check_part("x"), Ok("x".to_string()));
    assert!(check_parts(&[]).unwrap_err().contains("at least one"));
    let long = "x".repeat(251);
    assert!(check_part(&long).is_err() && check_part(&"x".repeat(250)).is_ok());
    for bad in ["", "  ", "a.b", "a:b", "a\\b", "a/b", "a@b", "a^b", "a%b", "a?b", "a#b", "a\u{0}b", "a\nb", "a[b", "a\"b"] {
        assert!(check_part(bad).is_err(), "{bad:?}");
    }
    let e = check_parts(&names(&["Main", "Se.cret", "Team"])).unwrap_err();
    assert!(e.starts_with("part 2 of the target"), "{e}");
    assert!(!e.contains("Se.cret"), "{e}");
    let e = check_parts(&names(&["Main", ""])).unwrap_err();
    assert!(e.contains("part 2") && e.contains("empty"), "{e}");
}
