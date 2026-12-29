//! The landing of a jump that opens a place from elsewhere (EDIT-333): a search hit, a heading link, a task, a backlink.
//! The first frame of a note knows the heights above the place only in part (a picture has no size before it is read, a block
//! out of view is estimated), so one scroll ends at the wrong place. The landing scrolls to the place again in every pass until
//! nothing moves for [`SETTLED`] passes, and ends at once when the person does something. It counts passes, never time (DEV-130).
//! When the place is final its line pulses for a moment (EDIT-335), timed by egui's input time.

use eframe::egui::{self, layers::ShapeIdx, Align, Event, Rect, Ui};
use std::cell::Cell;
use std::path::{Path, PathBuf};

/// The passes in a row in which nothing moved, after which the place is final.
const SETTLED: u32 = 20;
/// The most passes a landing takes: a note that never stops moving is left alone then.
const GIVE_UP: u32 = 600;

/// The landing of a tab's editor or reading view.
#[derive(Default)]
pub struct Landing {
    /// a jump was asked for and the view has not seen it yet
    asked: bool,
    follow: Option<Follow>,
    pulse: Option<Pulse>,
}

struct Pulse {
    rel: PathBuf,
    place: usize,
    started: f64,
    /// what `ends_of` found for the place when the pulse was first drawn
    ends: Option<(usize, usize)>,
    /// the length of the note then: an edit ends the pulse
    len: usize,
    drawn: Option<u64>,
}

struct Follow {
    rel: PathBuf,
    /// the place: the char of the note in the editor, the line in the reading view
    place: usize,
    align: Align,
    /// where the place was in the last pass: in the content, on the screen, and how high the content was
    seen: Option<[f32; 3]>,
    still: u32,
    passes: u32,
    /// the pass of the last step: a view that was not drawn in between has ended its landing
    drawn: Option<u64>,
}

/// One pass of the reading view (`Landing::reader_begin`, `Landing::reader_end`).
pub struct ReaderPass {
    /// the line the reading view is to scroll to in this pass
    pub jump: Option<usize>,
    line: Option<usize>,
    slot: Option<ShapeIdx>,
    landed: Cell<Option<Rect>>,
}

impl ReaderPass {
    /// The line whose place the reader is to tell, and where it tells it (`reader::Extras::landing`).
    pub fn wanted(&self) -> Option<(usize, &Cell<Option<Rect>>)> {
        self.line.map(|line| (line, &self.landed))
    }
}

/// Whether the person pressed a key or a button, typed or pasted in this pass.
fn acted(ui: &Ui) -> bool {
    ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { pressed: true, .. } | Event::PointerButton { pressed: true, .. } | Event::Text(_) | Event::Paste(_) | Event::Cut)))
}

/// Whether the person moved the view in this pass.
fn moved(ui: &Ui) -> bool {
    ui.input(|i| i.events.iter().any(|e| matches!(e, Event::MouseWheel { .. } | Event::Touch { .. } | Event::Zoom(_))))
}

impl Landing {
    /// The next jump of the editor opens a place from elsewhere.
    pub fn ask(&mut self) {
        self.asked = true;
        self.follow = None;
        self.pulse = None;
    }

    /// Another scroll is asked for (a restored place, a jump that is no landing): the view is theirs, the follow is over.
    pub fn give_way(&mut self) {
        self.follow = None;
    }

    /// Before the reading view of `rel` is drawn: it lands on the line `jump` if there is one, and takes a place behind the
    /// text for the pulse.
    pub fn reader_begin(&mut self, ui: &Ui, rel: &Path, jump: Option<usize>) -> ReaderPass {
        if let Some(line) = jump {
            self.start(rel, line, Align::TOP);
        }
        let line = self.target().map(|(line, _)| line).or(self.pulsing());
        let slot = self.pulsing().map(|_| ui.painter().add(egui::Shape::Noop));
        ReaderPass { jump, line, slot, landed: Cell::new(None) }
    }

    /// After the reading view was drawn (`len` is the length of the note): the pass of the landing and of the pulse.
    pub fn reader_end(&mut self, ui: &Ui, rel: &Path, len: usize, pass: ReaderPass) {
        let at = pass.landed.get();
        self.step(ui, rel, at, crate::media::look::Looks::of(ui.ctx()).busy());
        if let Some(slot) = pass.slot {
            let column = ui.min_rect().x_range();
            self.pulse(ui, (rel, len), slot, |line| (line, line), |_| at.map(|r| Rect::from_x_y_ranges(column, r.y_range())));
        }
    }

