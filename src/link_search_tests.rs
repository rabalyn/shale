use super::*;
use crate::link_prefix::{Found, Open, Source};
use std::sync::Arc;

fn account(id: &str, name: &str) -> Account {
    Account { id: id.into(), name: name.into(), record: AccountRecord { url: "https://box.example.org/netbox".into(), ..Default::default() } }
}

fn hit(title: &str, n: usize) -> LinkHit {
    LinkHit { title: title.into(), detail: String::new(), kind: String::new(), url: format!("https://box.example.org/netbox/d/{n}/"), file: false, picture: false }
}

fn search(accounts: &[&str]) -> (Search, Instant) {
    (Search::new(accounts.iter().map(|id| account(id, id)).collect()), Instant::now())
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn texts(due: Vec<(Account, String)>) -> Vec<(String, String)> {
    due.into_iter().map(|(a, t)| (a.id, t)).collect()
}

fn labels(search: &Search) -> Vec<String> {
    search.rows().into_iter().map(|r| r.label).collect()
}

// spec: EXT-435
#[test]
fn ext_435_a_word_typed_quickly_is_one_request_and_below_two_characters_there_is_none() {
    let (mut s, t) = search(&["a"]);
    for (n, typed) in ["", "r"].into_iter().enumerate() {
        s.typed(typed, t + ms(n as u64));
        assert_eq!(s.wake_in(t + ms(1000)), None);
        assert!(s.due(t + ms(1000)).is_empty());
        assert_eq!(s.state(), State::Short);
    }
    let mut sent = Vec::new();
    for (n, typed) in ["ra", "rac", "rack"].into_iter().enumerate() {
        let now = t + ms(2000 + 100 * n as u64);
        s.typed(typed, now);
        sent.extend(s.due(now + ms(99)));
    }
    assert!(sent.is_empty(), "nothing leaves while keys are pressed");
    assert_eq!(s.wake_in(t + ms(2300)), Some(PAUSE - ms(100)));
    assert_eq!(s.state(), State::Searching);
    assert_eq!(texts(s.due(t + ms(2200) + PAUSE)), [("a".to_string(), "rack".to_string())]);
    assert!(s.due(t + ms(9000)).is_empty(), "once");
    assert_eq!(s.wake_in(t + ms(9000)), None, "nothing wakes the window while the answer is out");
}

// spec: EXT-435
#[test]
fn ext_435_one_is_out_per_account_and_an_answer_for_older_text_is_dropped() {
    let (mut s, t) = search(&["a"]);
    s.typed("old", t);
    assert_eq!(s.due(t + PAUSE).len(), 1);
    s.typed("new", t + ms(400));
    assert!(s.due(t + ms(400) + PAUSE).is_empty(), "one is out");
    let before = s.revision();
    s.answered("a", "old", Some(&[hit("Old", 1)]), t + ms(900));
    assert!(s.rows().is_empty() && s.revision() == before);
    assert_eq!(texts(s.due(t + ms(900))), [("a".to_string(), "new".to_string())]);
    s.answered("a", "new", Some(&[hit("New", 2)]), t + ms(1000));
    assert_eq!(labels(&s), ["New"]);
}

// spec: EXT-435
#[test]
fn ext_435_a_failure_is_not_asked_again_until_the_text_changes() {
    let (mut s, t) = search(&["a"]);
    s.typed("rack", t);
    s.due(t + PAUSE);
    s.answered("a", "rack", None, t + ms(500));
    assert_eq!(s.state(), State::Failed);
    s.closed();
    s.typed("rack", t + ms(600));
    assert!(s.due(t + ms(5000)).is_empty());
    s.typed("racks", t + ms(6000));
    assert_eq!(s.due(t + ms(6000) + PAUSE).len(), 1);
}

// spec: EXT-435
#[test]
fn ext_435_two_accounts_take_turns_say_which_they_are_and_give_eight_rows() {
    let (mut s, t) = search(&["a", "b"]);
    s.typed("sw", t);
    assert_eq!(s.due(t + PAUSE).len(), 2);
    let of = |name: &str| (0..10).map(|n| hit(&format!("{name}{n}"), n)).collect::<Vec<_>>();
    s.answered("b", "sw", Some(&of("B")), t + ms(400));
    assert_eq!(s.state(), State::Searching, "one account still looks");
    s.answered("a", "sw", Some(&of("A")), t + ms(500));
    assert_eq!(labels(&s), ["A0", "B0", "A1", "B1", "A2", "B2", "A3", "B3"]);
    assert_eq!(s.rows()[1].detail, "b");
    assert_eq!(s.state(), State::Found);
}

// spec: EXT-435
#[test]
fn ext_435_an_answer_is_used_for_a_minute_and_the_answers_of_32_texts_are_kept() {
    let (mut s, t) = search(&["a"]);
    let ask = |s: &mut Search, typed: &str, at: Instant| {
        s.typed(typed, at);
        let sent = s.due(at + PAUSE).len();
        s.answered("a", typed, Some(&[hit(typed, 1)]), at + PAUSE);
        sent
    };
    assert_eq!(ask(&mut s, "one", t), 1);
    assert_eq!(ask(&mut s, "two", t + ms(1000)), 1);
    assert_eq!(ask(&mut s, "one", t + ms(2000)), 0, "from memory");
    assert_eq!(labels(&s), ["one"]);
    assert_eq!(ask(&mut s, "two", t + KEPT_FOR + ms(5000)), 1, "expired");
    let later = t + KEPT_FOR * 3;
    for n in 0..=KEPT_TEXTS {
        assert_eq!(ask(&mut s, &format!("text {n}"), later), 1);
    }
    assert_eq!(ask(&mut s, "text 1", later), 0);
    assert_eq!(ask(&mut s, "text 0", later), 1, "the oldest went");
}

// spec: EXT-435
#[test]
fn ext_435_a_closed_list_asks_nothing() {
    let (mut s, t) = search(&["a"]);
    s.typed("rack", t);
    s.closed();
    assert!(s.wake_in(t).is_none() && s.due(t + PAUSE).is_empty());
}

// spec: EXT-435
#[test]
fn ext_435_the_choice_stays_on_its_row_when_the_rows_of_another_account_arrive() {
    let server = Arc::new(Server::new("Box", vec![account("a", "A"), account("b", "B")], Box::new(|| {})));
    let found = |server: &Arc<Server>| Found { owner: "box".into(), typed: "sw".into(), source: server.clone(), revision: 1 };
    let mut open = Open::default();
    open.update(&found(&server), Vec::new);
    let later = Instant::now() + PAUSE;
    assert_eq!(server.search().due(later).len(), 2);
    server.search().answered("b", "sw", Some(&[hit("B0", 1), hit("B1", 2)]), later);
    open.update(&found(&server), Vec::new);
    open.sel = 1;
    server.search().answered("a", "sw", Some(&[hit("A0", 3)]), later);
    open.update(&found(&server), Vec::new);
    assert_eq!(open.rows().nth(open.sel).map(|r| r.label.as_str()), Some("B1"));
    assert_eq!(server.revision(), 2);
    open.close();
    assert!(server.search().due(later + KEPT_FOR).is_empty(), "the closed list was told");
}

// spec: EXT-431
#[test]
fn ext_431_a_hit_of_another_server_is_dropped_and_the_link_is_made_by_the_host() {
    let (mut s, t) = search(&["a"]);
    s.typed("sw", t);
    s.due(t + PAUSE);
    let away = ["https://evil.example.org/netbox/d/1/", "http://box.example.org/netbox/d/1/", "https://box.example.org:444/netbox/d/1/", "https://box.example.org/other/1/"];
    let mut hits: Vec<LinkHit> = away.iter().map(|url| LinkHit { url: url.to_string(), ..hit("Away", 0) }).collect();
    hits.push(hit("Own ]( #tag\u{202e}", 7));
    s.answered("a", "sw", Some(&hits), t + PAUSE);
    let rows = s.rows();
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].label.contains('\u{202e}'));
    assert_eq!(rows[0].link, "[Own )( ＃tag](https://box.example.org/netbox/d/7/)");
}

