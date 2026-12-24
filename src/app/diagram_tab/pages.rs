//! The pages of a diagram tab (EXT-379, EXT-380, EXT-381): asking for a page, keeping the last few, the layers the person shows, the fit, a link of an item, and the text the canvas
//! tells a screen reader. A page is read once and kept (its [`PageIndex`] is made once, never per frame); the pages kept are bounded by their number and their items.

use super::links::{classify, Link};
use super::pictures::Pictures;
use super::tab::{DiagramTab, Out, Shown, Want, Why, MAX_CACHED_ITEMS, MAX_CACHED_PAGES};
use crate::diagram::{fit_page, PageIndex};
use crate::diagram_canvas::View;
use crate::extension::diagram::{DiagramError, PageRead};
use crate::i18n::{tr, tr_args};
use eframe::egui::Context;

/// The most characters of the texts of a page that a screen reader is told.
const MAX_DESCRIPTION_CHARS: usize = 1500;

/// The most texts looked at for it.
const MAX_DESCRIPTION_TEXTS: usize = 60;

impl DiagramTab {
    /// A request that is on its way is cancelled; the page a reload or a gone picture was getting is then old (EXT-381).
    fn drop_want(&mut self) {
        if let Some(old) = self.want.take() {
            old.reply.cancel();
            if old.why != Why::Switch {
                self.mark_stale(&old.id);
            }
        }
    }

    pub(super) fn mark_stale(&mut self, id: &str) {
        if let Some((_, shown)) = self.cache.iter_mut().find(|(k, _)| k == id) {
            shown.stale = true;
        }
    }

    /// The page shown is about to be left: its pictures (and so its textures) go, and it is asked for again when it is shown again (EXT-380, EXT-381).
    fn hide_current_pictures(&mut self) {
        if let Some(shown) = self.shown_mut() {
            if shown.pictures.release() {
                shown.stale = true;
            }
        }
    }

    /// Asks for the page `id`; a request that is on its way is cancelled. Only the person's choice (`Why::Switch`) is the page the tab goes to: a reload or a gone picture never moves
    /// a person who chose another page meanwhile.
    pub(super) fn request_page(&mut self, id: String, why: Why) {
        if self.session.is_none() {
            return;
        }
        self.drop_want();
        let Some(session) = &self.session else { return };
        if why == Why::Switch {
            self.target = Some(id.clone());
        }
        self.want = Some(Want { reply: session.page(&id), id, why });
    }

    /// Takes in a page that arrived.
    pub(super) fn poll_page(&mut self) {
        let Some(result) = self.want.as_mut().and_then(|w| w.reply.poll()) else { return };
        let Some(want) = self.want.take() else { return };
        match result {
            Ok(read) => self.page_arrived(want.id, read, want.why),
            Err(DiagramError::Cancelled) => {}
            Err(e) => {
                self.mark_stale(&want.id);
                if let Some((_, shown)) = self.cache.iter_mut().find(|(k, _)| *k == want.id) {
                    shown.pictures.request_failed();
                }
                if want.why == Why::Gone {
                    if let Some((_, shown)) = self.cache.iter_mut().find(|(k, _)| *k == want.id) {
                        shown.regot = true;
                    }
                }
                if want.why == Why::Switch {
                    self.target = None;
                }
                if self.current.is_none() {
                    self.stage = super::tab::Stage::Error(e.to_string());
                } else {
                    self.notes.page_error = Some(e.to_string());
                }
            }
        }
    }

