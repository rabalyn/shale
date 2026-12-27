//! The list and the times of the messages (NOTIF-173 to NOTIF-177), with a clock the test sets.

use super::*;

fn add(t: &mut Toasts, text: &str, now: Instant, secs: u32) {
    t.add(Message::new(text), None, now, stay(secs), 100);
}

// spec: NOTIF-177
#[test]
fn notif_177_the_time_of_a_message_follows_the_setting_and_its_limits() {
    assert_eq!(stay(0), None, "until it is closed");
    assert_eq!(stay(1), Some(Duration::from_secs(2)));
    assert_eq!(stay(DEFAULT_SECS), Some(Duration::from_secs(8)));
    assert_eq!(stay(1000), Some(Duration::from_secs(60)));
    let t0 = Instant::now();
    let mut t = Toasts::default();
    add(&mut t, "one", t0, 8);
    add(&mut t, "stays", t0, 0);
    assert_eq!(t.next_end(t0), Some(Duration::from_secs(8)));
    t.expire(t0 + Duration::from_secs(7));
    assert_eq!(t.len(), 2);
    t.expire(t0 + Duration::from_secs(8));
    assert_eq!(t.iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>(), ["stays"]);
    assert_eq!(t.next_end(t0), None, "nothing to wake up for");
    assert_eq!(t.kept().count(), 2, "gone from the corner, still in the list");
}

// spec: NOTIF-177
#[test]
fn notif_177_the_pointer_holds_a_message_and_its_time_runs_on_afterwards() {
    let t0 = Instant::now();
    let mut t = Toasts::default();
    add(&mut t, "held", t0, 8);
    let id = t[0].1.id;
    t.hold(id, true, t0 + Duration::from_secs(6));
    assert_eq!(t.next_end(t0 + Duration::from_secs(6)), None, "no wake-up while it is held");
    t.hold(id, true, t0 + Duration::from_secs(50));
    t.expire(t0 + Duration::from_secs(50));
    assert_eq!(t.len(), 1);
    t.hold(id, false, t0 + Duration::from_secs(50));
    assert_eq!(t.next_end(t0 + Duration::from_secs(50)), Some(Duration::from_secs(2)), "the 2 seconds that were left");
    t.close(id);
    assert!(t.is_empty());
}

// spec: NOTIF-174
#[test]
fn notif_174_the_same_message_in_a_row_is_one_line_with_a_count() {
    let t0 = Instant::now();
    let mut t = Toasts::default();
    for text in ["a", "a", "a", "b", "a"] {
        add(&mut t, text, t0, 8);
    }
    let kept: Vec<(&str, u32)> = t.kept().map(|k| (k.text.as_str(), k.count)).collect();
    assert_eq!(kept, [("a", 1), ("b", 1), ("a", 3)]);
    // the same words about another note are another message
    t.add(Message::new("a").open(Target::Note("x.md".into())), None, t0, None, 100);
    assert_eq!(t.kept().count(), 4);
}

// spec: NOTIF-175
#[test]
fn notif_175_the_list_keeps_200_messages() {
    let t0 = Instant::now();
    let mut t = Toasts::default();
    for i in 0..MAX_KEPT + 5 {
        add(&mut t, &format!("m{i}"), t0, 8);
    }
    assert_eq!(t.kept().count(), MAX_KEPT);
    assert_eq!(t.kept().last().map(|k| k.text.as_str()), Some("m5"), "the oldest went");
    assert_eq!(t.len(), MAX_SHOWN);
}

// spec: NOTIF-179
#[test]
fn notif_179_a_moved_note_is_followed_in_both_places_and_only_in_its_vault() {
    let t0 = Instant::now();
    let mut t = Toasts::default();
    let here = PathBuf::from("here");
    let there = PathBuf::from("there");
    t.add(Message::new("here").open(Target::Note("a.md".into())), Some(here.clone()), t0, None, 1);
    t.add(Message::new("there").open(Target::Note("a.md".into())), Some(there), t0, None, 1);
    t.moved(&here, |p| (p == Path::new("a.md")).then(|| PathBuf::from("b.md")));
    let targets = |links: &[Link]| links.iter().map(|l| l.target.clone()).collect::<Vec<_>>();
    let shown: Vec<_> = t.iter().flat_map(|(_, e)| targets(&e.links)).collect();
    let kept: Vec<_> = t.kept().flat_map(|k| targets(&k.links)).collect();
    assert_eq!(shown, [Target::Note("b.md".into()), Target::Note("a.md".into())]);
    assert_eq!(kept, [Target::Note("a.md".into()), Target::Note("b.md".into())]);
}
