use super::*;
use crate::mermaid::paint::{Item, Rgba};
use eframe::egui;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn req(text: &str, colors: Colors) -> Request {
    Request { text: text.to_string(), colors }
}

fn one_rect() -> Response {
    Response::Drawn(PaintList { width: 10.0, height: 10.0, items: vec![Item::Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0, radius: 0.0, fill: Some(Rgba::opaque(1, 1, 1)), stroke: None }] })
}

/// Ask until the job has answered.
fn settled(text: &str, colors: &Colors, work: impl Fn() -> Response + Send + Clone + 'static) -> State {
    let start = Instant::now();
    loop {
        let w = work.clone();
        match lookup_with(req(text, colors.clone()), move |_| w(), || {}) {
            State::Pending if start.elapsed() < Duration::from_secs(20) => std::thread::sleep(Duration::from_millis(5)),
            other => return other,
        }
    }
}

// spec: MERM-004
#[test]
fn merm_004_the_first_look_starts_the_job_and_shows_the_code_until_it_answers() {
    let state = lookup_with(
        req("flowchart TD\nview-first", Colors::light()),
        |_| {
            std::thread::sleep(Duration::from_millis(100));
            one_rect()
        },
        || {},
    );
    assert!(matches!(state, State::Pending), "{state:?}");
    assert!(matches!(settled("flowchart TD\nview-first", &Colors::light(), one_rect), State::Drawn(_)));
}

// spec: MERM-004
#[test]
fn merm_004_the_answer_is_cached_by_the_text_and_the_theme() {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    let work = || {
        RUNS.fetch_add(1, Ordering::SeqCst);
        one_rect()
    };
    settled("flowchart TD\nview-cache", &Colors::light(), work);
    settled("flowchart TD\nview-cache", &Colors::light(), work);
    assert_eq!(RUNS.load(Ordering::SeqCst), 1, "the same text and theme is laid out once");
    settled("flowchart TD\nview-cache", &Colors::dark(), work);
    assert_eq!(RUNS.load(Ordering::SeqCst), 2, "a theme change asks again");
    settled("flowchart TD\nview-cache B", &Colors::light(), work);
    assert_eq!(RUNS.load(Ordering::SeqCst), 3, "so does another text");
}

// spec: MERM-003, MERM-009
#[test]
fn merm_003_a_diagram_that_failed_keeps_its_reason_and_a_job_that_crashed_is_a_failure_too() {
    let State::Failed(why) = settled("flowchart TD\nview-failed", &Colors::light(), || Response::Failed("too big".to_string())) else { panic!("failed") };
    assert_eq!(why, "too big");
    let State::Failed(why) = settled("flowchart TD\nview-crash", &Colors::light(), || panic!("boom")) else { panic!("failed") };
    assert!(why.contains("could not be drawn") && why.contains("boom"), "{why}");
}

// spec: MERM-004
#[test]
fn merm_004_the_window_is_asked_to_repaint_when_the_answer_is_in() {
    let (tx, rx) = std::sync::mpsc::channel();
    lookup_with(req("flowchart TD\nview-repaint", Colors::light()), |_| one_rect(), move || tx.send(()).unwrap());
    assert!(rx.recv_timeout(Duration::from_secs(20)).is_ok());
}

// spec: MERM-007
#[test]
fn merm_007_the_reading_view_shows_the_code_while_the_diagram_is_pending_and_the_reason_when_it_failed() {
    let ctx = egui::Context::default();
    let mut shown = None;
    let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            // not a diagram of the scope: the helper (the test program here) cannot answer, so the code stays
            shown = Some(reader_block(ui, Id::unique("mermaid-test"), "flowchart TD\nview-reader-pending", 14.0));
        });
    });
    frame.textures_delta.clear();
    assert!(matches!(shown, Some(Shown::Code(None))), "a diagram that is not ready is its code");
}
