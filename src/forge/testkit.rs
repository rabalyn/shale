//! What the tests of the forge views share: a headless window that draws the tab over a source, one frame at a time, and the sources
//! that the tests drive (a fake one with extra updates, one that never answers).

use super::fake::{self, FakeSource};
use super::state::ForgeState;
use super::view::{self, Ask};
use super::*;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::sync::{Arc, Mutex};

/// The fake source, and updates the test puts in by hand (a `forge/changed`, a stale answer, a helper that stopped).
pub struct Scripted {
    pub inner: FakeSource,
    pub extra: Arc<Mutex<Vec<ForgeUpdate>>>,
}

impl ForgeSource for Scripted {
    fn command(&mut self, cmd: ForgeCommand) {
        self.inner.command(cmd);
    }

    fn poll(&mut self) -> Vec<ForgeUpdate> {
        let mut out = self.inner.poll();
        out.extend(std::mem::take(&mut *self.extra.lock().unwrap()));
        out
    }
}

/// A source that is asked and never answers (but what the test puts into `extra`): it counts the commands.
pub struct Silent {
    pub log: Arc<Mutex<Vec<ForgeCommand>>>,
    pub extra: Arc<Mutex<Vec<ForgeUpdate>>>,
}

impl ForgeSource for Silent {
    fn command(&mut self, cmd: ForgeCommand) {
        self.log.lock().unwrap().push(cmd);
    }

    fn poll(&mut self) -> Vec<ForgeUpdate> {
        std::mem::take(&mut *self.extra.lock().unwrap())
    }
}

fn collect_text(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect_text(s, out)),
        _ => {}
    }
}

/// The forge tab in a window, one frame at a time.
pub struct H {
    pub ctx: egui::Context,
    pub t: f64,
    pub st: ForgeState,
    /// The folds of the tree as the vault keeps them, and the width of the tree as the settings keep it.
    pub folds: std::collections::BTreeMap<String, Vec<String>>,
    pub tree_width: Option<u32>,
    pub r: Option<ForgeRef>,
    pub text: Vec<String>,
    /// The texts of the last frame and where they are.
    pub painted: Vec<(String, Rect)>,
    pub width: f32,
    pub height: f32,
    /// The last text a frame put on the clipboard.
    pub copied: Option<String>,
    /// Every command the fake source was given.
    pub log: Arc<Mutex<Vec<ForgeCommand>>>,
    pub extra: Arc<Mutex<Vec<ForgeUpdate>>>,
    /// What the fake source answers to a write and to a look.
    pub plan: Arc<Mutex<fake::Plan>>,
}

impl H {
    /// The two made-up accounts with the fake source, on the issues of the main repository.
    pub fn demo(kind: ItemKind) -> H {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        ctx.options_mut(|o| o.max_passes = std::num::NonZeroUsize::new(3).unwrap());
        let mut st = ForgeState::new();
        st.set_ctx(&ctx);
        st.demo = true;
        st.sync_accounts(&fake::accounts());
        let inner = FakeSource::new(st.waker());
        let log = inner.log.clone();
        let plan = inner.plan.clone();
        let extra: Arc<Mutex<Vec<ForgeUpdate>>> = Arc::default();
        st.set_source(Box::new(Scripted { inner, extra: extra.clone() }));
        let r = Some(ForgeRef::new(fake::FORGEJO, fake::MAIN_REPO, kind));
        H { ctx, t: 0.0, st, folds: Default::default(), tree_width: None, r, text: vec![], painted: vec![], width: 1500.0, height: 700.0, copied: None, log, extra, plan }
    }

    /// The same window with a file of drafts in a folder of its own (the folder goes when the returned guard is dropped).
    pub fn with_drafts(kind: ItemKind) -> (H, test_dir::TestDir) {
        let dir = test_dir::TestDir::new("forge-drafts");
        let mut h = H::demo(kind);
        h.st.composer = super::composer::Composer::new(super::drafts::Store::at(dir.join("forge-drafts").join("drafts.json")));
        (h, dir)
    }

    /// The same window over the file of drafts at `path` (a window of the next run of Shale: what an earlier one saved is there).
    pub fn with_drafts_at(kind: ItemKind, path: std::path::PathBuf) -> H {
        let mut h = H::demo(kind);
        h.st.composer = super::composer::Composer::new(super::drafts::Store::at(path));
        h
    }

