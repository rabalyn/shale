//! The editor's help in the front matter of every note (#1295, EDIT-310 to EDIT-314): the names of the properties (the ones the vault
//! uses, most used first; the book and export properties; the fields of the LaTeX kind the note names) and their values (the notes
//! of the folder for `order`, the template sets, the `.bib` files, the choices of a field, the known words of a property, the values
//! other notes have). They are two lists of the editor's own popup ([`crate::tag_assist::ListAssist`]); the vocabulary of the vault is
//! built on the search worker (QUERY-030), here kept up to date only while a front matter is being typed in. The window gives each
//! note's editor the [`Aid`] of [`Hub::aid`], as it does for a template note (`templates::assist`), so the editor names no feature.

mod card;
mod catalog;
mod context;
mod known;
mod sources;
mod tex;

use crate::properties_ui::offers::Offers;
use crate::search_all::SearchWorker;
use crate::search_form::vocab::{Feed, Vocab};
use crate::tag_assist::{Source, TemplateAid};
use crate::vault::Vault;
use eframe::egui;
use sources::{Ctx, Keys, Shared, Values};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

/// How often a list of values was built on this thread.
#[cfg(test)]
pub(crate) fn builds() -> usize {
    catalog::BUILDS.with(std::cell::Cell::get)
}

/// The vocabulary of the vault for the lists of the front matter, shared with the aids of the notes and with the properties card.
#[derive(Default)]
pub(crate) struct Hub {
    feed: Feed,
    shared: Arc<Shared>,
}

impl Hub {
    /// `table`: what the features say of the properties they read (`app::property_table`).
    pub(crate) fn new(table: catalog::Table) -> Hub {
        Hub { feed: Feed::default(), shared: Arc::new(Shared::new(table)) }
    }

    /// The same lists for the properties card (EDIT-491).
    pub(crate) fn offers(&self) -> Arc<dyn Offers> {
        Arc::new(card::Card::new(self.shared.clone()))
    }

    /// Once a frame: ask the search worker for the vocabulary when a list wanted it, and hand it to the lists when it has come. A
    /// vault that changed while a front matter is typed in is read again, off the window's thread (QUERY-030); nothing is asked while
    /// no front matter is.
    /// The properties card gets the same lists (EDIT-491).
    pub(crate) fn tick(&mut self, ctx: &egui::Context, vault: &Vault, worker: &mut SearchWorker, books: impl FnOnce() -> Vec<String>) {
        crate::properties_ui::offers::install(ctx, self.offers());
        let wanted = self.shared.take_wanted();
        if wanted {
            self.shared.set_books(books());
        }
        if (wanted || self.feed.busy()) && self.feed.sync(vault, worker) {
            self.offer(self.feed.vocab().cloned());
        }
    }

    /// The note properties of the sinks that are on (their add-ons name them in the manifest, EDIT-485).
    pub(crate) fn set_sink_properties(&self, keys: Vec<String>) {
        self.shared.set_sinks(keys);
    }

    /// Give the lists this vocabulary.
    pub(crate) fn offer(&self, vocab: Option<Arc<Vocab>>) {
        self.shared.set_vocab(vocab);
    }

    /// The help of the note `rel` of the vault at `root`.
    pub(crate) fn aid(&self, root: &Path, rel: &Path) -> Arc<dyn TemplateAid> {
        let ctx = Ctx { root: root.to_path_buf(), rel: rel.to_path_buf(), shared: self.shared.clone() };
        Arc::new(Aid { keys: Keys(ctx.clone()), values: Values(ctx) })
    }
}

struct Aid {
    keys: Keys,
    values: Values,
}

impl TemplateAid for Aid {
    fn sources(&self) -> Vec<&dyn Source> {
        Vec::from([&self.keys as &dyn Source, &self.values])
    }

    fn unknown(&self, _text: &str, _window: Range<usize>) -> Vec<Range<usize>> {
        Vec::new()
    }

    fn unknown_hint(&self) -> String {
        String::new()
    }
}

#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod tests;
