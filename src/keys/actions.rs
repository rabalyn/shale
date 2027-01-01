//! The registry of the key actions of sources (EXT-067): the actions of the mail view (`mail.*`) and of
//! the chat's input box (`chat.*`) each are an entry under a key `<addon-id>/<name>` (`shale/mail_reply`,
//! `shale/chat_bold`), and `keys::Action::Source` holds a [`SourceAction`], the handle to it. The actions
//! of the core (`global.*`, `note.*`, ...) stay variants of `keys::Action`.
//!
//! An entry is the row the keymap needs (`keys::Def`: the stored id, the label, the scope, the default
//! keys) and the core row it is listed after (the order of the list of the keybindings, the keyboard view and the
//! export is the one the rows had in `keys::DEFS` before). The view of a built-in source reads its own scope and
//! matches the handle, like `Action::MAIL_REPLY`.
//!
//! What does not change: the stored name of an action is its id in the keymap file (`mail.reply`,
//! `chat.bold`), for an action of an extension its key (`<addon-id>/<name>`).

use super::{Action, Binding, Def, Scope};
use crate::registry::{Error, Key, Live, Registry};
use std::sync::{Arc, Mutex};

/// An action of a source as the registry holds it.
#[derive(Clone)]
pub struct ActionEntry {
    pub def: Def,
    /// the id of the core row the action is listed after; none: at the end of the list
    pub after: Option<&'static str>,
}

/// What a source gives to register an action.
pub struct ActionDesc {
    /// the key, `<addon-id>/<name>`
    pub key: Key,
    /// the name in the keymap file: for an action of an extension the key as text
    pub id: &'static str,
    pub label: &'static str,
    pub scope: Scope,
    pub defaults: &'static [&'static str],
    pub after: Option<&'static str>,
}

/// What an action must be by itself and next to the others: a label, the key as the id of an extension's action, an id that
/// is not another's (also among the actions of the core), and default keys that are bindings.
fn fits(others: &[(&Key, &ActionEntry)], desc: &ActionDesc) -> Result<(), Error> {
    let key = &desc.key;
    if desc.label.is_empty() {
        return Err(Error::Refused(format!("{key} needs a label.")));
    }
    if !key.is_core() && desc.id != key.as_str() {
        return Err(Error::Refused(format!("{key}: the id of an action of an extension is its key, not “{}”.", desc.id)));
    }
    if super::DEFS.iter().any(|d| d.id == desc.id) || others.iter().any(|(_, e)| e.def.id == desc.id) {
        return Err(Error::Refused(format!("“{}” is the name of an action already.", desc.id)));
    }
    if let Some(bad) = desc.defaults.iter().find(|d| Binding::parse(d).is_err()) {
        return Err(Error::Refused(format!("{key}: “{bad}” is no key.")));
    }
    Ok(())
}

fn entry_of(desc: &ActionDesc, handle: SourceAction) -> ActionEntry {
    let def = Def { action: Action::Source(handle), id: desc.id, label: desc.label, scope: desc.scope, defaults: desc.defaults };
    ActionEntry { def, after: desc.after }
}

/// Add an action to a registry; a key or an id that is there already (also among the actions of the core), a missing
/// label, a default key that is no binding, and an id other than the key of an extension's action are refused.
pub fn register(reg: &mut Registry<ActionEntry>, desc: ActionDesc) -> Result<SourceAction, Error> {
    fits(&reg.iter().collect::<Vec<_>>(), &desc)?;
    let handle = SourceAction(reg.len() as u16);
    reg.register(desc.key.clone(), entry_of(&desc, handle))?;
    Ok(handle)
}

/// Register the action of an add-on while the app runs (EXT-091), with the same checks against the actions that are
/// registered now. [`defs`](all_defs) lists it from the next call on.
/// Built for tests only until an add-on declares key actions (the manifest has none yet).
#[cfg(test)]
pub fn register_live(desc: ActionDesc) -> Result<SourceAction, Error> {
    let key = desc.key.clone();
    // the handle is the place the registry gives the key: its old one, else the next
    let handle = SourceAction(actions().place_for(&key) as u16);
    let entry = entry_of(&desc, handle);
    // (an action that comes back as it was is the entry it had: nothing leaks)
    let same = |a: &ActionEntry, b: &ActionEntry| a.after == b.after && (a.def.id, a.def.label, a.def.scope, a.def.defaults) == (b.def.id, b.def.label, b.def.scope, b.def.defaults);
    actions().register(key, entry, |active| fits(active, &desc), same)?;
    Ok(handle)
}

