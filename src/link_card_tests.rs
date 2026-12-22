//! Tests of `link_card`: which addresses have a card (EXT-437) and the cards kept in memory (EXT-439, EXT-440). The time is a
//! number the test gives; what is counted is what the add-on would be asked.

use super::*;

const FORMS: [&str; 2] = ["/dcim/devices/{id}/", "/people"];

fn source(account: &str, url: &str) -> Source {
    Source {
        addon: "fixture".into(),
        name: "Fixture".into(),
        account: account.into(),
        record: AccountRecord { name: account.into(), url: url.into(), folder: String::new(), values: Default::default() },
        card_paths: FORMS.iter().map(|f| f.to_string()).collect(),
        on: true,
    }
}

fn owner<'a>(url: &str, sources: &'a [Source]) -> Option<&'a str> {
    source_for(url, sources).map(|s| s.account.as_str())
}

// spec: EXT-437
#[test]
fn ext_437_an_address_of_the_account_with_a_form_of_the_manifest_has_a_card() {
    let s = [source("a", "https://box.example.org/netbox/")];
    for url in [
        "https://box.example.org/netbox/dcim/devices/5/",
        "https://box.example.org/netbox/dcim/devices/5",
        "HTTPS://BOX.example.org:443/netbox/dcim/devices/5/",
        "https://box.example.org/netbox/dcim/devices/sw%20one/",
        "https://box.example.org/netbox/dcim/devices/5/?tab=a/b#top",
        "https://box.example.org/netbox/people#x",
    ] {
        assert_eq!(owner(url, &s), Some("a"), "{url}");
    }
}

// spec: EXT-437
#[test]
fn ext_437_another_server_path_or_form_has_no_card() {
    let s = [source("a", "https://box.example.org/netbox")];
    for url in [
        "http://box.example.org/netbox/people",
        "https://box.example.org:8443/netbox/people",
        "https://other.example.org/netbox/people",
        "https://box.example.org.evil.example/netbox/people",
        "https://user@box.example.org/netbox/people",
        "https://box.example.org@evil.example/netbox/people",
        "https://box.example.org/netbox2/people",
        "https://box.example.org/people",
        "https://box.example.org/netbox",
        "https://box.example.org/netbox/dcim/devices/",
        "https://box.example.org/netbox/dcim/devices//",
        "https://box.example.org/netbox/dcim/devices/5/edit/",
        "https://box.example.org/netbox/dcim/devices/a%2Fb/",
        "https://box.example.org/netbox/dcim/devices/%2e%2E/",
        "https://box.example.org/netbox/../netbox/people",
        "https://box.example.org/netbox/%64cim/devices/5/",
        "https://box.example.org/netbox/People",
        "https://box.example.org/netbox\\people",
        "https://box.example.org/netbox/peo ple",
        "mailto:someone@box.example.org",
        "box.example.org/netbox/people",
        "",
    ] {
        assert_eq!(owner(url, &s), None, "{url}");
    }
}

// spec: EXT-437
#[test]
fn ext_437_of_two_accounts_on_one_server_the_longest_address_wins() {
    let s = [source("root", "https://box.example.org"), source("sub", "https://box.example.org/sub"), source("other", "https://box.example.org/other")];
    assert_eq!(owner("https://box.example.org/sub/people", &s), Some("sub"));
    assert_eq!(owner("https://box.example.org/other/people", &s), Some("other"));
    assert_eq!(owner("https://box.example.org/people", &s), Some("root"));
    assert_eq!(owner("https://box.example.org/sub/nothing", &s), None, "an address below an account is that account's, not the shorter one's");
}

fn card(title: &str) -> Result<LinkCardAnswer, Why> {
    Ok(LinkCardAnswer::Card(LinkCard { title: title.into(), kind: "Device".into(), ..Default::default() }))
}

fn cards(sources: Vec<Source>) -> Cards {
    let mut c = Cards::default();
    c.set_sources(sources);
    c
}

fn key(c: &Cards, n: usize) -> Key {
    c.key_for(&format!("https://box.example.org/dcim/devices/{n}/")).expect("a card")
}

fn title<'a>(c: &'a Cards, k: &Key, now: i64) -> Option<&'a str> {
    c.view(k, now).card.map(|card| card.title.as_str())
}

// spec: EXT-438, EXT-440
#[test]
fn ext_440_a_card_is_asked_once_while_out_and_again_after_five_minutes_with_the_old_one_shown() {
    let mut c = cards(vec![source("a", "https://box.example.org")]);
    let k = key(&c, 1);
    assert!(c.open(&k, 1000), "nothing is known");
    assert!(!c.open(&k, 1000), "once while an answer is out");
    c.answered(&k, card("one"), 1000);
    assert!(!c.open(&k, 1000 + FRESH_SECS - 1), "fresh");
    assert_eq!(c.view(&k, 1000 + FRESH_SECS - 1).as_of, None);
    assert!(c.open(&k, 1000 + FRESH_SECS), "old");
    let view = c.view(&k, 1000 + FRESH_SECS);
    assert_eq!((view.card.map(|c| c.title.as_str()), view.as_of, view.asking), (Some("one"), Some(1000), true), "shown with its time while asked again");
}

