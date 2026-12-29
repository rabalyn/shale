//! The lists of the properties card (EDIT-491): the same names and values as the editor's, from the same [`super::catalog`].

use super::catalog::{self, Note};
use super::sources::Shared;
use crate::properties_ui::offers::{Entry, Offers};
use crate::property_doc::Holds;
use crate::search_form::vocab::Vocab;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What a list was built for: the state of the vault, the note, the property (empty: the names) and the front matter.
type Asked = (usize, PathBuf, String, String);

/// The last list built is kept: the card asks on every frame.
pub(super) struct Card {
    shared: Arc<Shared>,
    last: Mutex<Option<(Asked, Arc<Vec<Entry>>)>>,
}

impl Card {
    pub(super) fn new(shared: Arc<Shared>) -> Card {
        Card { shared, last: Mutex::default() }
    }

    fn list(&self, rel: &Path, head: &str, key: &str, build: impl FnOnce(&Vocab, &Note) -> Vec<Entry>) -> Arc<Vec<Entry>> {
        self.shared.want();
        let Some(vocab) = self.shared.vocab() else { return Arc::default() };
        let asked: Asked = (Arc::as_ptr(&vocab) as usize, rel.to_path_buf(), key.to_string(), head.to_string());
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, entries)) = last.as_ref().filter(|(a, _)| *a == asked) {
            return entries.clone();
        }
        let (books, sinks) = (self.shared.books(), self.shared.sinks());
        let entries = Arc::new(build(&vocab, &Note { rel, text: head, books: &books, sinks: &sinks }));
        *last = Some((asked, entries.clone()));
        entries
    }
}

impl Offers for Card {
    fn names(&self, rel: &Path, head: &str) -> Arc<Vec<Entry>> {
        self.list(rel, head, "", |vocab, note| catalog::names(self.shared.table, vocab, note, &[]).into_iter().map(|(key, detail)| Entry { label: key.clone(), value: key, detail }).collect())
    }

    fn many(&self, key: &str) -> bool {
        catalog::find(self.shared.table, key).is_some_and(|p| p.holds == Holds::People)
    }

    fn values(&self, rel: &Path, head: &str, key: &str) -> Arc<Vec<Entry>> {
        self.list(rel, head, key, |vocab, note| {
            let bibs = || vocab.bibs().iter().map(|p| crate::vault::rel_to_string(p)).map(|v| Entry { label: v.clone(), value: v, detail: String::new() }).collect();
            match key {
                // the reading order is a list of names of one folder: the card has no list for it
                "order" => Vec::new(),
                "bibliography" => bibs(),
                _ => catalog::values(self.shared.table, vocab, note, key).into_iter().map(|o| Entry { label: o.label, value: o.value, detail: o.detail }).collect(),
            }
        })
    }
}
