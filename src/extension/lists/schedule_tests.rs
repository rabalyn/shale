use super::*;

// spec: EXT-566
#[test]
fn ext_566_the_first_round_is_due_and_the_next_one_after_the_interval() {
    let mut s = Schedule::default();
    assert!(s.due(1000, 30));
    s.started();
    s.finished(1000, true);
    assert!(!s.due(1029, 30));
    assert!(s.due(1030, 30));
    assert_eq!(s.seconds_left(1010, 30), 20);
}

// spec: EXT-566
#[test]
fn ext_566_the_wait_doubles_after_errors_up_to_ten_minutes_and_refresh_asks_at_once() {
    let mut s = Schedule::default();
    let mut waits = Vec::new();
    for _ in 0..7 {
        s.finished(0, false);
        waits.push(s.wait(30));
    }
    assert_eq!(waits, [60, 120, 240, 480, 600, 600, 600]);
    assert!(!s.due(599, 30));
    s.refresh();
    assert!(s.due(1, 30));
    assert_eq!(s.wait(30), 30, "the wait starts again");
    s.started();
    s.finished(1, true);
    assert!(!s.due(2, 30));
    s.came_into_view();
    assert!(s.due(2, 30));
    assert!(s.due(0, 30), "a clock that went back does not hold the round for ever");
}