/// Take the action of `key` out of the keymap's lists (EXT-091); the keymap file keeps its entry (EXT-080).
#[cfg(test)]
pub fn unregister_live(key: &Key) -> bool {
    actions().unregister(key)
}

/// A row of the table of the built-in actions.
struct Row {
    id: &'static str,
    label: &'static str,
    scope: Scope,
    defaults: &'static [&'static str],
}

/// The built-in actions of sources: the constants `Action::MAIL_REPLY` and the rows, in the order the list shows them.
macro_rules! source_actions {
    ($($name:ident => $id:literal, $label:literal, $scope:ident, [$($default:literal),*];)*) => {
        source_actions!(@consts 0u16; $($name)*);
        const ROWS: &[Row] = &[$(Row { id: $id, label: $label, scope: source_actions!(@scope $scope), defaults: &[$($default),*] }),*];
    };
    (@scope MailView) => { Scope::MAIL_VIEW };
    (@scope Global) => { Scope::Global };
    (@scope ChatBox) => { Scope::CHAT_BOX };
    (@scope ForgeTree) => { Scope::FORGE_TREE };
    (@scope SharedLists) => { Scope::SHARED_LISTS };
    (@consts $n:expr;) => {};
    (@consts $n:expr; $name:ident $($rest:ident)*) => {
        impl Action {
            pub const $name: Action = Action::Source(SourceAction($n));
        }
        source_actions!(@consts $n + 1; $($rest)*);
    };
}

