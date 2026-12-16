//! The registry of the dialogs of sources (EXT-047): the account settings of mail, calendar and
//! feeds, and the event dialog each are an entry under a key `<addon-id>/<name>`, and
//! `app::Modal::Source` holds a [`SourceModal`], a handle to the entry and the state of the dialog
//! as a value of the type the entry says (`MailDialog`, `EventDialog`, ...). The core dialogs
//! (the picker, rename, settings, ...) stay variants of `app::Modal`.
//!
//! An entry holds the function that draws the dialog and runs what it asks for, and whether a
//! password is typed in it (no key of it is recorded, SEC-009). Drawing stays in the core
//! (ADR-0056): an entry names a function of the host.
//!
//! The built-in entries and the typed constructors and accessors of their state are in [`builtin`].

use crate::app::dialog_text::DialogText;
use crate::app::{Modal, ShaleApp};
use crate::registry::{live::Live, Error, Key, Registry};
use eframe::egui::Context;
use std::any::Any;

pub mod builtin;

/// What the app knows about the dialog of a source.
#[derive(Clone)]
pub struct ModalDesc {
    /// the key, `<addon-id>/<name>`
    pub key: Key,
    /// draws the dialog and does what it asks for; false closes it. A state of another type than the entry's own is left open.
    pub draw: fn(&mut ShaleApp, &Context, &mut dyn Any) -> bool,
    /// is a password typed in the dialog (MAIL-041, SEC-009)
    pub secret_input: bool,
    /// what the open dialog holds that would be lost when the vault is left or Shale ends (#1509, DATA-033): a required answer, so a new dialog says it
    pub held: fn(&dyn Any) -> DialogText,
}

impl ModalDesc {
    /// What the dialog in `state` holds. A dialog with a password field ([`Self::secret_input`]) is never `Text`, whatever its function says: what is typed in it is
    /// not written to disk (SEC-009).
    pub fn held_in(&self, state: &dyn Any) -> DialogText {
        match (self.held)(state) {
            DialogText::Text { dialog, .. } if self.secret_input => DialogText::Unwritten { dialog },
            other => other,
        }
    }
}

/// Add a dialog to a registry; a key that is there already is refused.
pub fn register(reg: &mut Registry<ModalDesc>, desc: ModalDesc) -> Result<ModalSource, Error> {
    let key = desc.key.clone();
    reg.register(key, desc).map(|i| ModalSource(i as u16))
}

/// Register the dialog of an add-on while the app runs (EXT-090, EXT-091). The [`ModalSource`] it returns is the place the dialog has
/// for good, even after [`unregister_live`].
pub fn register_live(desc: ModalDesc, same: impl FnOnce(&ModalDesc, &ModalDesc) -> bool) -> Result<ModalSource, Error> {
    let key = desc.key.clone();
    sources().register(key, desc, |_| Ok(()), same).map(|i| ModalSource(i as u16))
}

/// Take the dialog of `key` out of the lists (its add-on was switched off, EXT-090); a dialog that is open stays open.
pub fn unregister_live(key: &Key) -> bool {
    sources().unregister(key)
}

/// The registered dialogs: the built-in ones first, then the ones of add-ons that are registered while the app runs (EXT-090).
pub fn sources() -> &'static Live<ModalDesc> {
    crate::registry::live::live_static!(ModalDesc, builtin::registry)
}

/// A registered dialog of a source.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModalSource(u16);

impl std::fmt::Debug for ModalSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ModalSource({})", self.key())
    }
}

impl ModalSource {
    // the built-in dialogs, in the order `builtin::registry` registers them (checked by a test)
    pub const CALENDARS: ModalSource = ModalSource(0);
    pub const EVENT: ModalSource = ModalSource(1);
    pub const MAIL_ACCOUNTS: ModalSource = ModalSource(2);
    pub const SOCIAL: ModalSource = ModalSource(3);

    /// The dialog of a key.
    pub fn of_key(key: &Key) -> Option<ModalSource> {
        sources().position(key).map(|i| ModalSource(i as u16))
    }

    pub fn descriptor(self) -> &'static ModalDesc {
        sources().at(self.0 as usize).map(|(_, d)| d).expect("a ModalSource is made from the registry, which only grows")
    }

    pub fn key(self) -> &'static Key {
        &self.descriptor().key
    }
}

/// The open dialog of a source: which entry, and its state.
pub struct SourceModal {
    pub source: ModalSource,
    pub state: Box<dyn Any>,
}

impl Modal {
    /// The dialog of a source, with its state.
    pub fn of_source<T: Any>(source: ModalSource, state: T) -> Modal {
        Modal::Source(SourceModal { source, state: Box::new(state) })
    }

    /// Is this the dialog of the source `source`.
    pub fn is_source(&self, source: ModalSource) -> bool {
        matches!(self, Modal::Source(m) if m.source == source)
    }

    /// The state of the dialog of the source `source`, when this is that dialog and its state is a `T`.
    #[cfg(test)]
    pub fn source_state<T: Any>(&self, source: ModalSource) -> Option<&T> {
        match self {
            Modal::Source(m) if m.source == source => m.state.downcast_ref::<T>(),
            _ => None,
        }
    }

    pub fn source_state_mut<T: Any>(&mut self, source: ModalSource) -> Option<&mut T> {
        match self {
            Modal::Source(m) if m.source == source => m.state.downcast_mut::<T>(),
            _ => None,
        }
    }

    /// Is a password typed in this dialog (MAIL-041, SEC-009).
    pub fn is_secret_input(&self) -> bool {
        matches!(self, Modal::Source(m) if m.source.descriptor().secret_input)
    }
}

impl ShaleApp {
    /// Draw the dialog of a source and do what it asks for; false closes it.
    pub(crate) fn source_modal(&mut self, ctx: &Context, modal: &mut SourceModal) -> bool {
        let draw = modal.source.descriptor().draw;
        draw(self, ctx, &mut *modal.state)
    }
}