    /// A page was read: its index is made once, the person's choice of layers is applied, its pictures are asked for, and it becomes the page shown. A page that a reload or a gone
    /// picture asked for, and that is not the page shown any more, is dropped (its old copy stays, marked old).
    fn page_arrived(&mut self, id: String, read: PageRead, why: Why) {
        let PageRead { mut page, notes } = read;
        if why != Why::Switch && self.current.as_deref() != Some(id.as_str()) {
            self.mark_stale(&id);
            return;
        }
        for layer in &mut page.layers {
            if let Some(visible) = self.layer_choice.get(&(id.clone(), layer.id.clone())) {
                layer.visible = *visible;
            }
        }
        if self.current.as_deref() != Some(id.as_str()) {
            self.leave_page();
            self.hide_current_pictures();
        }
        let Some(session) = &self.session else { return };
        let at = self.cache.iter().position(|(k, _)| *k == id);
        let old = at.map(|i| self.cache.remove(i).1);
        let pictures = Pictures::start(&page, session, old.map(|o| o.pictures));
        let index = PageIndex::new(&page);
        self.cache.push((id.clone(), Shown { page, notes, index, pictures, regot: why == Why::Gone, stale: false }));
        if why == Why::Switch {
            self.fit_due = true;
        }
        self.notes.page_error = None;
        self.current = Some(id);
        self.target = None;
        self.evict();
    }

    /// Keeps the last few pages: the oldest goes first while there are too many or they hold too many items; the page shown never goes.
    fn evict(&mut self) {
        loop {
            let items: usize = self.cache.iter().map(|(_, s)| s.page.items.len()).sum();
            if self.cache.len() <= MAX_CACHED_PAGES && items <= MAX_CACHED_ITEMS {
                return;
            }
            let Some(at) = self.cache.iter().position(|(k, _)| Some(k) != self.current.as_ref()) else { return };
            self.cache.remove(at);
        }
    }

    /// The pictures of the page shown: bytes become decode jobs and textures; a picture that is gone makes the page be asked for again once (EXT-380). A page that is not shown holds
    /// no pictures, so none of them can take the page shown away.
    pub(super) fn poll_pictures(&mut self, ctx: &Context) {
        let Some(shown) = self.shown_mut() else { return };
        shown.pictures.poll(ctx);
        let (gone, regot) = (shown.pictures.has_gone(), shown.regot);
        let Some(id) = self.current.clone().filter(|_| gone) else { return };
        if !regot {
            if self.want.is_none() {
                self.request_page(id, Why::Gone);
            }
        } else {
            let gave_up = self.shown_mut().is_some_and(|s| s.pictures.give_up());
            self.notes.picture_gone |= gave_up;
        }
    }

    /// Shows the page `id`: a page that was read is shown at once (and asked for again when it may be old), another is asked for. The page shown while its reload is on its way stays.
    pub(super) fn goto(&mut self, id: &str) {
        if self.current.as_deref() == Some(id) && self.target.is_none() {
            let getting_it = self.want.as_ref().is_some_and(|w| w.id == id);
            if !getting_it && self.shown().is_some_and(|s| s.stale) {
                self.request_page(id.to_string(), Why::Reload);
            }
            return;
        }
        if let Some(at) = self.cache.iter().position(|(k, _)| k == id) {
            self.drop_want();
            if self.current.as_deref() != Some(id) {
                self.leave_page();
                self.hide_current_pictures();
            }
            let kept = self.cache.remove(at);
            let stale = kept.1.stale;
            self.cache.push(kept);
            self.current = Some(id.to_string());
            self.target = None;
            self.fit_due = true;
            if stale {
                self.request_page(id.to_string(), Why::Reload);
            }
        } else if self.opened.as_ref().is_some_and(|o| o.pages.iter().any(|p| p.id == id)) {
            self.request_page(id.to_string(), Why::Switch);
        }
    }

    /// The page a link named (`[[x.drawio#Page name]]`, EXT-388) is shown once the diagram is open: the first page of that name; a name that is not there is said and the page stays.
    pub(super) fn apply_wanted_page(&mut self) {
        if !matches!(self.stage, super::tab::Stage::Open) {
            return;
        }
        // (a result of the search or a backlink knows the id of its page: the name in its line is shortened and two pages may share it; a page that is gone leaves the first page shown)
        if let Some(id) = self.want_page_id.take() {
            if self.opened.as_ref().is_some_and(|o| o.pages.iter().any(|p| p.id == id)) {
                self.goto(&id);
            }
            return;
        }
        let (Some(opened), Some(name)) = (&self.opened, self.want_page.take()) else { return };
        let found = crate::extension::diagram::find_page(opened, &name).map(|p| p.id.clone());
        match found {
            Some(id) => self.goto(&id),
            None => self.notes.page_error = Some(tr_args("diagram-embed-no-page", &[("name", name.as_str())])),
        }
    }

