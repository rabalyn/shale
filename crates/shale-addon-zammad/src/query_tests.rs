// spec: EXT-109
use super::*;
use crate::fake_host::FakeHost;
use serde_json::json;

fn q(name: &str, text: &str, paused: bool) -> Query {
    Query { name: name.into(), text: text.into(), paused }
}

fn t(id: u64) -> Ticket {
    Ticket { id, number: String::new(), title: format!("T{id}"), state: "open".into(), updated_at: String::new(), raw: json!({"id": id}) }
}

// spec: ZAM-013
#[test]
fn zam_013_an_account_without_a_usable_query_syncs_nothing_and_says_so() {
    assert_eq!(runnable(&[]), Err(NO_QUERIES));
    assert_eq!(runnable(&[q("a", "  ", false), q("b", "tags:vpn", true)]), Err(NO_QUERIES), "blank and paused do not count");
    assert!(NO_QUERIES.contains("nothing is synced"));
    let queries = [q("a", "tags:vpn", false), q("b", "title:*x*", true), q("c", "state.name:open", false)];
    assert_eq!(runnable(&queries).unwrap().iter().map(|q| q.name.as_str()).collect::<Vec<_>>(), ["a", "c"]);
}

// spec: ZAM-014
#[test]
fn zam_014_example_queries_cover_tag_group_state_title_own_time_and_text() {
    let ex = examples("julia\"x");
    assert_eq!(ex.len(), 7);
    assert!(ex.iter().any(|(_, t)| t == "owner.login:\"juliax\""), "the login cannot break out of its quotes");
    assert!(ex.iter().all(|(n, t)| !n.is_empty() && !t.is_empty()));
}

// spec: ZAM-124, ZAM-015
#[test]
fn zam_124_a_cutoff_makes_the_range_text_and_none_leaves_the_text_as_typed_and_the_summary_says_it_in_words() {
    assert_eq!(limited("tags:vpn", None), "tags:vpn");
    assert_eq!(limited(" tags:vpn ", Some(1_795_000_000)), since("tags:vpn", 1_795_000_000));
    assert_eq!(limited("*", Some(0)), "(*) AND updated_at:[1970-01-01T00:00:00Z TO *]");
    let p = |total: u64, titles: &[&str]| Preview { total, titles: titles.iter().map(|t| t.to_string()).collect() }.summary();
    assert_eq!(p(0, &[]), "No ticket matches.");
    assert_eq!(p(1, &["A"]), "1 ticket matches. First: A.");
    assert_eq!(p(7, &["A", "B"]), "7 tickets match. First: A; B.");
    assert_eq!(p(3, &[]), "3 tickets match.", "a count without titles");
}

// spec: ZAM-016
#[test]
fn zam_016_a_ticket_found_by_several_queries_is_one_hit_naming_all_of_them() {
    let hits = merge_hits(vec![("vpn", vec![t(1), t(2)]), ("printers", vec![t(2), t(3), t(2)]), ("vpn", vec![t(3)])]);
    let got: Vec<(u64, Vec<&str>)> = hits.iter().map(|h| (h.ticket.id, h.queries.iter().map(String::as_str).collect())).collect();
    assert_eq!(got, [(1, vec!["vpn"]), (2, vec!["vpn", "printers"]), (3, vec!["printers", "vpn"])]);
    assert!(merge_hits(vec![]).is_empty());
}

// spec: ZAM-013, ZAM-015
#[test]
fn zam_015_the_count_and_the_first_five_titles_come_before_a_query_is_saved() {
    let mut host = FakeHost::new();
    for id in 1..=30 {
        host.zammad.add_ticket(id, &format!("Ticket {id} about printers"), "open", "2026-11-01T10:00:00.000Z", if id % 3 == 0 { &["vpn"] } else { &[] });
    }
    let client = Client::new("work", "http://127.0.0.1:3000").unwrap();
    assert_eq!(client.count(&mut host, "tags:vpn").unwrap(), 10);
    let p = preview(&client, &mut host, "title:*printers*").unwrap();
    assert_eq!(p.total, 30);
    assert_eq!(p.titles, ["Ticket 1 about printers", "Ticket 2 about printers", "Ticket 3 about printers", "Ticket 4 about printers", "Ticket 5 about printers"]);
    let requests = host.zammad.requests();
    assert!(requests.iter().any(|r| r.contains("only_total_count=true")) && requests.iter().any(|r| r.contains("limit=5")), "{requests:?}");
    let none = preview(&client, &mut host, "tags:nothing").unwrap();
    assert_eq!((none.total, none.titles.len()), (0, 0));
    // a refused query shows Zammad's answer
    let err = preview(&client, &mut host, "BAD(").unwrap_err();
    assert_eq!(err, Error::Status { code: 422, message: "Unable to parse the search query".into() });
}