source_actions! {
    // the buttons of the chat's input box (CHAT-522); the same keys on macOS (Cmd)
    CHAT_BOLD => "chat.bold", "Chat box: Bold button", ChatBox, ["Ctrl+B"];
    CHAT_ITALIC => "chat.italic", "Chat box: Italic button", ChatBox, ["Ctrl+I"];
    CHAT_CODE => "chat.code", "Chat box: Code button", ChatBox, ["Ctrl+E"];
    CHAT_LINK => "chat.link", "Chat box: Link button", ChatBox, ["Ctrl+K"];
    FORGE_STAR => "forge.star", "Forge tree: favourite the chosen repository, or take it off", ForgeTree, ["S"];
    // the views of shared lists (EXT-571), read while their tab or panel has the keyboard; the same order as `shared_lists::keys::Act::ALL`
    SHARED_LISTS_UP => "shared_lists.up", "Shared lists: up", SharedLists, ["Up"];
    SHARED_LISTS_DOWN => "shared_lists.down", "Shared lists: down", SharedLists, ["Down"];
    SHARED_LISTS_FIRST => "shared_lists.first", "Shared lists: to the first", SharedLists, ["Home"];
    SHARED_LISTS_LAST => "shared_lists.last", "Shared lists: to the last", SharedLists, ["End"];
    SHARED_LISTS_PAGE_UP => "shared_lists.page_up", "Shared lists: page up", SharedLists, ["PageUp"];
    SHARED_LISTS_PAGE_DOWN => "shared_lists.page_down", "Shared lists: page down", SharedLists, ["PageDown"];
    SHARED_LISTS_FOLD => "shared_lists.fold", "Shared lists: fold", SharedLists, ["Left"];
    SHARED_LISTS_UNFOLD => "shared_lists.unfold", "Shared lists: unfold", SharedLists, ["Right"];
    SHARED_LISTS_PREV_SECTION => "shared_lists.previous_section", "Shared lists: previous section", SharedLists, ["Ctrl+Up"];
    SHARED_LISTS_NEXT_SECTION => "shared_lists.next_section", "Shared lists: next section", SharedLists, ["Ctrl+Down"];
    SHARED_LISTS_OPEN => "shared_lists.open", "Shared lists: open", SharedLists, ["Enter"];
    SHARED_LISTS_FILTER => "shared_lists.filter", "Shared lists: filter by name", SharedLists, ["Slash"];
    SHARED_LISTS_NEXT_PANE => "shared_lists.next_pane", "Shared lists: next pane", SharedLists, ["Tab"];
    SHARED_LISTS_PREV_PANE => "shared_lists.previous_pane", "Shared lists: previous pane", SharedLists, ["Shift+Tab"];
    SHARED_LISTS_BACK => "shared_lists.back", "Shared lists: back", SharedLists, ["Escape"];
    SHARED_LISTS_REFRESH => "shared_lists.refresh", "Shared lists: refresh", SharedLists, ["F5"];
    SHARED_LISTS_OPEN_PAGE => "shared_lists.open_page", "Shared lists: open the web page", SharedLists, ["O"];
    SHARED_LISTS_ACCOUNT => "shared_lists.account", "Shared lists: open the account", SharedLists, ["Shift+A"];
    SHARED_LISTS_LISTS => "shared_lists.lists", "Shared lists: to the lists", SharedLists, ["L"];
    SHARED_LISTS_TICK => "shared_lists.tick", "Shared lists: tick off or put back", SharedLists, ["Space"];
    SHARED_LISTS_AMOUNT => "shared_lists.amount", "Shared lists: change the amount", SharedLists, ["E"];
    SHARED_LISTS_ADD => "shared_lists.add", "Shared lists: add an entry", SharedLists, ["A"];
    SHARED_LISTS_UNDO => "shared_lists.undo", "Shared lists: take back the last change", SharedLists, ["Ctrl+Z"];
    SHARED_LISTS_WAITING => "shared_lists.waiting", "Shared lists: waiting changes", SharedLists, ["W"];
    // Mail view: the Shift keys come before the bare key of the same letter (egui lets a bare key match with Shift held)
    MAIL_REPLY_ALL => "mail.reply_all", "Reply all", MailView, ["Shift+R"];
    MAIL_FORWARD => "mail.forward", "Forward", MailView, ["Shift+F"];
    MAIL_ATT_SAVE => "mail.attachment_save", "Save the selected attachment to the vault", MailView, ["Shift+O"];
    MAIL_RETRY => "mail.retry", "Retry a mail of the outbox that was not sent (or send it again)", MailView, ["Shift+S"];
    MAIL_UNSENT => "mail.unsent", "Show or hide the sent mails that are only on this computer", MailView, ["Shift+U"];
    MAIL_LOAD => "mail.load", "Load the message (or the list of the folder) from the server", MailView, ["Shift+L"];
    MAIL_NEXT => "mail.next", "Next folder, message or line of the pane with the keyboard", MailView, ["J", "Down"];
    MAIL_PREV => "mail.prev", "Previous folder, message or line of the pane with the keyboard", MailView, ["K", "Up"];
    MAIL_NEXT_FOLDER => "mail.next_folder", "Next folder", MailView, ["Shift+J", "Ctrl+J"];
    MAIL_PREV_FOLDER => "mail.prev_folder", "Previous folder", MailView, ["Shift+K", "Ctrl+K"];
    // H / L step out of / into the pane: the mail folders, the mail list, the open mail (KEY-079)
    MAIL_PANE_OUT => "mail.pane_out", "Out of the pane: the keyboard one pane to the left (folders, list, open mail)", MailView, ["H"];
    MAIL_PANE_IN => "mail.pane_in", "Into the pane: the keyboard one pane to the right (folders, list, open mail)", MailView, ["L"];
    MAIL_MARK => "mail.mark", "Mark the message for a selection", MailView, ["X"];
    MAIL_SEARCH => "mail.search", "Search mail", MailView, ["Slash"];
    MAIL_SEARCH_SCOPE => "mail.search_scope", "Search all folders or this folder", MailView, ["T"];
    MAIL_IMPORT => "mail.import", "Import to vault", MailView, ["I"];
    MAIL_READ => "mail.read", "Mark read or unread", MailView, ["U"];
    MAIL_FLAG => "mail.flag", "Set or clear the flag", MailView, ["S", "F"];
    MAIL_DELETE => "mail.delete", "Delete", MailView, ["D", "Delete"];
    MAIL_DELETE_LOCAL => "mail.delete_local", "Delete the local copy of mails that are deleted on the server", MailView, ["Shift+D"];
    MAIL_MOVE => "mail.move", "Move to a folder", MailView, ["M"];
    MAIL_COMPOSE => "mail.compose", "Write a new mail", MailView, ["C"];
    MAIL_REPLY => "mail.reply", "Reply", MailView, ["R"];
    MAIL_SYNC => "mail.sync", "Sync, or cancel the sync", MailView, ["Ctrl+R"];
    MAIL_ACCOUNTS => "mail.accounts", "Account settings", MailView, ["A"];
    MAIL_UNDO_SEND => "mail.undo_send", "Take back the mail waiting to be sent", MailView, ["Z"];
    MAIL_ATT_NEXT => "mail.attachment_next", "Select the next attachment", MailView, ["CloseBracket"];
    MAIL_ATT_OPEN => "mail.attachment_open", "Open the selected attachment", MailView, ["O"];
    MAIL_EDIT => "mail.edit", "Edit the draft, or take a mail of the outbox back into the editor", MailView, ["E"];
    // The Alt shortcuts of the buttons of the open mail (MAIL-229): a key badge shows at the button while Alt is held (KEY-016)
    MAIL_BTN_IMPORT => "mail.button_import", "Open mail: Import to vault button", MailView, ["Alt+I"];
    MAIL_BTN_CLOSE => "mail.button_close", "Open mail: Close button", MailView, ["Alt+C"];
    MAIL_BTN_REPLY => "mail.button_reply", "Open mail: Reply button", MailView, ["Alt+R"];
    MAIL_BTN_REPLY_ALL => "mail.button_reply_all", "Open mail: Reply all button", MailView, ["Alt+A"];
    MAIL_BTN_FORWARD => "mail.button_forward", "Open mail: Forward button", MailView, ["Alt+F"];
    MAIL_BTN_READ => "mail.button_read", "Open mail: Mark read / unread button", MailView, ["Alt+U"];
    MAIL_BTN_FLAG => "mail.button_flag", "Open mail: Flag / Unflag button", MailView, ["Alt+G"];
    MAIL_BTN_MOVE => "mail.button_move", "Open mail: Move button", MailView, ["Alt+M"];
    MAIL_BTN_DELETE => "mail.button_delete", "Open mail: Delete button", MailView, ["Alt+D"];
    MAIL_MENU => "mail.menu", "Open the menu of the focused or selected row", Global, ["Menu", "Shift+F10"];
}