    /// The next page (`1`) or the one before (`-1`), from the page shown or asked for.
    pub(super) fn step_page(&mut self, delta: isize) {
        let Some(opened) = &self.opened else { return };
        let from = self.target.as_ref().or(self.current.as_ref());
        let at = from.and_then(|id| opened.pages.iter().position(|p| p.id == *id)).unwrap_or(0);
        let to = at.saturating_add_signed(delta).min(opened.pages.len().saturating_sub(1));
        if let Some(page) = opened.pages.get(to) {
            let id = page.id.clone();
            self.goto(&id);
        }
    }

    /// The person shows or hides a layer of the page shown, for this tab only: nothing of the file changes.
    pub(super) fn set_layer(&mut self, layer: &str, visible: bool) {
        let Some(id) = self.current.clone() else { return };
        // (an item that is not seen is not selected: nothing is done to it by a key)
        if !visible && self.selected_item().is_some_and(|i| i.layer == layer) {
            self.leave_page();
        }
        self.layer_choice.insert((id, layer.to_string()), visible);
        if let Some(l) = self.shown_mut().and_then(|s| s.page.layers.iter_mut().find(|l| l.id == layer)) {
            l.visible = visible;
        }
    }

    /// The view that fits the page shown into the canvas of the last frame (EXT-368).
    pub(super) fn fit_now(&mut self) {
        if self.canvas.width() < 1.0 || self.canvas.height() < 1.0 {
            return;
        }
        let Some(shown) = self.shown() else { return };
        let view: View = fit_page(&shown.index, self.canvas, 1.0);
        if view.zoom.is_finite() && view.zoom > 0.0 {
            self.camera.zoom = view.zoom;
            self.camera.offset = (view.origin - self.canvas.min) / view.zoom + view.offset;
            self.fit_due = false;
        }
    }

    /// A click on the link of an item (EXT-379): a page of this diagram is shown, anything else is for the window's opener, which has its own checks.
    pub(super) fn follow(&mut self, link: &str) -> Option<Out> {
        match classify(link) {
            Link::Page(id) if self.opened.as_ref().is_some_and(|o| o.pages.iter().any(|p| p.id == id)) => {
                self.goto(&id);
                None
            }
            Link::Page(_) => Some(Out::Toast(tr("diagram-page-missing"))),
            Link::Url(url) => Some(Out::Url(url)),
            Link::Note { target, heading } => Some(Out::Note { target, heading }),
            Link::Refused(why) => Some(Out::Toast(tr_args("diagram-link-refused", &[("why", why.as_str())]))),
        }
    }

    /// What a screen reader is told of the canvas: the name of the diagram and the page, then the texts of the page, a bounded number of them.
    pub(super) fn describe(&self) -> String {
        let name = self.rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut out = tr_args("diagram-canvas-name", &[("name", name.as_str())]);
        let Some(shown) = self.shown() else { return out };
        out.push_str(&format!(" · {}", shown.page.name));
        let texts = shown.page.items.iter().flat_map(|i| i.texts.iter()).map(|t| t.runs.iter().map(|r| r.text.as_str()).collect::<String>()).filter(|t| !t.trim().is_empty());
        for text in texts.take(MAX_DESCRIPTION_TEXTS) {
            if out.chars().count() >= MAX_DESCRIPTION_CHARS {
                break;
            }
            out.push_str(". ");
            out.push_str(&text.chars().take(200).collect::<String>());
        }
        out.chars().take(MAX_DESCRIPTION_CHARS).collect()
    }
}
