//! The landing of a jump that opens a place from elsewhere (EDIT-333): a search hit, a heading link, a task, a backlink.
//! The first frame of a note knows the heights above the place only in part (a picture has no size before it is read, a block
//! out of view is estimated), so one scroll ends at the wrong place. The landing scrolls to the place again in every pass until
//! nothing moves for [`SETTLED`] passes, and ends at once when the person does something. It counts passes, never time (DEV-130).

use eframe::egui::{self, Align, Event, Rect, Ui};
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

/// Whether the person did something in this pass that takes the view over from a jump.
fn taken_over(ui: &Ui) -> bool {
    ui.input(|i| {
        i.events.iter().any(|e| matches!(e, Event::Key { pressed: true, .. } | Event::PointerButton { pressed: true, .. } | Event::Text(_) | Event::Paste(_) | Event::Cut | Event::MouseWheel { .. } | Event::Touch { .. } | Event::Zoom(_)))
    })
}

impl Landing {
    /// The next jump of the editor opens a place from elsewhere.
    pub fn ask(&mut self) {
        self.asked = true;
        self.follow = None;
    }

    /// Whether a jump was asked for; it is taken.
    pub fn take_asked(&mut self) -> bool {
        std::mem::take(&mut self.asked)
    }

    /// Start to land on `place` of the note `rel`, at the top or in the middle of the view.
    pub fn start(&mut self, rel: &Path, place: usize, align: Align) {
        self.asked = false;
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
        if gone || (f.drawn.is_some() && taken_over(ui)) {
            self.follow = None;
            return;
        }
        f.drawn = Some(pass);
        if let Some(at) = at {
            let grow = if f.align == Align::TOP { 0.0 } else { 60.0 };
            ui.scroll_to_rect_animation(at.expand2(egui::vec2(0.0, grow)), Some(f.align), ui.style().scroll_animation);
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
            self.follow = None;
        } else {
            ui.ctx().request_repaint();
        }
    }
}