/// The registry with the actions built into Shale (the order is the one of the constants of [`Action`]).
pub fn builtin() -> Registry<ActionEntry> {
    let mut reg = Registry::new();
    for row in ROWS {
        // `mail.reply` is `shale/mail_reply`
        let key = Key::core(&row.id.replace('.', "_")).expect("a built-in key is valid");
        register(&mut reg, ActionDesc { key, id: row.id, label: row.label, scope: row.scope, defaults: row.defaults, after: (row.scope == Scope::CHAT_BOX).then_some("note.replace") }).expect("the built-in actions do not clash");
    }
    reg
}

/// The registered actions of sources: the built-in ones, then the ones of add-ons that are registered while the app runs
/// (EXT-091).
pub fn actions() -> &'static Live<ActionEntry> {
    crate::registry::live::live_static!(ActionEntry, builtin)
}

/// The rows of every action of the keymap in the order the list shows them: the core's rows, each source action after the core row it names.
/// The order is made again when an action was registered or unregistered since (EXT-091).
pub fn all_defs() -> impl Iterator<Item = &'static Def> {
    // (made again when the registry changed; the registry itself is part of what the order was made from, for the tests' per-thread ones)
    type Made = ((usize, u64), Arc<Vec<&'static Def>>);
    static ORDER: Mutex<Option<Made>> = Mutex::new(None);
    let generation = (std::ptr::from_ref(actions()) as usize, actions().generation());
    let order = {
        let mut cached = ORDER.lock().unwrap_or_else(|e| e.into_inner());
        match &*cached {
            Some((g, order)) if *g == generation => Arc::clone(order),
            _ => {
                let listed = actions().iter();
                let mut all = Vec::new();
                for d in super::DEFS {
                    all.push(d);
                    all.extend(listed.clone().filter(|(_, e)| e.after == Some(d.id)).map(|(_, e)| &e.def));
                }
                all.extend(listed.filter(|(_, e)| e.after.is_none()).map(|(_, e)| &e.def));
                let order = Arc::new(all);
                *cached = Some((generation, Arc::clone(&order)));
                order
            }
        }
    };
    (0..order.len()).map(move |i| order[i])
}

