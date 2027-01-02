//! The registry of the key scopes of sources (EXT-047): the scope of the mail view, the scope of
//! the chat's input box and the one of the forge tree each are an entry under a key `<addon-id>/<name>` (`shale/mail_view`,
//! `shale/chat_box`), and `keys::Scope::Source` holds a [`SourceScope`], the handle to it. The scopes
//! of the core (everywhere, the file list, the note view, ...) stay variants of `keys::Scope`.
//!
//! An entry holds what the rules of the keymap need to know about the scope: its label in the list
//! of keybindings, the bare keys that are fixed in it, whether it sees only its own keys, whether it
//! overlaps the search and find keys of the main views, whether a text box has the keyboard in it (so
//! a bare key is no binding) and the group of the keyboard view it is shown in.
//!
//! What does not change: the stored names of the keymap file are the ids of the actions
//! (`mail.reply`, `chat.bold`, ...), which are unchanged; the actions of a scope are entries of the
//! registry of `keys::actions` (EXT-067), and their scope is the registered one.

use super::Scope;
use crate::keymap_view::model::Where;
use crate::registry::{Error, Key, Registry};
use eframe::egui::Key as EguiKey;
use std::sync::OnceLock;

/// What the keymap knows about the scope of a source.
#[derive(Clone)]
pub struct ScopeDesc {
    /// the key, `<addon-id>/<name>`
    pub key: Key,
    /// the heading in the list of keybindings
    pub label: &'static str,
    /// bare keys that are fixed in this scope and cannot be given to an action
    pub reserved: &'static [EguiKey],
    /// the keys are read before the Global ones and only while their widget has the keyboard: they shadow a Global key there and
    /// clash with nothing but each other (CHAT-522)
    pub isolated: bool,
    /// the keys are read in a main view that also reads the search and find keys (KEY-040), so they overlap those
    pub overlaps_main_views: bool,
    /// a text box has the keyboard while these keys are read: a binding needs Ctrl or Alt and leaves the keys of text editing alone
    pub text_input: bool,
    /// where the keyboard view shows the keys of the scope
    pub shown_as: Where,
}

/// Add a scope to a registry; a key that is there already or a label that is empty is refused.
pub fn register(reg: &mut Registry<ScopeDesc>, desc: ScopeDesc) -> Result<SourceScope, Error> {
    if desc.label.is_empty() {
        return Err(Error::Refused(format!("{} needs a label.", desc.key)));
    }
    let key = desc.key.clone();
    reg.register(key, desc).map(|i| SourceScope(i as u8))
}

/// The registry with the scopes built into Shale (the order is the one of the constants of [`SourceScope`]).
pub fn builtin() -> Registry<ScopeDesc> {
    let mut reg = Registry::new();
    let core = |name| Key::core(name).expect("a built-in key is valid");
    let all = [
        ScopeDesc { key: core("mail_view"), label: "Mail view", reserved: &[EguiKey::Enter, EguiKey::Escape], isolated: false, overlaps_main_views: true, text_input: false, shown_as: Where::MailView },
        ScopeDesc { key: core("chat_box"), label: "Chat input box (text box has the keyboard)", reserved: &[], isolated: true, overlaps_main_views: false, text_input: true, shown_as: Where::ChatBox },
        ScopeDesc {
            key: core("forge_tree"),
            label: "Forge tree (it has the keyboard: arrows, Home, End and Enter walk it, Tab goes on to the list)",
            reserved: &[EguiKey::Enter, EguiKey::Escape, EguiKey::ArrowLeft, EguiKey::ArrowRight, EguiKey::ArrowUp, EguiKey::ArrowDown, EguiKey::Home, EguiKey::End, EguiKey::Tab],
            isolated: true,
            overlaps_main_views: false,
            text_input: false,
            shown_as: Where::ForgeTree,
        },
        // EXT-571: the keys of the shared lists, read while the view or its panel has the keyboard
        ScopeDesc { key: core("shared_lists"), label: "Shared lists (the view or the panel has the keyboard)", reserved: &[], isolated: true, overlaps_main_views: false, text_input: false, shown_as: Where::SharedLists },
    ];
    for desc in all {
        register(&mut reg, desc).expect("the built-in scopes do not clash");
    }
    reg
}

/// The registered scopes: the built-in ones.
pub fn sources() -> &'static Registry<ScopeDesc> {
    static SOURCES: OnceLock<Registry<ScopeDesc>> = OnceLock::new();
    SOURCES.get_or_init(builtin)
}

/// A registered key scope of a source.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourceScope(u8);

impl std::fmt::Debug for SourceScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SourceScope({})", self.key())
    }
}

impl SourceScope {
    // the built-in scopes, in the order `builtin` registers them (checked by a test)
    pub const MAIL_VIEW: SourceScope = SourceScope(0);
    pub const CHAT_BOX: SourceScope = SourceScope(1);
    pub const FORGE_TREE: SourceScope = SourceScope(2);
    pub const SHARED_LISTS: SourceScope = SourceScope(3);

    /// The scope of a key.
    #[cfg(test)]
    pub fn of_key(key: &Key) -> Option<SourceScope> {
        sources().position(key).map(|i| SourceScope(i as u8))
    }

    pub fn descriptor(self) -> &'static ScopeDesc {
        sources().at(self.0 as usize).map(|(_, d)| d).expect("a SourceScope is made from the registry, which only grows")
    }

    pub fn key(self) -> &'static Key {
        &self.descriptor().key
    }
}

impl Scope {
    /// The scope of the mail view (the keys of the open message and the lists).
    pub const MAIL_VIEW: Scope = Scope::Source(SourceScope::MAIL_VIEW);
    /// The scope of the chat's input box (CHAT-522).
    pub const CHAT_BOX: Scope = Scope::Source(SourceScope::CHAT_BOX);
    /// The scope of the tree of the forge view while it has the keyboard (FRG-297).
    pub const FORGE_TREE: Scope = Scope::Source(SourceScope::FORGE_TREE);
    /// The scope of the shared lists while their view has the keyboard (EXT-571).
    pub const SHARED_LISTS: Scope = Scope::Source(SourceScope::SHARED_LISTS);

    /// The registry entry of a scope of a source.
    pub fn source_desc(self) -> Option<&'static ScopeDesc> {
        match self {
            Scope::Source(s) => Some(s.descriptor()),
            _ => None,
        }
    }
}
