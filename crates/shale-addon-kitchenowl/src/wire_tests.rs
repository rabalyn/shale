use super::*;
use crate::fake_server::item;
use serde_json::json;
use shale_source_protocol::Unit;

fn people() -> BTreeMap<u64, String> {
    BTreeMap::from([(2, "Ben".to_string())])
}

fn content_of(lists: &Value) -> ListContent {
    content(&shoppinglists(lists).unwrap()[0], &people())
}

// spec: KOW-018
#[test]
fn kow_018_entries_are_open_or_done_and_sections_follow_the_order_of_the_categories() {
    let lists = json!([{"id": 1, "name": "Groceries", "items": [item(10, "Milk", "2 l", Some((5, 2, "Dairy"))), item(11, "Apples", "", Some((6, 1, "Fruit"))), item(12, "Salad", "", None)], "recentItems": [item(13, "Bread", "1", None)]}]);
    let content = content_of(&lists);
    assert_eq!(content.sections.iter().map(|s| (s.id.as_str(), s.name.as_str())).collect::<Vec<_>>(), [("6", "Fruit"), ("5", "Dairy")]);
    let shown: Vec<(&str, EntryState, Option<&str>)> = content.entries.iter().map(|e| (e.id.as_str(), e.state.clone(), e.section.as_deref())).collect();
    assert_eq!(shown, [("10", EntryState::Open, Some("5")), ("11", EntryState::Open, Some("6")), ("12", EntryState::Open, None), ("13", EntryState::Done, None)]);
    let milk = &content.entries[0];
    let amount = milk.amount.as_ref().unwrap();
    assert_eq!((amount.number.as_deref(), amount.unit.clone()), (Some("2"), Some(Unit::L)));
    assert_eq!((milk.added_by.as_deref(), milk.added_at.as_deref()), (Some("Ben"), Some("2026-03-02T00:00:00Z")));
    assert_eq!((content.entries[3].added_by.as_deref(), content.entries[3].added_at.as_deref(), content.entries[3].done_at.as_deref()), (None, None, None));
    assert_eq!(content.more, 0);
}

// spec: KOW-018
#[test]
fn kow_018_at_most_twenty_bought_things_are_done() {
    let recent: Vec<Value> = (1..=30).map(|n| item(n, "Thing", "", None)).collect();
    assert_eq!(content_of(&json!([{"id": 1, "items": [], "recentItems": recent}])).entries.len(), MAX_RECENT);
}

// spec: KOW-018
#[test]
fn kow_018_bad_and_double_entries_are_counted_and_never_panic() {
    let lists =
        json!([{"id": 1, "items": [null, 7, {"name": "no id"}, {"id": 2}, {"id": 3, "name": "\u{200b}"}, {"id": "4", "name": "text id"}, {"id": 5, "name": "Eggs"}, {"id": 5, "name": "Eggs"}], "recentItems": [{"id": 5, "name": "Eggs"}]}]);
    let content = content_of(&lists);
    assert_eq!((content.entries.len(), content.more), (1, 7));
    let odd = json!([{"id": 1, "items": [{"id": 1, "name": "Odd", "description": 5, "icon": ["x"], "category": "dairy", "created_by": "Ben", "created_at": -1}], "recentItems": 3}]);
    let entry = &content_of(&odd).entries[0];
    assert!(entry.amount.is_none() && entry.picture.is_none() && entry.section.is_none() && entry.added_by.is_none() && entry.added_at.is_none());
}

// spec: KOW-020
#[test]
fn kow_020_the_name_of_a_picture_is_kept_as_it_came_and_none_stays_none() {
    let lists = json!([{"id": 1, "items": [{"id": 1, "name": "A", "icon": "Zz_Unknown"}, {"id": 2, "name": "B", "icon": null}, {"id": 3, "name": "C", "icon": ""}]}]);
    let pictures: Vec<Option<String>> = content_of(&lists).entries.into_iter().map(|e| e.picture).collect();
    assert_eq!(pictures, [Some("Zz_Unknown".to_string()), None, None]);
}

// spec: KOW-017
#[test]
fn kow_017_lists_are_ordered_by_number_and_a_public_household_is_left_out() {
    let lists = json!([{"id": 9, "name": "B"}, {"id": 3, "name": " "}, {"name": "no id"}, 4]);
    assert_eq!(shoppinglists(&lists).unwrap().iter().map(|l| (l.id, l.name())).collect::<Vec<_>>(), [(3, "#3".to_string()), (9, "B".to_string())]);
    let houses = json!([{"id": 7, "name": "Home", "member": [{"id": 1, "name": "Anna"}]}, {"id": 8, "name": "Public"}, {"id": 7, "name": "Again", "member": []}]);
    let read = households(&houses).unwrap();
    assert_eq!(read, [Household { id: 7, name: "Home".into(), people: vec![(1, "Anna".into())] }]);
    assert!(households(&json!({})).is_none() && shoppinglists(&json!("x")).is_none());
}

// spec: KOW-018
#[test]
fn kow_018_times_are_written_as_rfc_3339_or_left_out() {
    assert_eq!(time(&json!(0)).as_deref(), Some("1970-01-01T00:00:00Z"));
    assert_eq!(time(&json!(951_827_696_789_u64)).as_deref(), Some("2000-02-29T12:34:56Z"));
    assert_eq!(time(&json!("2026-03-02T10:00:00.5")).as_deref(), Some("2026-03-02T10:00:00.5Z"));
    assert_eq!(time(&json!("2026-03-02T10:00:00+01:00")).as_deref(), Some("2026-03-02T10:00:00+01:00"));
    for bad in [json!(u64::MAX), json!("yesterday"), json!("2026-03-02"), json!("2026-03-02T10:00:00."), json!("2026-03-02T10:00:00 CET"), json!(null)] {
        assert_eq!(time(&bad), None, "{bad}");
    }
}
