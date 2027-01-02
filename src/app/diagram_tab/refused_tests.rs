//! A text the add-on does not take (EXT-367): it stays in the field with the reason, holds back nothing else that was changed, is asked about when the diagram is left, and is kept
//! apart from the other edits in the recovery folder. Under the checks, `break:` names the line whose removal makes the test fail.

use super::edit_tests::{apply, ask_save, close, files, move_a, on_disk, open, plan_world, save, saving, script, tab, toasts, type_into_a, typing_of, MOVED, PLAN};
use super::ui_tests::{world, W};
use crate::extension::diagram::testkit::SaveOut;
use crate::i18n::{tr, tr_args};
use crate::ui_test_support::HeldClock;
use shale_source_protocol::EditOp;
use std::path::Path;
use test_dir::TestDir;

/// What the protocol says of a text that is too long.
const WHY: &str = "edit.text";

/// Longer than the protocol takes.
fn long() -> String {
    "x".repeat(10_001)
}

/// A text for `a` that was applied and refused.
fn refuse_a_text(w: &mut W) {
    type_into_a(w);
    w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().doc.as_mut().unwrap().typing.as_mut().unwrap().text = long();
    // (the field grows with the text: the button is where the next frames put it)
    w.hl.frames(&mut w.app, 2);
    w.click(&tr("diagram-text-apply"));
    w.until("refused", |w| tab(w).doc.as_ref().is_some_and(|d| d.in_step() && d.typing.as_ref().is_some_and(|t| t.refused.is_some())));
}

/// `b` moved by one, and the change applied.
fn move_b(w: &mut W) {
    apply(w, "b", 1.0);
    w.until("b moved", |w| tab(w).doc.as_ref().is_some_and(|d| d.can_undo()));
}

