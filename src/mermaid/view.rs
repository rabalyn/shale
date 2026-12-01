//! A diagram on screen (MERM-004, MERM-007): the job that asks the layout helper, the cache of its answers and the
//! block of the reading view. The answer is cached by the text of the block and the colours of the theme (the init
//! directive is in the text), so a diagram is laid out once per theme and not on every frame; a theme change asks again.

use super::draw;
use super::helper::{Request, Response};
use super::paint::PaintList;
use super::theme::Colors;
use super::{fonts, run};
use crate::theme;
use eframe::egui::{self, Id, Sense, Ui};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

/// How many answers are kept; more than this and the cache starts again (a note has a handful of diagrams).
const KEEP: usize = 64;

/// Where a diagram is.
#[derive(Clone, Debug)]
pub enum State {
    /// the helper is still working: the code block is shown meanwhile
    Pending,
    /// ready to paint
    Drawn(Arc<PaintList>),
    /// cannot be drawn: the code block stays, with this line under it (MERM-003)
    Failed(String),
}

static CACHE: Mutex<Option<HashMap<u64, State>>> = Mutex::new(None);

fn key(req: &Request) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    req.text.hash(&mut h);
    serde_json::to_string(&req.colors).unwrap_or_default().hash(&mut h);
    h.finish()
}

fn store(key: u64, state: State) {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(HashMap::new).insert(key, state);
}

/// The state of the diagram of `req`; the first call starts the job (`work` runs on a background thread, JOB-001) and
/// answers `Pending`, and `repaint` is called when the answer is in.
pub fn lookup_with(req: Request, work: impl FnOnce(&Request) -> Response + Send + 'static, repaint: impl FnOnce() + Send + 'static) -> State {
    let k = key(&req);
    {
        let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        if let Some(state) = map.get(&k) {
            return state.clone();
        }
        if map.len() >= KEEP {
            map.clear();
        }
        map.insert(k, State::Pending);
    }
    crate::jobs::run(
        move || work(&req),
        move |result| {
            store(
                k,
                match result {
                    Ok(Response::Drawn(list)) => State::Drawn(Arc::new(list)),
                    Ok(Response::Failed(why)) => State::Failed(why),
                    Err(crash) => State::Failed(format!("the diagram could not be drawn: {crash}")),
                },
            );
            repaint();
        },
    );
    State::Pending
}

/// The state of the diagram in `text` with the colours of the theme that is on, asking Shale's own executable.
pub fn lookup(ctx: &egui::Context, text: &str) -> State {
    let req = Request { text: text.to_string(), colors: Colors::from_palette(&theme::palette()) };
    let ctx = ctx.clone();
    lookup_with(
        req,
        |req| match std::env::current_exe() {
            Ok(exe) => run::run(&exe, req, &fonts::cache_home(), run::TIMEOUT),
            Err(e) => Response::Failed(format!("the diagram could not be drawn: the path of Shale is not known: {e}")),
        },
        move || ctx.request_repaint(),
    )
}

/// What the reading view does with a `mermaid` block.
pub enum Shown {
    /// the diagram is drawn: the block is done
    Diagram,
    /// the code block is shown; this line goes under it when there is one
    Code(Option<String>),
}

/// The block `code` of the reading view: the diagram as wide as the column allows, with a button that opens its code
/// (MERM-007), or `Code` when it is pending, failed or the person asked for the code. `id` names the block.
pub fn reader_block(ui: &mut Ui, id: Id, code: &str, base: f32) -> Shown {
    let open = ui.memory(|m| m.data.get_temp::<bool>(id).unwrap_or(false));
    let state = lookup(ui.ctx(), code);
    match state {
        State::Drawn(list) if !open => {
            let size = draw::fit(&list, ui.available_width());
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            draw::paint(ui, &list, rect);
            let label = egui::RichText::new("Show code").size((base * 0.75).max(9.0)).color(theme::palette().faint);
            if ui.add(egui::Button::new(label).frame(false)).clicked() {
                ui.memory_mut(|m| m.data.insert_temp(id, true));
            }
            Shown::Diagram
        }
        State::Drawn(_) => {
            let label = egui::RichText::new("Show diagram").size((base * 0.75).max(9.0)).color(theme::palette().faint);
            if ui.add(egui::Button::new(label).frame(false)).clicked() {
                ui.memory_mut(|m| m.data.insert_temp(id, false));
            }
            Shown::Code(None)
        }
        State::Pending => Shown::Code(None),
        State::Failed(why) => Shown::Code(Some(why)),
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
