use super::*;
use crate::zammad::client::Ticket;
use serde_json::json;

fn q(name: &str, text: &str, paused: bool) -> Query {
    Query { name: name.into(), text: text.into(), paused }
}

fn t(id: u64) -> Ticket {
    Ticket { id, number: String::new(), title: format!("T{id}"), state: "open".into(), updated_at: String::new(), tags: vec![], raw: json!({"id": id}) }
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

// spec: ZAM-016
#[test]
fn zam_016_a_ticket_found_by_several_queries_is_one_hit_naming_all_of_them() {
    let hits = merge_hits(vec![("vpn", vec![t(1), t(2)]), ("printers", vec![t(2), t(3), t(2)]), ("vpn", vec![t(3)])]);
    let got: Vec<(u64, Vec<&str>)> = hits.iter().map(|h| (h.ticket.id, h.queries.iter().map(String::as_str).collect())).collect();
    assert_eq!(got, [(1, vec!["vpn"]), (2, vec!["vpn", "printers"]), (3, vec!["printers", "vpn"])]);
    assert!(merge_hits(vec![]).is_empty());
}