fn text_on_disk(w: &W) -> String {
    String::from_utf8(on_disk(w)).unwrap()
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_a_refused_text_does_not_hold_back_the_save_of_other_changes_and_stays_with_its_reason() {
    let mut w = plan_world("diagram-refused-save", SaveOut::Good);
    refuse_a_text(&mut w);
    move_b(&mut w);
    // break: `typed()` back in `waits`, `built` or `saving`
    w.until("written by the autosave", |w| text_on_disk(w).contains("b 201 10"));
    assert!(tab(&w).dirty(), "the text is not in the file");
    assert_eq!(typing_of(&w).map(str::len), Some(10_001));
    // break: the reason under the field in `typing_field`
    assert!(w.says(WHY), "the reason stays after another change and its save");
}

// spec: EXT-367
#[test]
fn ext_367_a_text_that_is_still_typed_does_not_hold_back_the_save_of_other_changes() {
    let mut w = plan_world("diagram-refused-unfinished", SaveOut::Good);
    type_into_a(&mut w);
    move_b(&mut w);
    // break: `typed()` back in `waits`, `built` or `saving`
    w.until("written by the autosave", |w| text_on_disk(w).contains("b 201 10"));
    assert_eq!(typing_of(&w), Some("web"));
    assert!(tab(&w).dirty() && !text_on_disk(&w).contains("text=web"));
    save(&mut w);
    assert!(text_on_disk(&w).contains("text=web"), "{}", text_on_disk(&w));
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_a_refused_text_is_asked_about_when_the_tab_is_closed_the_vault_switched_or_the_program_ends() {
    for how in ["close", "switch", "quit"] {
        let _clock = HeldClock::new();
        let mut w = plan_world(&format!("diagram-refused-ask-{how}"), SaveOut::Good);
        let recovery = TestDir::new("diagram-refused-ask-kept");
        w.app.recovery.root = recovery.to_path_buf();
        refuse_a_text(&mut w);
        move_a(&mut w);
        save(&mut w);
        assert_eq!(on_disk(&w), MOVED, "{how}");
        // break: the refused text in `diagrams_failed`; the question of `prepare_vault_switch`
        match how {
            "close" => close(&mut w),
            "switch" => assert!(!w.app.prepare_vault_switch()),
            _ => assert!(w.app.diagrams_hold_the_close(&w.hl.ctx().clone())),
        }
        w.hl.frames(&mut w.app, 2);
        assert!(w.says(&tr("diagram-ask-title")), "{how}");
    }
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_after_a_refused_text_and_more_changes_everything_is_offered_at_the_next_opening_and_can_be_saved() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-refused-offer", SaveOut::Good);
    let recovery = TestDir::new("diagram-refused-offer-kept");
    w.app.recovery.root = recovery.to_path_buf();
    refuse_a_text(&mut w);
    move_a(&mut w);
    move_b(&mut w);
    let (_, unkept) = w.app.rescue_unsaved();
    assert!(unkept.is_empty());
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    assert_eq!(on_disk(&w), PLAN);
    open(&mut w);
    // break: the refused text back among the edits of `rescue`
    assert!(w.says(&tr("diagram-recovered")));
    w.click(&tr("diagram-recovered-apply-tip"));
    w.until("saved", |w| text_on_disk(w).contains("b 201 10"));
    assert!(text_on_disk(&w).contains("a 15 17"), "{}", text_on_disk(&w));
    assert_eq!(typing_of(&w).map(str::len), Some(10_001), "the refused text is shown again");
    assert!(w.says(WHY));
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_a_text_that_is_not_sent_yet_is_kept_beside_the_other_edits_when_the_program_ends() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-refused-unsent", SaveOut::Good);
    let recovery = TestDir::new("diagram-refused-unsent-kept");
    w.app.recovery.root = recovery.to_path_buf();
    let diagram = w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap();
    // (no frame in between: the text still waits. The move comes first: behind the text it would be dropped when the refusal is there already)
    diagram.apply(vec![EditOp::Move { ids: vec!["a".into()], dx: 5.0, dy: 7.0 }]);
    diagram.apply(vec![EditOp::SetText { id: "a".into(), text: long() }]);
    let (_, unkept) = w.app.rescue_unsaved();
    assert!(unkept.is_empty());
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    open(&mut w);
    assert!(w.says(&tr("diagram-recovered")));
    w.click(&tr("diagram-recovered-apply-tip"));
    // break: every waiting step among the edits of `rescue`, valid or not
    w.until("saved", |w| text_on_disk(w).contains("a 15 17"));
    assert_eq!(typing_of(&w).map(str::len), Some(10_001), "the text is shown again");
}

/// Edits in the recovery folder with `bad` between a move of `a` and one of `b`; the diagram is opened again and they are applied.
fn offered_with(tag: &str, bad: serde_json::Value) -> (W, TestDir) {
    let mut w = plan_world(tag, SaveOut::Good);
    let recovery = TestDir::new(&format!("{tag}-kept"));
    w.app.recovery.root = recovery.to_path_buf();
    move_a(&mut w);
    move_b(&mut w);
    let (placed, unkept) = w.app.rescue_unsaved();
    assert!(unkept.is_empty());
    let json = placed.iter().find(|p| p.to_string_lossy().ends_with(".json")).expect("the edits").clone();
    let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
    saved["edits"].as_array_mut().unwrap().insert(1, serde_json::json!({"page": "p1", "ops": [bad]}));
    let page = saved["edits"][0]["page"].clone();
    saved["edits"][1]["page"] = page;
    std::fs::write(&json, serde_json::to_vec(&saved).unwrap()).unwrap();
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    open(&mut w);
    assert!(w.says(&tr("diagram-recovered")));
    w.click(&tr("diagram-recovered-apply-tip"));
    w.until("the good part is saved", |w| text_on_disk(w).contains("a 15 17"));
    (w, recovery)
}

// spec: EXT-367
#[test]
fn ext_367_kept_edits_with_a_step_that_cannot_be_applied_are_applied_up_to_it_and_the_rest_is_named() {
    let _clock = HeldClock::new();
    for (tag, bad) in [("diagram-refused-invalid", serde_json::json!({"op": "set_text", "id": "a", "text": long()})), ("diagram-refused-unknown", serde_json::json!({"op": "move", "ids": ["zz"], "dx": 1.0, "dy": 0.0}))] {
        // break: the `Some` arm of the rebase reply (an op the add-on refuses); the split of `offer` for an invalid op has its own test in recover.rs
        let (w, _recovery) = offered_with(tag, bad);
        assert!(text_on_disk(&w).contains("b 200 10"), "what comes after the bad step is not applied: {}", text_on_disk(&w));
        let said = toasts(&w);
        assert!(said.contains(".unsaved-edits") && said.contains('2'), "{tag}: {said}");
    }
}

// spec: EXT-367, EXT-356
#[test]
fn ext_367_a_refused_text_of_a_diagram_that_became_a_conflict_copy_is_kept_in_the_recovery_folder() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-refused-conflict", SaveOut::Good);
    let recovery = TestDir::new("diagram-refused-conflict-kept");
    w.app.recovery.root = recovery.to_path_buf();
    refuse_a_text(&mut w);
    move_a(&mut w);
    crate::fsutil::write_atomic(&w.vault.join("Plan.boxes"), b"boxes\na 99 99\nb 200 10\npage p2\nc 10 10\n").unwrap();
    save(&mut w);
    // break: `let_go_of_diagram` forgetting the tab without the text
    let said = toasts(&w);
    let kept = w.app.recovery.root.join(crate::today::today_string()).join("Plan.boxes.unsaved-text.txt");
    assert_eq!(std::fs::read_to_string(&kept).unwrap_or_default(), long(), "{said}");
    assert!(said.contains(&kept.display().to_string()), "{said}");
}

// spec: EXT-367
#[test]
fn ext_367_deleting_another_item_keeps_the_refused_text() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-refused-delete", SaveOut::Good);
    refuse_a_text(&mut w);
    w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().doc.as_mut().unwrap().selected = Some("b".into());
    w.hl.frames(&mut w.app, 2);
    w.click(&tr("diagram-delete-tip"));
    w.until("deleted", |w| tab(w).doc.as_ref().is_some_and(|d| d.in_step() && d.can_undo()));
    // break: the condition of `doc.typing = None` in `delete_selected`
    assert_eq!(typing_of(&w).map(str::len), Some(10_001));
}