// spec: EXT-458
#[test]
fn ext_458_the_pictures_wait_until_neither_the_text_nor_the_rows_changed_and_no_search_is_out() {
    let (mut s, t) = search(&["a"]);
    s.typed("rack", t);
    assert!(!s.rested(t + ms(100)), "while typing");
    assert_eq!(s.due(t + PAUSE).len(), 1);
    assert!(!s.rested(t + ms(5000)), "a search is out");
    assert_eq!(s.rest_in(t + ms(5000)), None, "the answer wakes the window, not a clock");
    let pictured = LinkHit { picture: true, ..hit("Rack", 1) };
    let at = t + ms(6000);
    s.answered("a", "rack", Some(&[pictured, hit("Shelf", 2)]), at);
    assert!(!s.rested(at + REST - ms(1)));
    assert_eq!(s.rest_in(at + ms(100)), Some(REST - ms(100)));
    assert!(s.rested(at + REST));
    let link = s.rows()[0].link.clone();
    assert_eq!(s.picture_of(&link), Some(("a".to_string(), "https://box.example.org/netbox/d/1/".to_string())));
    assert_eq!(s.picture_of(&s.rows()[1].link), None);
    s.closed();
    assert!(!s.rested(at + ms(9000)), "a closed list asks nothing");
}
