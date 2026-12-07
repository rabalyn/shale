//! What the headless whole-window tests share (`tab_order_tests`, `sidebar_tests`): a clock and an
//! egui context that run `ShaleApp::run_frame` frame by frame, and real pointer events for
//! clicks and drags.

use crate::app::ShaleApp;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::time::{Duration, Instant};

thread_local! {
    static CLOCK_HELD: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Whether this test thread holds the wall-clock timers of the window ([`HeldClock`]).
pub(crate) fn clock_held() -> bool {
    CLOCK_HELD.with(|c| c.get() > 0)
}

/// Holds the wall-clock timers of the window (the autosave wait, the life of a toast) for this
/// thread while it lives: a test that checks what a frame did or did not do must not depend on
/// how many frames a loaded machine ran in between (DEV-058, #908). A test that checks a timer
/// itself rewinds the clock of what it tests instead (`last_edit`) and does not hold this.
pub(crate) struct HeldClock;

impl HeldClock {
    pub(crate) fn new() -> HeldClock {
        CLOCK_HELD.with(|c| c.set(c.get() + 1));
        HeldClock
    }
}

impl Drop for HeldClock {
    fn drop(&mut self) {
        CLOCK_HELD.with(|c| c.set(c.get() - 1));
    }
}

/// How long `settle` waits for the background jobs before it fails.
const SETTLE_LIMIT: Duration = Duration::from_secs(60);

/// Run `step` (one frame of the window, then the names of the jobs still running, as
/// `ShaleApp::busy_jobs` gives them) until no job is left; fail naming the jobs when `limit` is
/// over. The one wait for background jobs of the headless tests (DEV-041).
pub(crate) fn settle_within(limit: Duration, mut step: impl FnMut() -> Vec<&'static str>) {
    let deadline = Instant::now() + limit;
    loop {
        let busy = step();
        if busy.is_empty() {
            return;
        }
        assert!(Instant::now() < deadline, "background jobs still running after {limit:?}: {}", busy.join(", "));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Run `step` (one frame of the window, then whether what the test waits for is there) until it
/// holds, every 5 ms, for at most 10 s; fail naming `what` after that. For what no job names:
/// the sidebar search and the picker only hand a query to the search worker when a frame runs
/// after the debounce (NAV-024), and a `settle` that sees the worker idle can come before that,
/// on a slow or loaded machine (CI, #659). Fixed sleeps and frame counts break the same way.
pub(crate) fn poll_until(what: &str, mut step: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !step() {
        assert!(Instant::now() < deadline, "never reached: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) struct Headless {
    ctx: egui::Context,
    t: f64,
    /// the text painted in the last frame, and where
    pub text: Vec<(String, Pos2)>,
    /// the filled rectangles painted in the last frame, with their fill
    pub rects: Vec<(Rect, egui::Color32)>,
    /// the mouse cursor the last frame asked for
    pub cursor: egui::CursorIcon,
    /// the wall-clock timers held while the window lives ([`Headless::new_held`])
    _clock: Option<HeldClock>,
    /// the size of the window, 1500 x 900 unless a test asks for another
    size: Vec2,
}

fn collect_text(shape: &egui::Shape, out: &mut Vec<(String, Pos2)>, rects: &mut Vec<(Rect, egui::Color32)>) {
    match shape {
        egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.pos)),
        egui::Shape::Rect(r) if r.fill != egui::Color32::TRANSPARENT => rects.push((r.rect, r.fill)),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect_text(s, out, rects)),
        _ => {}
    }
}

impl Headless {
    pub fn new() -> Headless {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        Headless { ctx, t: 0.0, text: vec![], rects: vec![], cursor: egui::CursorIcon::Default, _clock: None, size: Vec2::new(1500.0, 900.0) }
    }

    /// Like `new`, and the wall-clock timers of the window (the autosave wait, the life of a toast) stand still on this thread
    /// until the `Headless` is dropped: for a fixture whose tests assert a toast or an unsaved note after a wait for a job
    /// (DEV-058, #1084).
    pub fn new_held() -> Headless {
        Headless { _clock: Some(HeldClock::new()), ..Headless::new() }
    }

    /// The egui context the frames run in (to set a drag-and-drop payload or a text selection the way a view does).
    pub fn ctx(&self) -> &egui::Context {
        &self.ctx
    }

    /// A window of this size from the next frame on (a page that is longer than 900 points).
    pub fn set_size(&mut self, size: Vec2) {
        self.size = size;
    }

    /// Run one frame of the window (1500 x 900 unless `set_size` says otherwise) with these events.
    pub fn frame(&mut self, app: &mut ShaleApp, events: Vec<Event>) -> egui::FullOutput {
        self.frame_with(app, events, |_, _| {})
    }

    /// Like `frame`, with a last look at the input of the frame (files dropped through the
    /// window system, a scripted step) before it runs.
    pub fn frame_with(&mut self, app: &mut ShaleApp, events: Vec<Event>, adjust: impl FnOnce(&mut ShaleApp, &mut RawInput)) -> egui::FullOutput {
        self.t += 0.05;
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.t), events, ..Default::default() };
        adjust(app, &mut raw);
        let mut out = self.ctx.run_ui(raw, |ui| app.run_frame(ui));
        out.textures_delta.clear();
        self.cursor = out.platform_output.cursor_icon;
        self.text.clear();
        self.rects.clear();
        out.shapes.iter().for_each(|c| collect_text(&c.shape, &mut self.text, &mut self.rects));
        out
    }

    /// The topmost of the widgets with this accessibility label (a window's own button above the
    /// "Cancel" of its footer): the label's order in the tree is not the order on the screen.
    pub fn find_label_topmost(&mut self, app: &mut ShaleApp, label: &str) -> Rect {
        self.ctx.enable_accesskit();
        let mut out = self.frame(app, vec![]);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        let top = tree.nodes.iter().filter(|(_, n)| n.label() == Some(label)).filter_map(|(_, n)| n.bounds()).min_by(|a, b| a.y0.total_cmp(&b.y0));
        let b = top.unwrap_or_else(|| panic!("no {label:?} on screen"));
        Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32))
    }

    /// The places of the text boxes on screen, from the top left (a test of the layout looks at their width).
    pub fn text_boxes(&mut self, app: &mut ShaleApp) -> Vec<Rect> {
        self.ctx.enable_accesskit();
        let mut out = self.frame(app, vec![]);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        let mut boxes: Vec<Rect> =
            tree.nodes.iter().filter(|(_, n)| n.role() == egui::accesskit::Role::TextInput).filter_map(|(_, n)| n.bounds()).map(|b| Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32))).collect();
        boxes.sort_by(|a, b| a.min.y.total_cmp(&b.min.y).then(a.min.x.total_cmp(&b.min.x)));
        boxes
    }

    /// The place of a widget with this accessibility label (an icon button: its tooltip), if it is on screen.
    pub fn try_label(&mut self, app: &mut ShaleApp, label: &str) -> Option<Rect> {
        self.ctx.enable_accesskit();
        let mut out = self.frame(app, vec![]);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        tree.nodes.iter().find(|(_, n)| n.label() == Some(label)).and_then(|(_, n)| n.bounds()).map(|b| Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32)))
    }

    /// The place of a widget with this accessibility label (an icon button: its tooltip).
    pub fn find_label(&mut self, app: &mut ShaleApp, label: &str) -> Rect {
        self.try_label(app, label).unwrap_or_else(|| panic!("no {label:?} on screen"))
    }

    /// Frames until no background job of the window is left (`ShaleApp::busy_jobs`: the tag
    /// learner that writes `.shale/tag-words.json`, the rescan, the vault check, …), so that no
    /// file or state changes in the middle of a test that looks at it. Call it after `build`
    /// and before looking at the vault's files; it fails after 60 s, naming what still runs.
    pub fn settle(&mut self, app: &mut ShaleApp) {
        settle_within(SETTLE_LIMIT, || {
            self.frame(app, vec![]);
            app.busy_jobs()
        });
    }

    /// `settle`, then frames until `done` holds ([`poll_until`]), then `settle` again for what
    /// the answer started.
    pub fn settle_until(&mut self, app: &mut ShaleApp, what: &str, done: impl Fn(&mut Headless, &mut ShaleApp) -> bool) {
        self.settle(app);
        poll_until(what, || {
            self.frame(app, vec![]);
            done(self, app)
        });
        self.settle(app);
    }

    pub fn frames(&mut self, app: &mut ShaleApp, n: usize) {
        for _ in 0..n {
            self.frame(app, vec![]);
        }
    }

    pub fn button(p: Pos2, b: PointerButton, pressed: bool) -> Event {
        Event::PointerButton { pos: p, button: b, pressed, modifiers: Modifiers::NONE }
    }

    /// Move to `p`, press and release `b` there, and let the window settle.
    pub fn click(&mut self, app: &mut ShaleApp, p: Pos2, b: PointerButton) {
        self.frame(app, vec![Event::PointerMoved(p)]);
        self.frame(app, vec![Self::button(p, b, true)]);
        self.frame(app, vec![Self::button(p, b, false)]);
        self.frames(app, 3);
    }

    /// Press the primary button at `from`, move through `path` and stay at its end with the
    /// button down.
    pub fn press_and_move(&mut self, app: &mut ShaleApp, from: Pos2, path: &[Pos2]) {
        self.frame(app, vec![Event::PointerMoved(from)]);
        self.frame(app, vec![Self::button(from, PointerButton::Primary, true)]);
        for p in path {
            self.frame(app, vec![Event::PointerMoved(*p)]);
        }
        self.frames(app, 2);
    }

    /// `n` points on the way from `from` to `to`, the last one `to`.
    pub fn steps(from: Pos2, to: Pos2, n: u32) -> Vec<Pos2> {
        (1..=n).map(|k| from + (to - from) * (k as f32 / n as f32)).collect()
    }

    /// Let go of the primary button at `at`.
    pub fn release(&mut self, app: &mut ShaleApp, at: Pos2) {
        self.frame(app, vec![Self::button(at, PointerButton::Primary, false)]);
        self.frames(app, 3);
    }
}
