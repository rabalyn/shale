//! The registry of the main views of sources (EXT-047): Calendar, Mail, Feeds and Chat each are an
//! entry under a key `<addon-id>/<name>`, and a tab that shows one holds a [`SourceView`]
//! (`app::View::Source`), a handle to the entry and the state of that tab as a [`Payload`] of the
//! source's own type (the feed of a Feeds tab, the room of a chat tab). The core views (notes,
//! drawings, tasks, the graph, ...) stay variants of `app::View`.
//!
//! An entry holds what the window asks of a view: its title, the function that draws its body, what
//! it does with the area it is drawn in (the calendar takes drops), how a tab of it is saved (the
//! stored tab of the state file does not change: `chat` and `feed` fields, the `view` name of the
//! mail view and the calendar) and which keys it leaves alone. Drawing stays in the core
//! (ADR-0056): an entry names functions of the host and has no drawing code of its own.
//!
//! The built-in entries and the typed accessors of their state are in [`builtin`].

use crate::app::{ShaleApp, View};
use crate::registry::{live::Live, Error, Key, Payload, Registry};
use crate::vault_state::SavedTab;
use eframe::egui::{Context, Rect, Ui};
pub mod builtin;

/// What the window knows about the view of a source.
#[derive(Clone)]
pub struct ViewSourceDesc {
    /// the key, `<addon-id>/<name>`
    pub key: Key,
    /// the title of a tab
    pub title: fn(&ShaleApp, &SourceView) -> String,
    /// draws the body of the view
    pub draw: fn(&mut ShaleApp, &mut Ui, &SourceView),
    /// what the view does with the area it is about to be drawn in (a drop area, say)
    pub area: fn(&mut ShaleApp, Rect),
    /// the tab as the state file stores it, without its pin; none: the tab is not saved
    pub saved: fn(&ShaleApp, &SourceView) -> Option<SavedTab>,
    /// are the keys of vim-style normal mode read in this view (EDIT-015)
    pub vim_normal: bool,
    /// when the search and find keys of the main views are read here (KEY-040), where the view differs from the others
    pub main_keys: Option<fn(&ShaleApp, &Context) -> bool>,
    /// does the view have its own keyboard between its panes, so that Ctrl+H and Ctrl+L do not move the focus away (NAV-032)
    pub own_pane_keys: bool,
}

/// Add a view to a registry; a key that is there already is refused.
pub fn register(reg: &mut Registry<ViewSourceDesc>, desc: ViewSourceDesc) -> Result<ViewSource, Error> {
    let key = desc.key.clone();
    reg.register(key, desc).map(|i| ViewSource(i as u16))
}

/// Register the view of an add-on while the app runs (EXT-090, EXT-091). The [`ViewSource`] it returns is the place the
/// view has for good, even after [`unregister_live`]; a view that comes back as the same entry leaks nothing.
pub fn register_live(desc: ViewSourceDesc, same: impl FnOnce(&ViewSourceDesc, &ViewSourceDesc) -> bool) -> Result<ViewSource, Error> {
    let key = desc.key.clone();
    sources().register(key, desc, |_| Ok(()), same).map(|i| ViewSource(i as u16))
}

/// Take the view of `key` out of the lists (its add-on was switched off, EXT-090); a saved tab of it stays as it was (EXT-046).
pub fn unregister_live(key: &Key) -> bool {
    sources().unregister(key)
}

/// The registered views: the built-in ones first, then the ones of add-ons that are registered while the app runs (EXT-090).
pub fn sources() -> &'static Live<ViewSourceDesc> {
    crate::registry::live::live_static!(ViewSourceDesc, builtin::registry)
}

/// A registered view of a source.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ViewSource(u16);

impl std::fmt::Debug for ViewSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ViewSource({})", self.key())
    }
}

impl ViewSource {
    // the built-in views, in the order `builtin::registry` registers them (checked by a test)
    pub const CALENDAR: ViewSource = ViewSource(0);
    pub const MAIL: ViewSource = ViewSource(1);
    pub const SOCIAL: ViewSource = ViewSource(2);
    pub const CHAT: ViewSource = ViewSource(3);
    pub const FORGE: ViewSource = ViewSource(4);

    /// The view of a key.
    pub fn of_key(key: &Key) -> Option<ViewSource> {
        sources().position(key).map(|i| ViewSource(i as u16))
    }

    pub fn descriptor(self) -> &'static ViewSourceDesc {
        sources().at(self.0 as usize).map(|(_, d)| d).expect("a ViewSource is made from the registry, which only grows")
    }

    pub fn key(self) -> &'static Key {
        &self.descriptor().key
    }
}

/// The view of one tab of a source: which source, and the state of this tab.
#[derive(Clone, PartialEq, Debug)]
pub struct SourceView {
    pub source: ViewSource,
    /// the state of the tab, of the type the source says (`None` for a source whose tab has none)
    pub state: Payload,
}

impl SourceView {
    pub fn new(source: ViewSource, state: Payload) -> SourceView {
        SourceView { source, state }
    }

    pub fn descriptor(&self) -> &'static ViewSourceDesc {
        self.source.descriptor()
    }
}

impl View {
    /// The view of a source, with the state of the tab.
    pub fn source(source: ViewSource, state: Payload) -> View {
        View::Source(SourceView::new(source, state))
    }

    /// The registry entry of the source this view belongs to, for a view of a source.
    pub fn source_desc(&self) -> Option<&'static ViewSourceDesc> {
        match self {
            View::Source(s) => Some(s.descriptor()),
            _ => None,
        }
    }

    /// Is this a view of the source `source`.
    pub fn is_source(&self, source: ViewSource) -> bool {
        matches!(self, View::Source(s) if s.source == source)
    }
}

impl ShaleApp {
    /// The title of the tab of a view of a source.
    pub(crate) fn source_title(&self, view: &SourceView) -> String {
        (view.descriptor().title)(self, view)
    }

    /// Draw the body of the tab of a view of a source.
    pub(crate) fn source_view(&mut self, ui: &mut Ui, view: &SourceView) {
        (view.descriptor().draw)(self, ui, view);
    }
}
