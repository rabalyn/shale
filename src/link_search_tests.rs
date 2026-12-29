use super::*;
use crate::link_pages::Rest;
use crate::link_prefix::{Found, Open, Source};
use shale_source_protocol::LinkSearchAnswer;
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

/// A page of hits `from..to` with the cursor `next`.
fn page(from: usize, to: usize, next: Option<&str>) -> LinkSearchAnswer {
    LinkSearchAnswer { hits: (from..to).map(|n| hit(&format!("h{n}"), n)).collect(), next: next.map(str::to_string), capped: false }
}

/// A search of one paged account whose first page `0..20` is listed.
fn paged() -> (Search, Instant) {
    let (mut s, t) = search(&["a"]);
    s.typed("sw", t);
    s.due(t + PAUSE);
    s.page_answered("a", "sw", "", Some(&page(0, 20, Some("two"))), t + PAUSE);
    (s, t + PAUSE)
}

fn further(s: &mut Search) -> Vec<String> {
    s.due_more().into_iter().map(|(a, text, after)| format!("{} {text} {after}", a.id)).collect()
}

// spec: EXT-461
#[test]
fn ext_461_a_further_page_is_asked_only_when_wished_once_and_goes_below() {
    let (mut s, t) = paged();
    assert_eq!((s.rows().len(), s.rest()), (20, Rest::More));
    assert!(further(&mut s).is_empty() && s.due(t + KEPT_FOR).is_empty(), "nothing by itself");
    let before = s.rows();
    s.wish_more();
    assert_eq!(s.rest(), Rest::Loading);
    assert_eq!(further(&mut s), ["a sw two"]);
    s.wish_more();
    assert!(further(&mut s).is_empty(), "one request out");
    // (the server repeats two that are listed)
    s.page_answered("a", "sw", "two", Some(&page(18, 30, Some("three"))), t);
    assert_eq!(s.rows().len(), 30);
    assert_eq!(s.rows()[..20], before[..]);
    assert_eq!(s.rest(), Rest::More);
    assert!(further(&mut s).is_empty(), "the next one waits for the person");
    s.wish_more();
    assert_eq!(further(&mut s), ["a sw three"]);
    s.page_answered("a", "sw", "three", Some(&page(30, 31, None)), t);
    assert_eq!((s.rows().len(), s.rest()), (31, Rest::All));
    s.wish_more();
    assert!(further(&mut s).is_empty());
}

// spec: EXT-461
#[test]
fn ext_461_a_page_that_failed_is_asked_again_only_when_wished_again() {
    let (mut s, t) = paged();
    s.wish_more();
    further(&mut s);
    s.page_answered("a", "sw", "two", None, t);
    assert_eq!((s.rows().len(), s.rest()), (20, Rest::Failed));
    assert!(further(&mut s).is_empty());
    s.wish_more();
    assert_eq!(further(&mut s), ["a sw two"]);
}

// spec: EXT-461
#[test]
fn ext_461_a_late_page_of_another_text_is_dropped_and_the_pages_of_a_text_stay_with_it() {
    let (mut s, t) = paged();
    s.wish_more();
    further(&mut s);
    s.typed("swi", t);
    assert_eq!(s.due(t + PAUSE).len(), 0, "the page is still out");
    s.page_answered("a", "sw", "two", Some(&page(20, 40, None)), t);
    assert!(s.rows().is_empty());
    s.typed("sw", t);
    assert_eq!((s.rows().len(), s.rest()), (20, Rest::More), "from memory, the place kept");
}

// spec: EXT-461
#[test]
fn ext_461_each_account_has_its_own_cursor_and_a_wish_waits_for_every_first_page() {
    let (mut s, t) = search(&["a", "b"]);
    s.typed("sw", t);
    s.due(t + PAUSE);
    s.page_answered("a", "sw", "", Some(&page(0, 10, Some("a2"))), t);
    assert_eq!(s.rest(), Rest::Waiting);
    s.wish_more();
    assert!(further(&mut s).is_empty());
    s.page_answered("b", "sw", "", Some(&page(10, 20, Some("b2"))), t);
    let labels_before = labels(&s);
    assert_eq!(labels_before[..4], ["h0", "h10", "h1", "h11"]);
    s.wish_more();
    assert_eq!(further(&mut s), ["a sw a2", "b sw b2"]);
    s.page_answered("b", "sw", "b2", Some(&page(40, 41, None)), t);
    assert_eq!(s.rest(), Rest::Loading);
    s.page_answered("a", "sw", "a2", Some(&page(30, 31, None)), t);
    assert_eq!(labels(&s)[..20], labels_before[..]);
    assert_eq!(labels(&s)[20..], ["h40", "h30"], "as they came");
    assert_eq!(s.rows()[20].detail, "b");
}

// spec: EXT-461, EXT-521
#[test]
fn ext_461_an_empty_first_page_with_a_cursor_is_not_no_result() {
    let (mut s, t) = search(&["a"]);
    s.typed("sw", t);
    s.due(t + PAUSE);
    s.page_answered("a", "sw", "", Some(&page(0, 0, Some("two"))), t);
    assert_eq!((s.state(), s.rest()), (State::Found, Rest::More));
    s.wish_more();
    further(&mut s);
    s.page_answered("a", "sw", "two", Some(&page(0, 0, None)), t);
    assert_eq!((s.state(), s.rest()), (State::Nothing, Rest::Waiting));
}