    /// Opens the detail of item `id` of the list in a window tall enough to paint what is far down the pane, until its comment box is there.
    pub fn open_item(&mut self, id: &str) {
        self.height = 4000.0;
        let r = self.r.clone().unwrap();
        self.st.ui_of(&r).sel = Some(id.into());
        self.settle("the detail", |h| h.rect("forge:open-browser").is_some());
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// Types into a control of the tab: a click on it, then the text.
    pub fn type_into(&mut self, key: &str, text: &str) {
        self.click(key);
        self.frame(vec![Event::Text(text.into())]);
        self.frame(vec![]);
    }

    /// The writes the source was given, in order.
    pub fn acts(&self) -> Vec<(u64, Act)> {
        self.log.lock().unwrap().iter().filter_map(|c| if let ForgeCommand::Act { send, act, .. } = c { Some((*send, act.clone())) } else { None }).collect()
    }

    /// The looks the source was given.
    pub fn lookups(&self) -> usize {
        self.log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::ActLookup { .. })).count()
    }

    /// The same window over a source that never answers.
    pub fn silent() -> (H, Arc<Mutex<Vec<ForgeCommand>>>) {
        let mut h = H::demo(ItemKind::Issue);
        let log: Arc<Mutex<Vec<ForgeCommand>>> = Arc::default();
        h.st.set_source(Box::new(Silent { log: log.clone(), extra: h.extra.clone() }));
        h.log = log.clone();
        (h, log)
    }

    fn raw(&mut self, events: Vec<Event>) -> RawInput {
        self.t += 0.05;
        RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(self.width, self.height))), time: Some(self.t), events, ..Default::default() }
    }

    fn take(&mut self, mut out: egui::FullOutput) {
        out.textures_delta.clear();
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = Some(t.clone());
            }
        }
        self.painted = crate::reader::tests::shapes_text(&out.shapes);
        self.text.clear();
        for s in &out.shapes {
            collect_text(&s.shape, &mut self.text);
        }
    }

    /// One frame of the tab, as the window does it: the source's updates first, then the view.
    pub fn frame(&mut self, events: Vec<Event>) -> Vec<Ask> {
        self.st.now = fake::NOW;
        self.st.tick();
        let raw = self.raw(events);
        let mut asks = vec![];
        let r = self.r.clone();
        let out = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let mut env = view::Env { place: view::Place::ONLY, vault: None, folds: &mut self.folds, width: &mut self.tree_width };
                asks = view::show(ui, &mut self.st, r.as_ref(), &mut env);
            });
        });
        self.take(out);
        asks
    }

    /// One frame with the tab drawn in two panes side by side, the pane `focused` having the focus: what each of them kept the rectangles of.
    pub fn frame_two(&mut self, focused: usize, events: Vec<Event>) -> [Vec<(String, Rect)>; 2] {
        self.st.now = fake::NOW;
        self.st.tick();
        let raw = self.raw(events);
        let mut kept: [Vec<(String, Rect)>; 2] = Default::default();
        let r = self.r.clone();
        let out = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let all = ui.available_rect_before_wrap();
                let half = Vec2::new(all.width() / 2.0 - 4.0, all.height());
                for (pane, rects) in kept.iter_mut().enumerate() {
                    let rect = Rect::from_min_size(all.min + Vec2::new(pane as f32 * (half.x + 8.0), 0.0), half);
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("pane", pane)));
                    child.set_clip_rect(rect);
                    let place = view::Place { pane, focused: pane == focused };
                    let mut env = view::Env { place, vault: None, folds: &mut self.folds, width: &mut self.tree_width };
                    view::show(&mut child, &mut self.st, r.as_ref(), &mut env);
                    *rects = self.st.rects.clone();
                }
            });
        });
        self.take(out);
        kept
    }

    /// Frames until `done`, or the test fails (the answers of the fake source come one frame later).
    pub fn settle(&mut self, what: &str, done: impl Fn(&H) -> bool) {
        for _ in 0..40 {
            if done(self) {
                return;
            }
            self.frame(vec![]);
        }
        panic!("never: {what}; painted: {:?}", self.text);
    }

    /// Frames until the rows of the list are there.
    pub fn loaded(&mut self) {
        self.settle("the list", |h| h.rect("forge:refresh").is_some() && h.rect_starting("forge:row:").is_some());
        self.frame(vec![]);
    }

    pub fn rect(&self, key: &str) -> Option<Rect> {
        self.st.rects.iter().rev().find(|r| r.0 == key).map(|r| r.1)
    }

    pub fn rect_starting(&self, prefix: &str) -> Option<Rect> {
        self.st.rects.iter().rev().find(|r| r.0.starts_with(prefix)).map(|r| r.1)
    }

    pub fn has(&self, s: &str) -> bool {
        self.text.iter().any(|t| t == s)
    }

    pub fn has_part(&self, s: &str) -> bool {
        self.text.iter().any(|t| t.contains(s))
    }

    /// Presses and releases a key in one frame; the asks of that frame.
    pub fn key(&mut self, key: Key) -> Vec<Ask> {
        let down = |pressed| Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE };
        let mut asks = self.frame(vec![down(true), down(false)]);
        asks.extend(self.frame(vec![]));
        asks
    }

    pub fn click_at(&mut self, p: Pos2) -> Vec<Ask> {
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut asks = vec![];
        for events in [vec![Event::PointerMoved(p)], vec![b(true)], vec![b(false)], vec![]] {
            asks.extend(self.frame(events));
        }
        asks
    }

    /// A click in the middle of a control of the tab.
    pub fn click(&mut self, key: &str) -> Vec<Ask> {
        let p = self.rect(key).unwrap_or_else(|| panic!("no {key}: {:?}", self.st.rects.iter().map(|r| &r.0).collect::<Vec<_>>())).center();
        self.click_at(p)
    }

    /// The `List` commands the source was given, in order.
    pub fn lists(&self) -> Vec<ListKey> {
        self.log.lock().unwrap().iter().filter_map(|c| if let ForgeCommand::List(k) = c { Some(k.clone()) } else { None }).collect()
    }

    pub fn commands(&self) -> Vec<ForgeCommand> {
        self.log.lock().unwrap().clone()
    }

    /// The last `View` command the source was given.
    pub fn last_view(&self) -> Option<Vec<String>> {
        self.log.lock().unwrap().iter().rev().find_map(|c| if let ForgeCommand::View { visible } = c { Some(visible.clone()) } else { None })
    }

    pub fn views(&self) -> usize {
        self.log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::View { .. })).count()
    }

    pub fn ui(&mut self) -> state::ListUi {
        let r = self.r.clone().unwrap();
        self.st.ui_of(&r).clone()
    }
}
