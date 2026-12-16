use super::History;

// spec: DRAW-022, DRAW-006
#[test]
fn draw_022_history_keeps_200_steps_and_a_new_snapshot_clears_redo() {
    let mut h: History<u32> = History::default();
    let mut now = 0u32;
    for i in 1..=250 {
        h.snapshot(now);
        now = i;
    }
    assert_eq!(h.undo_len(), 200, "the oldest steps are dropped");
    let mut undone = 0;
    while h.undo(&mut now) {
        undone += 1;
    }
    assert_eq!((undone, now), (200, 50), "the oldest kept state is 200 steps back");
    assert!(!h.can_undo() && h.can_redo());
    h.redo(&mut now);
    assert_eq!(now, 51);
    h.snapshot(now);
    assert!(!h.can_redo(), "a new step clears what could be redone");
}

// spec: DRAW-022
#[test]
fn draw_022_undo_and_redo_swap_the_current_state() {
    let mut h: History<&str> = History::default();
    let mut now = "a";
    assert!(!h.undo(&mut now) && !h.redo(&mut now), "nothing to do on an empty history");
    h.snapshot(now);
    now = "b";
    assert!(h.undo(&mut now));
    assert_eq!(now, "a");
    assert!(h.redo(&mut now));
    assert_eq!(now, "b");
    assert!(h.can_undo() && !h.can_redo());
}