// spec: EXT-439
#[test]
fn ext_439_offline_keeps_the_last_card_and_gone_takes_it() {
    let mut c = cards(vec![source("a", "https://box.example.org")]);
    let k = key(&c, 1);
    // (each round starts long after the one before, so its card is an old one)
    let mut start = 0;
    let mut read_then = |c: &mut Cards, answer: Result<LinkCardAnswer, Why>| {
        start += 10_000;
        assert!(c.open(&k, start));
        c.answered(&k, card("one"), start);
        assert!(c.open(&k, start + FRESH_SECS));
        c.answered(&k, answer, start + FRESH_SECS);
        start
    };
    for why in [Why::Reason(LinkNoCard::Offline), Why::Failed, Why::Refused] {
        let at = read_then(&mut c, Err(why.clone()));
        let view = c.view(&k, at + FRESH_SECS);
        assert_eq!((view.card.is_some(), view.as_of, view.why), (true, Some(at), Some(&why)));
    }
    for reason in [LinkNoCard::Gone, LinkNoCard::Forbidden, LinkNoCard::RefusedKey, LinkNoCard::Other("new".into())] {
        let at = read_then(&mut c, Ok(LinkCardAnswer::Reason(reason.clone())));
        let view = c.view(&k, at + FRESH_SECS);
        assert_eq!((view.card.is_some(), view.why), (false, Some(&Why::Reason(reason))));
    }
    assert!(c.open(&k, 0), "a reason is asked again at the next stay");
}

// spec: EXT-439
#[test]
fn ext_439_each_reason_has_its_own_sentence_and_a_switched_off_add_on_is_not_asked() {
    let reasons = [LinkNoCard::Gone, LinkNoCard::Forbidden, LinkNoCard::RefusedKey, LinkNoCard::Offline, LinkNoCard::Other("new".into())];
    let whys = reasons.into_iter().map(Why::Reason).chain([Why::Failed, Why::Refused, Why::Off]);
    let sentences: HashSet<String> = whys.map(|w| sentence(&w, "Fixture")).collect();
    assert_eq!(sentences.len(), 8);
    assert!(sentences.iter().all(|s| !s.starts_with("link-card-")), "{sentences:?}");
    let mut c = cards(vec![Source { on: false, ..source("a", "https://box.example.org") }]);
    let k = key(&c, 1);
    assert!(!c.open(&k, 0));
    assert_eq!(c.view(&k, 0).why, Some(&Why::Off));
}

// spec: EXT-438, EXT-440
#[test]
fn ext_440_an_answer_goes_to_its_own_address_only() {
    let mut c = cards(vec![source("a", "https://box.example.org")]);
    let (first, second) = (key(&c, 1), key(&c, 2));
    assert!(c.open(&first, 0) && c.open(&second, 0));
    c.answered(&second, card("two"), 0);
    c.answered(&first, card("one"), 0);
    assert_eq!((title(&c, &first, 0), title(&c, &second, 0)), (Some("one"), Some("two")));
    c.answered(&first, card("late"), 0);
    assert_eq!(title(&c, &first, 0), Some("one"), "an answer that nothing waits for is dropped");
}

// spec: EXT-440
#[test]
fn ext_440_at_most_two_hundred_cards_are_kept() {
    let mut c = cards(vec![source("a", "https://box.example.org")]);
    for n in 0..=MAX_CARDS {
        let k = key(&c, n);
        assert!(c.open(&k, 0));
        c.answered(&k, card("x"), 0);
    }
    assert_eq!(c.entries.len(), MAX_CARDS);
    assert!(title(&c, &key(&c, 0), 0).is_none(), "the one looked at longest ago went");
    assert!(title(&c, &key(&c, MAX_CARDS), 0).is_some());
}

// spec: EXT-440
#[test]
fn ext_440_a_changed_removed_or_switched_off_account_forgets_its_cards() {
    let (a, b) = (source("a", "https://box.example.org"), source("b", "https://other.example.org"));
    let changes: [Vec<Source>; 3] = [vec![b.clone()], vec![Source { record: AccountRecord { name: "renamed".into(), ..a.record.clone() }, ..a.clone() }, b.clone()], vec![Source { on: false, ..a.clone() }, b.clone()]];
    for after in changes {
        let mut c = cards(vec![a.clone(), b.clone()]);
        let mine = key(&c, 1);
        let other = c.key_for("https://other.example.org/people").unwrap();
        for k in [&mine, &other] {
            c.open(k, 0);
            c.answered(k, card("x"), 0);
        }
        let changed = c.set_sources(after);
        assert_eq!(changed, HashSet::from([("fixture".to_string(), "a".to_string())]));
        assert!(title(&c, &mine, 0).is_none());
        assert!(title(&c, &other, 0).is_some(), "another account keeps its cards");
    }
}

// spec: EXT-431
#[test]
fn ext_431_only_an_address_below_the_account_is_on_its_server() {
    let account = "https://box.example.org/netbox/";
    assert!(on_server("https://box.example.org/netbox/dcim/1/?x=1", account));
    for away in ["https://other.example.org/netbox/1/", "http://box.example.org/netbox/1/", "https://box.example.org/netboxes/1/", "https://user@box.example.org/netbox/1/", "https://box.example.org/netbox/../1/"] {
        assert!(!on_server(away, account), "{away}");
    }
}
