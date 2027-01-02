//! What the headless whole-window tests share (`tab_order_tests`, `sidebar_tests`): a clock and an
//! egui context that run `ShaleApp::run_frame` frame by frame, and real pointer events for
//! clicks and drags.

use crate::app::ShaleApp;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::time::{Duration, Instant};

thread_local! {
    static CLOCK_HELD: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static TIMERS_EXTENDED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Whether this test thread holds the wall-clock timers of the window ([`HeldClock`]).
pub(crate) fn clock_held() -> bool {
    CLOCK_HELD.with(|c| c.get() > 0)
}

/// Whether tests hold autosaves and toasts open while driving the window.
pub(crate) fn timers_extended() -> bool {
    TIMERS_EXTENDED.with(|c| c.get() > 0)
}

/// Holds the wall-clock timers of the window (the autosave wait, the life of a toast) for this
/// thread while it lives: a test that checks what a frame did or did not do must not depend on
/// how many frames a loaded machine ran in between (DEV-058, #908). Tests of the scheduler
/// advance a held clock with ordinary timer durations.
pub(crate) struct HeldClock {
    extend_timers: bool,
}

impl HeldClock {
    pub(crate) fn new() -> HeldClock {
        Self::hold(true)
    }

    fn hold(extend_timers: bool) -> HeldClock {
        CLOCK_HELD.with(|c| c.set(c.get() + 1));
        if extend_timers {
            TIMERS_EXTENDED.with(|c| c.set(c.get() + 1));
        }
        HeldClock { extend_timers }
    }
}

impl Drop for HeldClock {
    fn drop(&mut self) {
        CLOCK_HELD.with(|c| c.set(c.get() - 1));
        if self.extend_timers {
            TIMERS_EXTENDED.with(|c| c.set(c.get() - 1));
        }
    }
}

/// How long `settle` waits for the background jobs before it fails.
const SETTLE_LIMIT: Duration = test_dir::HANG_GUARD;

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
/// holds, every 5 ms, until the hang guard is over (never a speed limit, DEV-130); fail naming `what` after that. For what no job names:
/// the sidebar search and the picker only hand a query to the search worker when a frame runs
/// after the debounce (NAV-024), and a `settle` that sees the worker idle can come before that,
/// on a slow or loaded machine (CI, #659). Fixed sleeps and frame counts break the same way.
pub(crate) fn poll_until(what: &str, mut step: impl FnMut() -> bool) {
    let deadline = Instant::now() + test_dir::HANG_GUARD;
    while !step() {
        assert!(Instant::now() < deadline, "never reached: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The most frames [`Headless::run_asked`] allows a window to ask for.
const MAX_ASKED: usize = 400;

/// What a window asked for in [`Headless::run_asked`].
pub(crate) struct Asked {
    /// The frames it ran, the first one included.
    pub frames: usize,
    /// What the last frame still asked for: none (nothing), or how long until the next frame.
    pub next: Option<Duration>,
    /// Who asked, over all frames: the place of the call in the source and how often, most often first.
    pub causes: Vec<(String, usize)>,
    /// How long each frame but the last waited for the next.
    pub waits: Vec<Duration>,
}

pub(crate) struct Headless {
    ctx: egui::Context,
    t: f64,
    frame_interval: f64,
    /// the text painted in the last frame, and where
    pub text: Vec<(String, Pos2)>,
    /// the filled rectangles painted in the last frame, with their fill
    pub rects: Vec<(Rect, egui::Color32)>,
    /// every other shape painted in the last frame (circles, paths, lines, meshes, curves, rects with or without a fill), by kind, with its bounds
    pub shapes: Vec<(&'static str, Rect)>,
    /// the mouse cursor the last frame asked for
    pub cursor: egui::CursorIcon,
    /// the wall-clock timers held while the window lives ([`Headless::new_held`])
    _clock: Option<HeldClock>,
    /// the size of the window, 1500 x 900 unless a test asks for another
    size: Vec2,
    /// How often something other than a frame (a thread: a chat message, a mail, a job) asked for a frame at once since the
    /// last look ([`Headless::run_asked`] runs a frame for each).
    wakes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// A frame is running: the requests it makes itself are no wake from outside.
    in_frame: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

fn collect_text(shape: &egui::Shape, out: &mut Vec<(String, Pos2)>, rects: &mut Vec<(Rect, egui::Color32)>, shapes: &mut Vec<(&'static str, Rect)>) {
    let kind = match shape {
        egui::Shape::Circle(_) => Some("circle"),
        egui::Shape::Ellipse(_) => Some("ellipse"),
        egui::Shape::LineSegment { .. } => Some("line"),
        egui::Shape::Path(_) => Some("path"),
        egui::Shape::Rect(_) => Some("rect"),
        egui::Shape::Mesh(_) => Some("mesh"),
        egui::Shape::QuadraticBezier(_) | egui::Shape::CubicBezier(_) => Some("curve"),
        _ => None,
    };
    if let Some(kind) = kind {
        shapes.push((kind, shape.visual_bounding_rect()));
    }
    match shape {
        egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.pos)),
        egui::Shape::Rect(r) if r.fill != egui::Color32::TRANSPARENT => rects.push((r.rect, r.fill)),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect_text(s, out, rects, shapes)),
        _ => {}
    }
}

impl Headless {
    pub fn new() -> Headless {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let (wakes, in_frame) = (std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let (count, running) = (wakes.clone(), in_frame.clone());
        ctx.set_repaint_observer(move |info| {
            if info.delay.is_zero() && !running.load(std::sync::atomic::Ordering::SeqCst) {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
        Headless { ctx, t: 0.0, frame_interval: 0.05, text: vec![], rects: vec![], shapes: vec![], cursor: egui::CursorIcon::Default, _clock: None, size: Vec2::new(1500.0, 900.0), wakes, in_frame }
    }

    /// Like `new`, and the wall-clock timers of the window (the autosave wait, the life of a toast) stand still on this thread
    /// until the `Headless` is dropped: for a fixture whose tests assert a toast or an unsaved note after a wait for a job
    /// (DEV-058, #1084).
    pub fn new_held() -> Headless {
        Headless { _clock: Some(HeldClock::new()), ..Headless::new() }
    }

    /// The wall-clock timers run again from now on, for the one test of a fixture that checks that the autosave or a toast really happens.
    pub fn real_timers(&mut self) {
        self._clock = None;
    }

    /// Hold the clock without extending the timer durations, so a test can run to the usual deadlines.
    pub fn new_with_virtual_clock() -> Headless {
        Headless { _clock: Some(HeldClock::hold(false)), ..Headless::new() }
    }

    /// The egui context the frames run in (to set a drag-and-drop payload or a text selection the way a view does).
    pub fn ctx(&self) -> &egui::Context {
        &self.ctx
    }

    /// A window of this size from the next frame on (a page that is longer than 900 points).
    pub fn set_size(&mut self, size: Vec2) {
        self.size = size;
    }

    /// Set how far egui's time advances for each frame driven by the test.
    pub fn set_frame_interval(&mut self, interval: Duration) {
        self.frame_interval = interval.as_secs_f64();
    }

    /// The time of egui for the next frame, normally 0.05 s after the last one. A test that runs a frame of its own through the context
    /// takes it from here, so that the time of egui never goes back (egui asserts that in a debug build).
    pub fn next_time(&mut self) -> f64 {
        self.t += self.frame_interval;
        self.t
    }

    /// Run one frame of the window (1500 x 900 unless `set_size` says otherwise) with these events.
    pub fn frame(&mut self, app: &mut ShaleApp, events: Vec<Event>) -> egui::FullOutput {
        self.frame_with(app, events, |_, _| {})
    }

    /// Like `frame`, with a last look at the input of the frame (files dropped through the
    /// window system, a scripted step) before it runs.
    pub fn frame_with(&mut self, app: &mut ShaleApp, events: Vec<Event>, adjust: impl FnOnce(&mut ShaleApp, &mut RawInput)) -> egui::FullOutput {
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.next_time()), events, ..Default::default() };
        adjust(app, &mut raw);
        self.in_frame.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut out = self.ctx.run_ui(raw, |ui| app.run_frame(ui));
        self.in_frame.store(false, std::sync::atomic::Ordering::SeqCst);
        out.textures_delta.clear();
        self.cursor = out.platform_output.cursor_icon;
        self.text.clear();
        self.rects.clear();
        self.shapes.clear();
        out.shapes.iter().for_each(|c| collect_text(&c.shape, &mut self.text, &mut self.rects, &mut self.shapes));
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

    /// The places of all the widgets with this accessibility label (or, for a plain text, value), the highest on the screen first (a window above a page may have the same
    /// label as a button of the page behind it). Each widget once: the runs of text inside a widget (which carry its text as their value) are not widgets of their own,
    /// and a node that the update of a frame of two passes names twice counts once, with its place from the last pass.
    pub fn labels(&mut self, app: &mut ShaleApp, label: &str) -> Vec<Rect> {
        self.ctx.enable_accesskit();
        let mut out = self.frame(app, vec![]);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        let nodes: std::collections::HashMap<_, _> = tree.nodes.iter().map(|(id, n)| (*id, n)).collect();
        let mut found: Vec<Rect> = nodes
            .values()
            .filter(|n| n.role() != egui::accesskit::Role::TextRun && (n.label() == Some(label) || n.value() == Some(label)))
            .filter_map(|n| n.bounds())
            .map(|b| Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32)))
            .collect();
        found.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
        found
    }

    /// The text of the widget that has the keyboard after a frame: its value, else its label; empty without one.
    pub fn focused_text(&mut self, app: &mut ShaleApp) -> String {
        self.ctx.enable_accesskit();
        let mut out = self.frame(app, vec![]);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        let node = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
        node.and_then(|(_, n)| n.value().or_else(|| n.label())).unwrap_or_default().to_string()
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

    /// Run the window only at the frames it asks for itself (PERF-020), for `span` of the scheduler's
    /// clock: after each frame the clock of the due times and the time of egui move on by what the
    /// frame asked for (`repaint_delay`: none at all ends the run, zero is the next frame at once),
    /// `on_wait` is told by how much (a test that holds a clock of its own moves it there), and the run
    /// ends when the next asked frame would be after `span`. Fails when the window asks for more than
    /// `MAX_ASKED` frames. No wall time passes: a loaded machine changes nothing.
    pub fn run_asked(&mut self, app: &mut ShaleApp, span: Duration, mut on_wait: impl FnMut(Duration)) -> Asked {
        let mut asked = Asked { frames: 0, next: None, causes: vec![], waits: vec![] };
        let mut causes: std::collections::HashMap<String, usize> = Default::default();
        let tally = |causes: &mut std::collections::HashMap<String, usize>, ctx: &egui::Context| {
            for c in ctx.repaint_causes() {
                *causes.entry(format!("{}:{} {}", c.file, c.line, c.reason)).or_default() += 1;
            }
        };
        let mut waited = Duration::ZERO;
        loop {
            let out = self.frame(app, vec![]);
            asked.frames += 1;
            let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
            tally(&mut causes, &self.ctx);
            asked.causes = causes.iter().map(|(k, v)| (k.clone(), *v)).collect();
            asked.causes.sort_by_key(|a| std::cmp::Reverse(a.1));
            assert!(asked.frames <= MAX_ASKED, "the window asked for more than {MAX_ASKED} frames in {span:?}; the last asked after {delay:?}, because of {:?}", asked.causes);
            asked.next = (delay != Duration::MAX).then_some(delay);
            // something outside asked for a frame (the repaint a thread asks for after it queued a message): it runs at once
            if self.wakes.swap(0, std::sync::atomic::Ordering::SeqCst) > 0 {
                continue;
            }
            if delay == Duration::MAX || waited + delay > span {
                return asked;
            }
            // a job that runs takes real time, which the clock of the due times does not: it is waited for, so that a
            // virtual minute does not poll a job that has had a millisecond (the polling of jobs is step 4 of ADR-0066)
            self.settle(app);
            if self.wakes.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                continue;
            }
            crate::scheduler::advance(delay);
            self.t += delay.as_secs_f64();
            waited += delay;
            asked.waits.push(delay);
            on_wait(delay);
        }
    }

    /// How often something outside a frame (a thread) asked for a frame at once since the last call, and forget it: a test that
    /// lets a thread act checks that the window was told (a frame it runs itself proves nothing).
    pub fn take_wakes(&mut self) -> usize {
        self.wakes.swap(0, std::sync::atomic::Ordering::SeqCst)
    }

    pub fn frames(&mut self, app: &mut ShaleApp, n: usize) {
        for _ in 0..n {
            self.frame(app, vec![]);
        }
    }

    /// Press and release `key`, then a few frames.
    pub fn tap(&mut self, app: &mut ShaleApp, key: egui::Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.frames(app, 3);
    }

    /// The label (or value) of the widget that has the keyboard.
    pub fn focused_label(&mut self, app: &mut ShaleApp) -> String {
        self.ctx.enable_accesskit();
        let mut out = self.frame(app, vec![]);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, n)| n.label().or_else(|| n.value())).unwrap_or_default().to_string()
    }

    /// Walk the window with Tab until the menu key opens a menu that has `entry` (UX-002), as a person without a mouse finds
    /// it; false when nothing that Tab reaches has it.
    pub fn menu_by_tab(&mut self, app: &mut ShaleApp, entry: &str) -> bool {
        for _ in 0..300 {
            self.tap(app, egui::Key::Tab, Modifiers::NONE);
            self.tap(app, egui::Key::F10, Modifiers::SHIFT);
            if egui::Popup::is_any_open(&self.ctx) {
                if self.try_label(app, entry).is_some() {
                    return true;
                }
                self.tap(app, egui::Key::Escape, Modifiers::NONE);
            }
        }
        false
    }

    /// Go down the open menu to the entry `entry` and press Enter.
    pub fn choose_entry(&mut self, app: &mut ShaleApp, entry: &str) {
        let mut passed = Vec::new();
        for _ in 0..20 {
            let at = self.focused_label(app);
            if at == entry {
                return self.tap(app, egui::Key::Enter, Modifiers::NONE);
            }
            passed.push(at);
            self.tap(app, egui::Key::ArrowDown, Modifiers::NONE);
        }
        panic!("no entry {entry:?} in the menu: {passed:?}");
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