    /// Whether a jump was asked for; it is taken.
    pub fn take_asked(&mut self) -> bool {
        std::mem::take(&mut self.asked)
    }

    /// Start to land on `place` of the note `rel`, at the top or in the middle of the view.
    pub fn start(&mut self, rel: &Path, place: usize, align: Align) {
        self.asked = false;
        self.pulse = None;
        self.follow = Some(Follow { rel: rel.to_path_buf(), place, align, seen: None, still: 0, passes: 0, drawn: None });
    }

    /// The place that is being landed on, and where it goes in the view.
    pub fn target(&self) -> Option<(usize, Align)> {
        self.follow.as_ref().map(|f| (f.place, f.align))
    }

    /// One pass of the note `rel`, inside its scroll area: `at` is where the place is on the screen (`None` while it is outside
    /// what is laid out), `loading` whether a picture that will change the heights is still being read.
    pub fn step(&mut self, ui: &Ui, rel: &Path, at: Option<Rect>, loading: bool) {
        let Some(f) = self.follow.as_mut() else { return };
        let pass = ui.ctx().cumulative_pass_nr();
        let gone = f.rel != rel || f.drawn.is_some_and(|d| pass > d + 1);
        // (the pass of the jump itself may hold the key or the click that asked for it)
        let first = f.drawn.is_none();
        if gone || (!first && acted(ui)) {
            self.follow = None;
            return;
        }
        // a wheel takes the view over: the line pulses where it is
        if !first && moved(ui) {
            self.land(ui);
            return;
        }
        f.drawn = Some(pass);
        if let Some(at) = at {
            let grow = if f.align == Align::TOP { 0.0 } else { 60.0 };
            // (without the smooth scroll: egui goes on with a smooth scroll that was started, over a scroll that is asked for later)
            ui.scroll_to_rect_animation(at.expand2(egui::vec2(0.0, grow)), Some(f.align), egui::style::ScrollAnimation::none());
            let top = ui.min_rect().min.y;
            let now = [at.min.y - top, at.min.y, ui.min_rect().height()];
            let same = f.seen.is_some_and(|was| was.iter().zip(now).all(|(a, b)| (a - b).abs() < 0.5));
            f.still = if same { f.still + 1 } else { 0 };
            f.seen = Some(now);
        }
        // (a picture that is being read asks for a pass itself when it is there)
        if loading {
            f.still = 0;
            return;
        }
        f.passes += 1;
        if f.still >= SETTLED || f.passes >= GIVE_UP {
            self.land(ui);
        } else {
            ui.ctx().request_repaint();
        }
    }

    /// The follow is over: the pulse of the place starts.
    fn land(&mut self, ui: &Ui) {
        let Some(f) = self.follow.take() else { return };
        self.pulse = Some(Pulse { rel: f.rel, place: f.place, started: ui.input(|i| i.time), ends: None, len: 0, drawn: None });
        ui.ctx().request_repaint();
    }

    /// The place whose line pulses.
    pub fn pulsing(&self) -> Option<usize> {
        self.pulse.as_ref().map(|p| p.place)
    }

    /// One pass of the pulse of the note `rel`, inside its scroll area, after the content: the box goes into `slot`, which was
    /// taken behind the text. `len` is the length of the note, `ends_of` finds what the place covers (once), and `around` says
    /// where that is on the screen (`None` while it is not laid out).
    pub fn pulse(&mut self, ui: &Ui, (rel, len): (&Path, usize), slot: ShapeIdx, ends_of: impl FnOnce(usize) -> (usize, usize), around: impl FnOnce((usize, usize)) -> Option<Rect>) {
        let Some(p) = self.pulse.as_mut() else { return };
        let pass = ui.ctx().cumulative_pass_nr();
        let gone = p.rel != rel || p.drawn.is_some_and(|d| pass > d + 1 || len != p.len);
        let elapsed = ui.input(|i| i.time) - p.started;
        if gone || acted(ui) || elapsed >= crate::pulse::DURATION {
            self.pulse = None;
            return;
        }
        p.drawn = Some(pass);
        p.len = len;
        let ends = *p.ends.get_or_insert_with(|| ends_of(p.place));
        if let Some(rect) = around(ends) {
            let k = crate::pulse::intensity(elapsed, crate::pulse::steady(ui.ctx()));
            ui.painter().set(slot, crate::pulse::shapes(rect, k));
        }
        ui.ctx().request_repaint();
    }
}