// spec: EXT-367, EXT-356, DATA-011
#[test]
fn ext_367_edits_that_went_into_another_file_are_not_written_there_again_when_the_text_cannot_be_kept() {
    for separately in [false, true] {
        let _clock = HeldClock::new();
        let mut w = plan_world(&format!("diagram-refused-copy-once{separately}"), SaveOut::Good);
        let blocked = TestDir::new("diagram-refused-copy-once-blocked");
        std::fs::write(blocked.join("file"), b"in the way").unwrap();
        w.app.recovery.root = blocked.join("file");
        refuse_a_text(&mut w);
        move_a(&mut w);
        let file = w.vault.join("Plan.boxes");
        if separately {
            std::fs::remove_file(&file).unwrap();
            save(&mut w);
            w.app.save_diagram_separately(Path::new("Plan.boxes"));
        } else {
            crate::fsutil::write_atomic(&file, b"boxes\na 99 99\nb 200 10\n").unwrap();
            ask_save(&mut w);
        }
        let copies = |w: &W| files(&w.vault).into_iter().filter(|n| n != "Plan.boxes").count();
        w.hl.frames(&mut w.app, 8);
        w.app.settle_diagrams(crate::app::diagram_save::LEAVE_LIMIT);
        // break: `tab.copied(&built)` in `write_diagram` and in `save_diagram_separately`
        assert_eq!(copies(&w), 1, "{separately}: {}", toasts(&w));
        if separately {
            w.app.save_diagram_separately(Path::new("Plan.boxes"));
            assert_eq!(copies(&w), 1, "the edits are in the copy already");
        }
        assert_eq!(typing_of(&w).map(str::len), Some(10_001), "the text is still there");
        // break: `doc.failed` for a text that cannot be kept in `let_go_of_diagram`
        assert!(tab(&w).doc.as_ref().is_some_and(|d| d.error.is_some()), "{separately}: the tab says what failed");
        close(&mut w);
        assert!(w.says(&tr("diagram-ask-title")), "{separately}: {}", toasts(&w));
        w.click(&tr("diagram-ask-stay"));
        w.until("shown again", |w| matches!(w.view(), crate::app::View::Diagram(_)));
        // the wait of a move: it asks for the save once more and writes what is built
        let _ = w.app.start_rename(Path::new("Plan.boxes"), "Other.boxes");
        w.until("the move is over", |w| !w.app.move_job.running());
        assert_eq!(files(&w.vault).iter().filter(|n| !matches!(n.as_str(), "Plan.boxes" | "Other.boxes")).count(), 1, "{}", toasts(&w));
    }
}