/// A registered key action of a source.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceAction(u16);

impl std::fmt::Debug for SourceAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SourceAction({})", self.key())
    }
}

impl SourceAction {
    /// The action of a key.
    #[cfg(test)]
    pub fn of_key(key: &Key) -> Option<SourceAction> {
        actions().position(key).map(|i| SourceAction(i as u16))
    }

    pub fn entry(self) -> &'static ActionEntry {
        actions().at(self.0 as usize).map(|(_, e)| e).expect("a SourceAction is made from the registry, whose places stay")
    }

    pub fn key(self) -> &'static Key {
        actions().at(self.0 as usize).map(|(k, _)| k).expect("a SourceAction is made from the registry, whose places stay")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-067
    #[test]
    fn ext_067_the_constants_are_the_places_of_the_rows() {
        assert_eq!(actions().len(), ROWS.len());
        for (i, row) in ROWS.iter().enumerate() {
            assert_eq!(actions().at(i).map(|(_, e)| e.def.id), Some(row.id));
        }
        assert_eq!(Action::CHAT_BOLD.def().id, "chat.bold");
        assert_eq!(Action::MAIL_MENU.def().id, "mail.menu");
    }

    fn desc(addon: &str, name: &str, after: Option<&'static str>) -> ActionDesc {
        let key = Key::new(addon, name).unwrap();
        let id: &'static str = Box::leak(key.as_str().to_string().into_boxed_str());
        ActionDesc { key, id, label: "Do the thing", scope: Scope::Global, defaults: &["Ctrl+Alt+F9"], after }
    }

    // spec: EXT-091, EXT-067, EXT-080
    #[test]
    fn ext_091_a_key_action_registered_at_run_time_is_in_the_list_from_the_next_call_and_gone_when_unregistered() {
        let n = super::super::defs().count();
        let before: Vec<&str> = super::super::defs().map(|d| d.id).collect();
        let key = Key::new("liveone", "go").unwrap();
        // (a core row that no built-in action names: the chat box actions are listed after `note.replace`, so one registered later comes after them)
        let core: &'static str = super::super::defs().next().unwrap().id;
        let action = register_live(desc("liveone", "go", Some(core))).unwrap();
        let listed: Vec<&str> = super::super::defs().map(|d| d.id).collect();
        assert_eq!(listed.len(), n + 1);
        let at = listed.iter().position(|id| *id == "liveone/go").unwrap();
        assert_eq!(listed[at - 1], core, "listed after the core row it names, like the built-in ones");
        assert_eq!(action.key(), &key);
        assert_eq!(Action::Source(action).def().id, "liveone/go");
        assert!(super::super::defs().any(|d| d.action == Action::Source(action) && d.defaults == ["Ctrl+Alt+F9"]));
        assert!(register_live(desc("liveone", "go", None)).is_err(), "the key is registered");
        assert!(register_live(ActionDesc { id: "something.else", ..desc("liveone", "other", None) }).is_err(), "the id of an add-on's action is its key");
        assert!(unregister_live(&key) && !unregister_live(&key));
        assert_eq!(super::super::defs().map(|d| d.id).collect::<Vec<_>>(), before, "the built-ins are where they were");
        assert_eq!(action.key(), &key, "a handle made earlier still gives its action");
        assert_eq!(register_live(desc("liveone", "go", None)), Ok(action), "switched on again: the place it had");
        assert!(unregister_live(&key));
    }
}
