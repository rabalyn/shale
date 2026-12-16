//! The registry of the open actions of sources (EXT-047): "show a day in the calendar", "open a mail
//! the search found", "open a post in its feed", "show a room" each are an entry under a key
//! `<addon-id>/<name>` with the function that does it, and `app::Action::OpenSource` carries the
//! handle and what the entry needs ([`OpenRequest`]: an [`OpenOp`] and a [`Payload`] of the entry's
//! own type) through the queue of actions, so that a source adds an open action by registering an
//! entry and edits no variant of `app::Action`.
//!
//! The built-in entries and the typed constructors and accessors of their payloads are in [`builtin`].

use crate::app::{Action, ShaleApp};
use crate::registry::{live::Live, Error, Key, Payload, Registry};

pub mod builtin;

/// What the app knows about an open action of a source.
#[derive(Clone)]
pub struct OpenDesc {
    /// the key, `<addon-id>/<name>`
    pub key: Key,
    /// does it; a payload of another type than the entry's own does nothing
    pub run: fn(&mut ShaleApp, &Payload),
}

/// Add an open action to a registry; a key that is there already is refused.
pub fn register(reg: &mut Registry<OpenDesc>, desc: OpenDesc) -> Result<OpenOp, Error> {
    let key = desc.key.clone();
    reg.register(key, desc).map(|i| OpenOp(i as u16))
}

/// Register the open action of an add-on while the app runs (EXT-090, EXT-091). The [`OpenOp`] it returns is the place the action has
/// for good, even after [`unregister_live`].
pub fn register_live(desc: OpenDesc, same: impl FnOnce(&OpenDesc, &OpenDesc) -> bool) -> Result<OpenOp, Error> {
    let key = desc.key.clone();
    sources().register(key, desc, |_| Ok(()), same).map(|i| OpenOp(i as u16))
}

/// Take the open action of `key` out of the lists (its add-on was switched off, EXT-090).
pub fn unregister_live(key: &Key) -> bool {
    sources().unregister(key)
}

/// The registered open actions: the built-in ones first, then the ones of add-ons that are registered while the app runs (EXT-090).
pub fn sources() -> &'static Live<OpenDesc> {
    crate::registry::live::live_static!(OpenDesc, builtin::registry)
}

/// A registered open action.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct OpenOp(u16);

impl std::fmt::Debug for OpenOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OpenOp({})", self.key())
    }
}

impl OpenOp {
    // the built-in open actions, in the order `builtin::registry` registers them (checked by a test)
    pub const CALENDAR_DAY: OpenOp = OpenOp(0);
    pub const CALENDAR_EVENT: OpenOp = OpenOp(1);
    pub const FEED_POST: OpenOp = OpenOp(2);
    pub const FEED: OpenOp = OpenOp(3);
    pub const POST: OpenOp = OpenOp(4);
    pub const CHAT_ROOM: OpenOp = OpenOp(5);
    pub const CHAT_MESSAGE: OpenOp = OpenOp(6);
    pub const MAIL_MESSAGE: OpenOp = OpenOp(7);
    pub const MAIL_FOLDER: OpenOp = OpenOp(8);
    pub const FORGE_ITEM: OpenOp = OpenOp(9);

    /// The open action of a key.
    pub fn of_key(key: &Key) -> Option<OpenOp> {
        sources().position(key).map(|i| OpenOp(i as u16))
    }

    pub fn descriptor(self) -> &'static OpenDesc {
        sources().at(self.0 as usize).map(|(_, d)| d).expect("an OpenOp is made from the registry, which only grows")
    }

    pub fn key(self) -> &'static Key {
        &self.descriptor().key
    }
}

/// An open action with what it needs: the content of `Action::OpenSource`.
#[derive(Clone)]
pub struct OpenRequest {
    pub op: OpenOp,
    pub arg: Payload,
}

impl Action {
    /// The action that runs the open action `op` with `arg`.
    pub fn open_source(op: OpenOp, arg: Payload) -> Action {
        Action::OpenSource(OpenRequest { op, arg })
    }

    /// The payload of an open action of the entry `op`, of type `T`.
    #[cfg(test)]
    pub fn open_arg<T: std::any::Any>(&self, op: OpenOp) -> Option<&T> {
        match self {
            Action::OpenSource(r) if r.op == op => r.arg.get::<T>(),
            _ => None,
        }
    }

    /// Is this an open action of a source.
    pub fn is_open_source(&self, op: OpenOp) -> bool {
        matches!(self, Action::OpenSource(r) if r.op == op)
    }
}

impl ShaleApp {
    /// Run an open action of a source.
    pub(crate) fn run_open_source(&mut self, req: OpenRequest) {
        (req.op.descriptor().run)(self, &req.arg);
    }
}
