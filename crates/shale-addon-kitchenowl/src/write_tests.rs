use super::*;
use crate::fake_server::{account, item, FakeKitchenOwl, Fault, NOW, URL};
use serde_json::json;
use shale_source_protocol::validate::Validate;

/// A writing request: method, path below the API and body.
type Request = Option<(String, String, Value)>;

/// The state of Milk (item 10 of household 7, list 3) on the server.
#[derive(Debug, Clone, Copy)]
enum Milk {
    Open(&'static str),
    Bought(&'static str),
    /// An item of the household that is on no list.
    Known,
    Gone,
}

fn server(milk: Milk) -> FakeKitchenOwl {
    let mut net = FakeKitchenOwl::new();
    let row = |amount: &str| item(10, "Milk", amount, Some((5, 1, "Dairy")));
    let (open, recent) = match milk {
        Milk::Open(amount) => (vec![row(amount)], Vec::new()),
        Milk::Bought(amount) => (Vec::new(), vec![row(amount)]),
        Milk::Known | Milk::Gone => (Vec::new(), Vec::new()),
    };
    net.lists.get_mut().unwrap().insert(7, json!([{"id": 3, "name": "Groceries", "items": open, "recentItems": recent}]));
    let items = net.items.get_mut().unwrap().entry(7).or_default();
    items.retain(|i| !matches!(milk, Milk::Gone) || i["id"] != 10);
    net
}

fn val(state: ValueState, amount: Option<&str>) -> ListValue {
    ListValue { state, amount: amount.map(str::to_string) }
}

fn open(amount: Option<&str>) -> ListValue {
    val(ValueState::Open, amount)
}

fn bought(amount: Option<&str>) -> ListValue {
    val(ValueState::Done, amount)
}

fn absent() -> ListValue {
    val(ValueState::Absent, None)
}

fn change(op: ChangeOp, seen: ListValue, wanted: ListValue) -> ListChange {
    ListChange { op, list: "7.3".into(), entry: Some("10".into()), name: None, seen, wanted, seen_added_at: None }
}

fn adding(name: &str, amount: Option<&str>) -> ListChange {
    ListChange { op: ChangeOp::Add, list: "7.3".into(), entry: None, name: Some(name.into()), seen: absent(), wanted: open(amount), seen_added_at: None }
}

fn tick_off() -> ListChange {
    change(ChangeOp::Done, open(Some("2 l")), bought(None))
}

fn set_amount() -> ListChange {
    change(ChangeOp::Amount, open(Some("2 l")), open(Some("3 l")))
}

fn put_back(seen: Option<&str>, wanted: Option<&str>) -> ListChange {
    change(ChangeOp::Reopen, bought(seen), open(wanted))
}

/// Writes, checks the answer, and that the item of the household is as it was.
fn run(net: &FakeKitchenOwl, change: &ListChange) -> ListsWritten {
    change.validate().unwrap();
    let before = net.held(7, 10);
    let answer = write(net, &account(), change);
    answer.validate().unwrap();
    answer.answers(change).unwrap();
    assert_eq!(net.held(7, 10), before, "name, icon and category stay");
    assert!(net.writes().len() <= 1, "one writing request at most");
    answer
}

/// The one writing request: its method, path below the API and body.
fn sent(net: &FakeKitchenOwl) -> Request {
    let writes = net.writes();
    let one = writes.first()?;
    assert!(!one.follow);
    let path = one.url.strip_prefix(&format!("{URL}/api/")).unwrap().to_string();
    Some((one.method.clone(), path, serde_json::from_str(one.body.as_deref().unwrap()).unwrap()))
}

fn added(body: Value) -> Request {
    Some(("POST".into(), "shoppinglist/3/add-item-by-name".into(), body))
}

fn ticked() -> Request {
    Some(("DELETE".into(), "shoppinglist/3/item".into(), json!({"item_id": 10, "removed_at": NOW})))
}

fn put_amount(text: &str) -> Request {
    Some(("PUT".into(), "shoppinglist/3/item/10".into(), json!({ "description": text })))
}

fn done_as(id: &str) -> ListsWritten {
    ListsWritten::Done { entry: Some(id.to_string()) }
}

fn different(now: ListValue) -> ListsWritten {
    ListsWritten::Different { now }
}

fn check(cases: Vec<(Milk, ListChange, ListsWritten, Request)>) {
    for (milk, change, answer, request) in cases {
        let net = server(milk);
        assert_eq!(run(&net, &change), answer, "{milk:?} {change:?}");
        assert_eq!(sent(&net), request, "{milk:?} {change:?}");
    }
}

// spec: KOW-008, KOW-009, KOW-025
#[test]
fn kow_025_ticking_off_writes_only_over_what_was_seen() {
    let done = ListsWritten::Done { entry: None };
    check(vec![
        (Milk::Open("2 l"), tick_off(), done.clone(), ticked()),
        (Milk::Open("5 l"), tick_off(), different(open(Some("5 l"))), None),
        (Milk::Open(""), tick_off(), different(open(None)), None),
        (Milk::Bought("2 l"), tick_off(), done.clone(), None),
        (Milk::Known, tick_off(), done, None),
        (Milk::Gone, tick_off(), different(absent()), None),
    ]);
}

// spec: KOW-007, KOW-009, KOW-025
#[test]
fn kow_025_an_amount_is_written_alone_and_only_over_what_was_seen() {
    let done = ListsWritten::Done { entry: None };
    check(vec![
        (Milk::Open("2 l"), set_amount(), done.clone(), put_amount("3 l")),
        (Milk::Open("3 l"), set_amount(), done.clone(), None),
        (Milk::Open("5 l"), set_amount(), different(open(Some("5 l"))), None),
        (Milk::Bought("2 l"), set_amount(), different(bought(Some("2 l"))), None),
        (Milk::Known, set_amount(), different(bought(None)), None),
        (Milk::Gone, set_amount(), different(absent()), None),
        // typed text goes as it was typed, an amount that is taken away as an empty one
        (Milk::Open("2 l"), change(ChangeOp::Amount, open(Some("2 l")), open(Some("1\u{bd}  l"))), done.clone(), put_amount("1\u{bd}  l")),
        (Milk::Open("2 l"), change(ChangeOp::Amount, open(Some("2 l")), open(None)), done, put_amount("")),
    ]);
}

// spec: KOW-008, KOW-009, KOW-025, KOW-026
#[test]
fn kow_025_putting_back_uses_the_households_name_and_leaves_an_open_entry() {
    let done = ListsWritten::Done { entry: None };
    let both = json!({"name": "Milk", "description": "2 l"});
    check(vec![
        (Milk::Bought("2 l"), put_back(Some("2 l"), Some("2 l")), done.clone(), added(both)),
        (Milk::Known, put_back(None, None), done.clone(), added(json!({"name": "Milk"}))),
        (Milk::Bought("5 l"), put_back(Some("2 l"), Some("2 l")), different(bought(Some("5 l"))), None),
        // (bought so long ago that the server forgot the amount)
        (Milk::Known, put_back(Some("2 l"), Some("2 l")), done.clone(), added(json!({"name": "Milk", "description": "2 l"}))),
        (Milk::Open("2 l"), put_back(Some("2 l"), Some("2 l")), done.clone(), None),
        (Milk::Open("5 l"), put_back(Some("2 l"), None), done, None),
        (Milk::Open("5 l"), put_back(Some("2 l"), Some("2 l")), different(open(Some("5 l"))), None),
        (Milk::Gone, put_back(Some("2 l"), Some("2 l")), different(absent()), None),
    ]);
    let net = server(Milk::Gone);
    let gone = run(&net, &change(ChangeOp::Reopen, absent(), open(None)));
    assert!(matches!(gone, ListsWritten::Refused { failed } if failed.reason == ListsReason::Gone));
    assert_eq!(sent(&net), None);
}

// spec: KOW-006, KOW-025
#[test]
fn kow_025_adding_uses_the_known_item_or_makes_one_with_its_name_only() {
    let done = done_as("10");
    check(vec![
        (Milk::Bought("9 l"), adding("milk", Some("2 l")), done.clone(), added(json!({"name": "Milk", "description": "2 l"}))),
        (Milk::Known, adding("  MILK ", None), done.clone(), added(json!({"name": "Milk"}))),
        (Milk::Open("2 l"), adding("milk", Some("2 l")), done.clone(), None),
        (Milk::Open("5 l"), adding("milk", None), done, None),
        (Milk::Open("5 l"), adding("milk", Some("2 l")), different(open(Some("5 l"))), None),
        (Milk::Gone, adding(" milk ", Some("2 l")), done_as("104"), added(json!({"name": "milk", "description": "2 l"}))),
    ]);
}

// spec: KOW-004, KOW-006
#[test]
fn kow_006_a_name_without_accents_finds_the_item_and_makes_no_second_one() {
    let mut net = FakeKitchenOwl::new();
    let rolls = json!({"id": 50, "name": "K\u{e4}sebr\u{f6}tchen", "icon": "bread"});
    net.items.get_mut().unwrap().get_mut(&7).unwrap().push(rolls.clone());
    let count = net.items.lock().unwrap()[&7].len();
    assert_eq!(run(&net, &adding("kasebrotchen", None)), done_as("50"));
    assert_eq!(sent(&net), added(json!({"name": "K\u{e4}sebr\u{f6}tchen"})));
    let after = net.items.lock().unwrap()[&7].len();
    assert_eq!((after, net.held(7, 50)), (count, Some(rolls)));
}

// spec: KOW-006, KOW-025
#[test]
fn kow_006_several_that_fit_are_given_to_the_person_and_nothing_is_written() {
    let mut net = FakeKitchenOwl::new();
    let items = net.items.get_mut().unwrap().get_mut(&7).unwrap();
    for (n, accent) in ('\u{e0}'..='\u{e5}').chain(['\u{101}']).enumerate() {
        items.push(json!({"id": 60 + n, "name": format!("p{accent}te")}));
    }
    let ListsWritten::Choose { candidates } = run(&net, &adding("pate", None)) else { panic!("a choice") };
    assert_eq!((candidates.len(), candidates[0].id.as_str(), sent(&net)), (7, "60", None));
    // the choice comes back as the name of that thing
    assert_eq!(run(&net, &adding(&candidates[1].name, None)), done_as(&candidates[1].id));
    assert_eq!(sent(&net), added(json!({"name": candidates[1].name})));

    let mut many = FakeKitchenOwl::new();
    let items = many.items.get_mut().unwrap().get_mut(&7).unwrap();
    for n in 0..30 {
        items.push(json!({"id": 200 + n, "name": format!("p\u{e2}te{}", " ".repeat(n))}));
    }
    let ListsWritten::Choose { candidates } = run(&many, &adding("pate", None)) else { panic!("a choice") };
    assert_eq!((candidates.len(), sent(&many)), (MAX_LIST_CANDIDATES, None));
}

fn reason(answer: ListsWritten) -> (ListsReason, Option<String>) {
    match answer {
        ListsWritten::Refused { failed } => (failed.reason, failed.text),
        other => panic!("not refused: {other:?}"),
    }
}

fn typed(reason: ListsReason) -> (ListsReason, Option<String>) {
    (reason, None)
}

// spec: KOW-006
#[test]
fn kow_006_what_the_server_could_take_for_another_item_is_refused() {
    let long = "x".repeat(129);
    let net = server(Milk::Known);
    assert_eq!(reason(run(&net, &adding(&long, None))), typed(ListsReason::NameTooLong));
    assert_eq!(sent(&net), None);
    assert!(matches!(run(&net, &adding(&"x".repeat(128), None)), ListsWritten::Done { entry: Some(_) }));

    let mut twins = server(Milk::Known);
    twins.items.get_mut().unwrap().get_mut(&7).unwrap().push(json!({"id": 70, "name": "milk"}));
    for change in [adding("Milk", None), put_back(None, None)] {
        assert_eq!(reason(run(&twins, &change)), typed(ListsReason::NameNotClear), "{change:?}");
    }
    assert_eq!(sent(&twins), None);
}

// spec: KOW-006
#[test]
fn kow_006_an_item_list_that_cannot_be_compared_is_refused() {
    let mut net = server(Milk::Known);
    let many = (0..=MAX_ITEMS).map(|n| json!({"id": n, "name": "a"})).collect();
    net.items.get_mut().unwrap().insert(7, many);
    assert_eq!(reason(run(&net, &adding("Bread", None))), typed(ListsReason::TooMany));

    let mut broken = server(Milk::Known);
    broken.items.get_mut().unwrap().insert(7, vec![json!({"id": 1})]);
    assert_eq!(reason(run(&broken, &adding("Bread", None))).0, ListsReason::Other("other".to_string()));
    assert_eq!((sent(&net), sent(&broken)), (None, None));
}

/// A household with `n` more items, each as long as a real server sends it.
fn with_items(milk: Milk, n: u64) -> FakeKitchenOwl {
    let mut net = server(milk);
    let filler = |i: u64| json!({"id": 1000 + i, "name": format!("Thing {i}"), "icon": null, "category": null, "category_id": null, "default": false, "default_key": null, "household_id": 7, "ordering": 0, "support": 0.0, "created_at": 1_772_409_600_000_u64, "updated_at": 1_772_409_600_000_u64});
    net.items.get_mut().unwrap().entry(7).or_default().splice(0..0, (0..n).map(filler));
    net
}

// spec: KOW-006, EXT-110
#[test]
fn kow_006_in_a_household_of_5000_items_the_last_one_is_found_and_no_second_one_is_made() {
    let net = with_items(Milk::Known, 5000);
    assert_eq!(run(&net, &adding("MILK", None)), done_as("10"));
    let (_, _, body) = sent(&net).unwrap();
    assert_eq!(body, json!({"name": "Milk"}), "the item that is there, under its own name");
    let reads = net.reads.lock().unwrap();
    assert!(reads.len() > 1 && reads.windows(2).all(|w| w[0] < w[1]), "one list of items, chunk after chunk: {reads:?}");
}

// spec: KOW-006, KOW-025
#[test]
fn kow_006_nothing_is_written_when_a_large_household_is_read_only_in_part_or_is_too_large() {
    let mut cut = with_items(Milk::Known, 5000);
    cut.chunks_end_at = Some(1);
    assert_eq!(reason(run(&cut, &adding("Milk", None))).0, ListsReason::Other("other".to_string()));

    let mut huge = with_items(Milk::Known, 1);
    huge.items.get_mut().unwrap().entry(7).or_default()[0]["default_key"] = json!("a".repeat(usize::try_from(crate::net::MAX_ANSWER).unwrap()));
    assert_eq!(reason(run(&huge, &adding("Milk", None))), typed(ListsReason::TooMany));
    // at most its last byte is asked for, which only tells the host to let the answer go (EXT-110)
    let last = serde_json::to_vec(&huge.items.lock().unwrap()[&7]).unwrap().len() as u64 - 1;
    let reads = huge.reads.lock().unwrap().clone();
    assert!(reads.is_empty() || reads == [last], "an answer over the limit is not read: {reads:?}, its last byte is {last}");
    assert_eq!((sent(&cut), sent(&huge)), (None, None));
}

// spec: KOW-009
#[test]
fn kow_009_an_amount_that_is_too_long_to_compare_is_not_overwritten() {
    let long: &'static str = "1 ".repeat(150).leak();
    let net = server(Milk::Open(long));
    let seen = normal(Some(long));
    let change = change(ChangeOp::Amount, open(seen.as_deref()), open(Some("3 l")));
    assert_eq!(reason(run(&net, &change)), typed(ListsReason::AmountTooLong));
    assert_eq!(sent(&net), None);
}

/// The changes, each with a server on which it would write.
fn writing() -> [(Milk, ListChange); 4] {
    [(Milk::Open("2 l"), tick_off()), (Milk::Open("2 l"), set_amount()), (Milk::Bought("2 l"), put_back(Some("2 l"), None)), (Milk::Known, adding("Milk", None))]
}

fn path_of(change: &ListChange) -> &'static str {
    match change.op {
        ChangeOp::Done => "shoppinglist/3/item",
        ChangeOp::Amount => "shoppinglist/3/item/10",
        _ => "shoppinglist/3/add-item-by-name",
    }
}

// spec: KOW-009, KOW-025
#[test]
fn kow_025_nothing_is_written_when_the_reading_before_fails() {
    type Case = (Fault, Option<ListsReason>);
    let cases: [Case; 6] = [
        (Fault::Host("could not connect"), None),
        (Fault::Status(401, "{}"), Some(ListsReason::RefusedKey)),
        (Fault::Status(422, "{}"), Some(ListsReason::RefusedKey)),
        (Fault::Status(403, "{}"), Some(ListsReason::Gone)),
        (Fault::Status(404, "{}"), Some(ListsReason::Gone)),
        (Fault::Body("<html>"), Some(ListsReason::Other("other".to_string()))),
    ];
    for (fault, wanted) in cases {
        for (milk, change) in writing() {
            let mut net = server(milk);
            net.faults.insert("household/7/shoppinglist".to_string(), fault);
            let answer = run(&net, &change);
            match &wanted {
                Some(wanted) => assert_eq!(reason(answer).0, *wanted),
                None => assert_eq!(answer, ListsWritten::NotSent),
            }
            assert_eq!(sent(&net), None);
        }
    }
    let net = server(Milk::Open("2 l"));
    let mut elsewhere = tick_off();
    elsewhere.list = "7.99".into();
    assert_eq!(reason(run(&net, &elsewhere)).0, ListsReason::Gone);
    let mut old = server(Milk::Open("2 l"));
    old.version = 100;
    assert_eq!(reason(run(&old, &tick_off())).0, ListsReason::TooOld);
    assert_eq!((sent(&net), sent(&old)), (None, None));
}

// spec: KOW-025, KOW-026
#[test]
fn kow_025_a_refused_and_a_lost_writing_request_are_told_apart() {
    type Case = (Fault, fn(ListsWritten) -> bool);
    for (milk, change) in writing() {
        for (status, wanted) in [(400_u16, ListsReason::Other("other".to_string())), (401, ListsReason::RefusedKey), (422, ListsReason::RefusedKey), (403, ListsReason::Forbidden), (404, ListsReason::Gone)] {
            let mut net = server(milk);
            net.faults.insert(path_of(&change).to_string(), Fault::Status(status, "{}"));
            assert_eq!(reason(run(&net, &change)).0, wanted, "{status}");
            assert_eq!(net.writes().len(), 1);
        }
        let unknown: fn(ListsWritten) -> bool = |a| a == ListsWritten::NotKnown;
        let kept: fn(ListsWritten) -> bool = |a| a == ListsWritten::NotSent;
        let cases: [Case; 7] = [
            (Fault::Host("the request timed out"), unknown),
            (Fault::Lost("the connection broke"), unknown),
            (Fault::Status(500, "{}"), unknown),
            (Fault::Status(503, "{}"), unknown),
            (Fault::Status(301, ""), unknown),
            (Fault::Body("<html>ok</html>"), unknown),
            (Fault::Host("this add-on only reads: the request was not sent"), kept),
        ];
        for (fault, expected) in cases {
            let mut net = server(milk);
            net.faults.insert(path_of(&change).to_string(), fault);
            assert!(expected(run(&net, &change)), "{change:?}");
            assert_eq!(net.writes().len(), 1);
        }
    }
}

// spec: KOW-026
#[test]
fn kow_026_an_ok_is_read_again_and_a_reading_that_fails_then_is_not_known() {
    for (milk, change) in writing() {
        let mut deaf = server(milk);
        deaf.ignores_writes = true;
        assert!(matches!(run(&deaf, &change), ListsWritten::Different { .. }), "{change:?}");
        let mut lost = server(milk);
        lost.faults_after_write.insert("household/7/shoppinglist".to_string(), Fault::Host("could not connect"));
        assert_eq!(run(&lost, &change), ListsWritten::NotKnown, "{change:?}");
        assert_eq!((deaf.writes().len(), lost.writes().len()), (1, 1));
    }
}

// spec: KOW-026
#[test]
fn kow_026_the_value_of_now_is_read_without_writing() {
    for (milk, of_entry, of_name) in [(Milk::Open("2 l"), open(Some("2 l")), open(Some("2 l"))), (Milk::Bought("2 l"), bought(Some("2 l")), bought(Some("2 l"))), (Milk::Known, bought(None), bought(None)), (Milk::Gone, absent(), absent())] {
        let net = server(milk);
        for (change, wanted) in [(tick_off(), of_entry), (adding("milk", None), of_name)] {
            let answer = look(&net, &account(), &change);
            answer.validate().unwrap();
            assert_eq!(answer.now, Some(wanted), "{milk:?} {:?}", change.op);
        }
        assert!(net.writes().is_empty());
    }
    let mut net = server(Milk::Known);
    net.faults.insert("household/7/shoppinglist".to_string(), Fault::Status(401, "{}"));
    let answer = look(&net, &account(), &tick_off());
    answer.validate().unwrap();
    assert_eq!(answer.failed.map(|f| f.reason), Some(ListsReason::RefusedKey));
}

// spec: KOW-017, KOW-009
#[test]
fn kow_017_a_change_drops_what_the_overview_read() {
    let (net, account) = (server(Milk::Open("2 l")), account());
    crate::lists::overview(&net, &account);
    assert_eq!(write(&net, &account, &set_amount()), ListsWritten::Done { entry: None });
    let after = crate::read::read(&net, &account, &["7.3".to_string()]);
    let entry = &after.lists[0].content.as_ref().unwrap().entries[0];
    assert_eq!(entry.amount.as_ref().map(|a| a.raw.as_str()), Some("3 l"));
}

// spec: KOW-017, KOW-009
#[test]
fn kow_017_a_change_is_compared_with_the_server_and_not_with_the_overview() {
    let (net, account) = (server(Milk::Open("2 l")), account());
    crate::lists::overview(&net, &account);
    let theirs = server(Milk::Open("5 l")).lists.into_inner().unwrap();
    *net.lists.lock().unwrap() = theirs;
    assert_eq!(write(&net, &account, &set_amount()), different(open(Some("5 l"))));
    assert!(net.writes().is_empty());
}

// spec: EXT-595, EXT-597
#[test]
fn ext_595_an_add_names_its_entry_however_it_ends_and_a_look_does_too() {
    // open already, a known item that is sent, and a new thing that the server numbers
    assert_eq!(run(&server(Milk::Open("2 l")), &adding("milk", None)), done_as("10"));
    assert_eq!(run(&server(Milk::Bought("2 l")), &adding("milk", None)), done_as("10"));
    let net = server(Milk::Known);
    let ListsWritten::Done { entry: Some(id) } = run(&net, &adding("Glass marbles", None)) else { panic!("done with an id") };
    let lists = net.lists.lock().unwrap()[&7].clone();
    let rows = lists.as_array().into_iter().flatten().flat_map(|l| l["items"].as_array().cloned().unwrap_or_default());
    let named: Vec<String> = rows.filter(|r| r["name"] == "Glass marbles").map(|r| r["id"].to_string()).collect();
    assert_eq!(named, [id]);

    for (milk, entry) in [(Milk::Open("2 l"), Some("10")), (Milk::Known, Some("10")), (Milk::Gone, None)] {
        assert_eq!(look(&server(milk), &account(), &adding("milk", None)).entry.as_deref(), entry, "{milk:?}");
    }
    assert_eq!(look(&server(Milk::Open("2 l")), &account(), &tick_off()).entry, None);
}

// spec: KOW-009, KOW-025
#[test]
fn kow_009_an_entry_added_again_since_it_was_seen_is_not_ticked_off() {
    // the milk of the server was added at this time; state and amount are the ones seen
    let at = |time: &str| ListChange { seen_added_at: Some(time.into()), ..tick_off() };
    check(vec![
        // the break: only state and amount are compared, and the new entry is removed
        (Milk::Open("2 l"), at("2026-03-01T00:00:00Z"), different(open(Some("2 l"))), None),
        (Milk::Open("2 l"), at("2026-03-02T00:00:00Z"), ListsWritten::Done { entry: None }, ticked()),
        (Milk::Open("2 l"), tick_off(), ListsWritten::Done { entry: None }, ticked()),
    ]);
}