// spec: EXT-367, EXT-356, DATA-011
#[test]
fn ext_356_a_change_after_a_conflict_copy_does_not_go_over_the_other_version() {
    const THEIRS: &[u8] = b"boxes\na 99 99\nb 200 10\n";
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-refused-copy-then-edit", SaveOut::Good);
    let blocked = TestDir::new("diagram-refused-copy-then-edit-blocked");
    std::fs::write(blocked.join("file"), b"in the way").unwrap();
    w.app.recovery.root = blocked.join("file");
    refuse_a_text(&mut w);
    move_a(&mut w);
    crate::fsutil::write_atomic(&w.vault.join("Plan.boxes"), THEIRS).unwrap();
    save(&mut w);
    apply(&mut w, "b", 1.0);
    w.until("b moved", |w| tab(w).doc.as_ref().is_some_and(|d| !d.waits()));
    save(&mut w);
    assert_eq!(on_disk(&w), THEIRS, "{}", toasts(&w));
    assert_eq!(files(&w.vault).len(), 3, "the later change has a copy of its own: {}", toasts(&w));
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_what_is_left_of_partly_applied_kept_edits_is_kept_after_the_rest_is_saved() {
    let _clock = HeldClock::new();
    let (mut w, _recovery) = offered_with("diagram-refused-left", serde_json::json!({"op": "move", "ids": ["zz"], "dx": 1.0, "dy": 0.0}));
    // the worker still writes below the add-on's folder while it ends
    w.ended.wait = true;
    w.until("written", |w| !saving(w));
    let before = on_disk(&w);
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    open(&mut w);
    // break: `holds_rest` in `settle_recovered`: the file is marked as done and nothing is offered
    assert!(w.says(&tr("diagram-recovered")), "{}", toasts(&w));
    w.app.toasts.clear();
    w.click(&tr("diagram-recovered-apply-tip"));
    w.until("named again", |w| toasts(w).contains(".unsaved-edits"));
    assert_eq!(on_disk(&w), before);
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_kept_edits_of_a_file_whose_folder_is_away_can_be_taken_and_stay_for_the_original() {
    let _clock = HeldClock::new();
    let mut w = world("diagram-refused-away", &[("Plan.boxes", PLAN), ("Other.boxes", PLAN)], true, script(SaveOut::Good));
    open(&mut w);
    let recovery = TestDir::new("diagram-refused-away-kept");
    w.app.recovery.root = recovery.to_path_buf();
    move_a(&mut w);
    let (placed, unkept) = w.app.rescue_unsaved();
    assert!(unkept.is_empty());
    let json = placed.iter().find(|p| p.to_string_lossy().ends_with(".json")).expect("the edits").clone();
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    let original = std::fs::read(&json).unwrap();
    let mut saved: serde_json::Value = serde_json::from_slice(&original).unwrap();
    let was = Path::new(saved["file"].as_str().unwrap()).to_path_buf();
    saved["file"] = was.parent().unwrap().join("Gone").join("Plan.boxes").to_string_lossy().into_owned().into();
    std::fs::write(&json, serde_json::to_vec(&saved).unwrap()).unwrap();
    std::fs::remove_file(w.vault.join("Plan.boxes")).unwrap();
    w.app.open(Path::new("Other.boxes"), false);
    w.until("offered", |w| w.app.diagram_tabs.get(Path::new("Other.boxes")).is_some_and(|t| t.shown().is_some() && t.doc.is_some()));
    w.hl.frames(&mut w.app, 2);
    let shown = tr_args("diagram-recovered-away", &[("file", was.parent().unwrap().join("Gone").join("Plan.boxes").display().to_string().as_str())]);
    // break: the `away` offer of `renamed`
    assert!(w.says(&shown), "{}", toasts(&w));
    w.click(&tr("diagram-recovered-apply-tip"));
    w.until("saved", |w| std::fs::read(w.vault.join("Other.boxes")).is_ok_and(|b| b == MOVED));
    // break: `keep_recovered` for an offer that is away
    std::fs::write(&json, &original).unwrap();
    let abs = w.vault.join("Plan.boxes");
    assert!(matches!(super::recover::find(&w.app.recovery.root, Path::new("Plan.boxes"), &abs, PLAN), Some(super::recover::Found::Offer(_))), "kept for the original");
}