// spec: EXT-521
#[test]
fn ext_521_the_words_go_as_typed_and_no_row_is_compared_with_the_text() {
    let (mut s, t) = search(&["a"]);
    s.typed("  \"floor 1\"   224 ", t);
    assert_eq!(texts(s.due(t + PAUSE)), [("a".to_string(), "\"floor 1\" 224".to_string())]);
    // (a row whose name holds none of the words is the add-on's answer all the same)
    s.answered("a", "\"floor 1\" 224", Some(&[hit("Store", 1)]), t + ms(900));
    assert_eq!(labels(&s), ["Store"]);
}

// spec: EXT-521
#[test]
fn ext_521_a_page_of_rows_that_are_listed_already_adds_none_loses_none_and_still_offers_more() {
    let (mut s, t) = paged();
    for (sent, answer, rows) in [("two", page(0, 20, Some("three")), 20), ("three", page(10, 25, Some("four")), 25)] {
        s.wish_more();
        assert_eq!(further(&mut s), [format!("a sw {sent}")]);
        s.page_answered("a", "sw", sent, Some(&answer), t);
        assert_eq!((s.rows().len(), s.rest()), (rows, Rest::More));
    }
    assert_eq!(labels(&s), (0..25).map(|n| format!("h{n}")).collect::<Vec<_>>());
}

// spec: EXT-462
#[test]
fn ext_462_a_text_that_is_left_keeps_its_first_page_and_its_place() {
    let (mut s, t) = paged();
    s.wish_more();
    further(&mut s);
    s.page_answered("a", "sw", "two", Some(&page(20, 40, Some("three"))), t);
    assert_eq!(s.rows().len(), 40);
    for leave in [
        |s: &mut Search, t| s.typed("other", t),
        |s: &mut Search, t| {
            s.closed();
            s.typed("sw", t)
        },
    ] {
        leave(&mut s, t);
        s.typed("sw", t);
        assert_eq!((s.rows().len(), s.rest()), (20, Rest::More));
        s.wish_more();
        assert_eq!(further(&mut s), ["a sw two"], "it goes on after the first page");
        s.page_answered("a", "sw", "two", Some(&page(20, 40, Some("three"))), t);
        assert_eq!(s.rows().len(), 40, "none of them counts as listed already");
    }
}

// spec: EXT-462
#[test]
fn ext_462_closing_the_list_stops_the_paging() {
    let (mut s, t) = paged();
    s.wish_more();
    s.closed();
    assert!(further(&mut s).is_empty(), "a wish goes with the list");
    s.typed("sw", t);
    s.wish_more();
    further(&mut s);
    s.page_answered("a", "sw", "two", Some(&page(20, 40, Some("three"))), t);
    s.wish_more();
    further(&mut s);
    s.closed();
    s.page_answered("a", "sw", "three", Some(&page(40, 60, Some("four"))), t);
    assert_eq!(s.rows().len(), 20, "the further page is dropped and one that comes late is not held");
}

/// A server of one paged account with `hits` hits, driven through the list as it is used: every request is counted and answered with twenty hits.
struct Long {
    server: Arc<Server>,
    open: Open,
    at: Instant,
    hits: usize,
    requests: usize,
}

impl Long {
    fn answer(&mut self, sent: &str) {
        let from: usize = sent.parse().unwrap_or(0);
        let to = (from + 20).min(self.hits);
        let next = (to < self.hits).then(|| to.to_string());
        self.requests += 1;
        self.server.search().page_answered("a", "sw", sent, Some(&page(from, to, next.as_deref())), self.at);
    }

    /// What a frame does: sends what is due and takes the rows.
    fn frame(&mut self) {
        let first = self.server.search().due(self.at);
        let further = self.server.search().due_more();
        for _ in first {
            self.answer("");
        }
        for (_, _, sent) in further {
            self.answer(&sent);
        }
        let found = Found { owner: "box".into(), typed: "sw".into(), source: self.server.clone(), revision: 1 };
        self.open.update(&found, Vec::new);
    }
}

// spec: EXT-461, EXT-462
#[test]
fn ext_461_thousands_of_hits_cost_one_request_until_the_person_moves_and_each_is_reached_once() {
    let server = Arc::new(Server::new("Box", vec![account("a", "A")], Box::new(|| {})));
    let mut long = Long { server, open: Open::default(), at: Instant::now(), hits: 3000, requests: 0 };
    long.frame();
    long.at = Instant::now() + PAUSE;
    for _ in 0..50 {
        long.frame();
    }
    assert_eq!((long.requests, long.open.listing.rows.len()), (1, 20), "opened and not moved");
    for _ in 0..long.hits + 100 {
        long.open.step(true);
        long.frame();
        if long.open.rest == Rest::All && long.open.sel + 1 == long.hits {
            break;
        }
    }
    let listed: std::collections::HashSet<&str> = long.open.listing.rows.iter().map(|r| r.link.as_str()).collect();
    assert_eq!((long.open.listing.rows.len(), listed.len(), long.requests), (3000, 3000, 150));
}
