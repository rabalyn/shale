//! The command palette (PAL-001 to PAL-015, #1157): one box with a text field and a list of commands, opened with
//! Ctrl+Shift+P, and the same box asking the questions of a command (steps, [`Step`]). The palette knows commands as
//! data: a [`Command`] has an id, a label, a group, a place where it is listed ([`When`]) and what it does
//! ([`Run`]). It imports no feature: a command of a source is handed to the handler its source registered in the
//! app (`ShaleApp::palette_handlers`), and the Global actions of the keymap are listed from [`crate::keys`].

pub mod event;
pub mod fuzzy;
pub mod planner_ui;
pub mod recent;
pub mod steps;
pub mod ui;

#[cfg(test)]
mod builtin_tests;
#[cfg(test)]
mod event_tests;
#[cfg(test)]
mod forge_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;

use crate::keys::{Action, Keymap, Scope};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use event::{EventList, EventPick, EventRow};
pub use steps::{Answer, Flow, Row, Step};

/// The source of the Global actions of the keymap in the ids of the palette (`action:global.new_note`).
pub const ACTION_SOURCE: &str = "action";
/// How many recently used commands come first with an empty field.
pub const RECENT_SHOWN: usize = 10;

/// Where a command is listed (PAL-005).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Always,
    /// the focused pane shows a note
    NoteOpen,
    /// the editor of an editable note has the keyboard (the scope Editor of KEY-051)
    EditorFocused,
    /// the editor has a non-empty selection
    SelectionInEditor,
    /// a folder is known ([`Context::folder`])
    FolderContext,
    /// the note open has an `event:` in its front matter (TPL-086)
    EventNote,
}

/// What the app knows when the box opens (PAL-005): the palette filters by it and does not look at the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub note_open: bool,
    pub editor_focused: bool,
    pub selection: bool,
    /// the open note has an `event:` property (TPL-086)
    pub event_note: bool,
    /// The folder a `FolderContext` command works on, below the vault root (the root is the empty path): the file
    /// list's selected folder, else the folder of the open note, else the root; none without a vault.
    pub folder: Option<PathBuf>,
    /// an add-on can make a new diagram (EXT-513)
    pub new_diagram: bool,
}

impl When {
    /// Is a command with this `when` listed in `context`?
    pub fn met(self, context: &Context) -> bool {
        match self {
            When::Always => true,
            When::NoteOpen => context.note_open,
            When::EditorFocused => context.editor_focused,
            When::SelectionInEditor => context.selection,
            When::FolderContext => context.folder.is_some(),
            When::EventNote => context.note_open && context.event_note,
        }
    }
}

/// What a command does (PAL-006).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    /// What the key of the Global action does (the shortcut path of the app, after the box has closed).
    Action(Action),
    /// Handed to the handler `source` registered, with `key`, the context and, in a flow, the answers.
    Source { source: String, key: String },
}

/// One command of the list (PAL-004).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// `"<source>:<key>"`; the key is opaque to the palette
    pub id: String,
    pub label: String,
    pub group: String,
    pub when: When,
    pub run: Run,
    /// more words that find it and are never shown (LANG-028); empty for none
    pub also: String,
}

impl Command {
    /// A command of `source` that is run by `key`: its id is `"<source>:<key>"` and its run `Run::Source`.
    pub fn of_source(source: &str, key: &str, label: &str, group: &str, when: When) -> Command {
        Command { id: format!("{source}:{key}"), label: label.to_string(), group: group.to_string(), when, run: Run::Source { source: source.to_string(), key: key.to_string() }, also: String::new() }
    }
}

/// The binding of a command of Shale's own that is an action of the note view (`shale:note.bold`), when it has one (PAL-002).
fn own_key(keymap: &Keymap, id: &str) -> Option<String> {
    let (source, key) = split_id(id);
    let action = crate::keys::defs().find(|d| source == "shale" && d.id == key)?.action;
    keymap.bindings(action).first().map(|b| b.display())
}

/// The source and the key of an id: only the first `:` splits (PAL-004). An id with no `:` has no key.
pub fn split_id(id: &str) -> (&str, &str) {
    id.split_once(':').unwrap_or((id, ""))
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub group: String,
    /// the first binding as the Keybindings tab shows it; none for a command with no key
    pub key: Option<String>,
    pub run: Run,
    /// [`Command::also`]
    pub also: String,
    /// the position in the recent list (0 is the newest), when it is in it
    pub recent: Option<usize>,
}

/// The box while it is open.
pub(crate) struct Open {
    pub text: String,
    pub sel: usize,
    pub context: Context,
    /// the step being asked, none for the list of commands
    pub step: Option<ui::Active>,
    /// the text of the last frame, to put the selection back on the first line when it changes
    pub last_text: String,
}

/// The registry of the commands, the recent list and the box (PAL-001 to PAL-015).
#[derive(Default)]
pub struct Palette {
    sources: BTreeMap<String, Vec<Command>>,
    pub(crate) recent: recent::Recent,
    pub(crate) open: Option<Open>,
    /// a Global action chosen in the list, run by the shortcut path of the app once the box is closed
    queued: Option<Action>,
    /// the flow whose handler runs or whose step is asked
    pub(crate) flow: Option<Flow>,
    /// text given before the flow that is asked now and still only in this box: the answers of a flow this one goes on from, and a text handed in (#1509)
    carried: Vec<String>,
    /// the step the handler asked for while it ran
    asked: Option<Step>,
    /// the vault the folders of a `Step::Folder` are read from, and the folders left out of it
    root: Option<PathBuf>,
    skip: Vec<PathBuf>,
    /// the widget that had the keyboard when the box opened, to give it back
    back_to: Option<eframe::egui::Id>,
    /// "Refresh the calendars" was chosen in an event step; the app starts the load (TPL-084)
    refresh: bool,
}

impl Palette {
    /// Replace all commands of `source` with `commands` and leave the other sources alone (PAL-007). An empty list
    /// removes the source's commands. A command whose id does not start with `<source>:`, has a newline in it or
    /// repeats an id of the list is refused and logged; the first of equal ids stays (PAL-004). The refused ids are
    /// returned.
    pub fn set_source(&mut self, source: &str, commands: Vec<Command>) -> Vec<String> {
        let mut refused = vec![];
        let mut kept: Vec<Command> = vec![];
        let prefix = format!("{source}:");
        for c in commands {
            if !c.id.starts_with(&prefix) || c.id.contains('\n') {
                tracing::warn!("palette: the command {:?} is refused: its id does not start with {prefix:?} or has a newline", c.id);
                refused.push(c.id);
            } else if kept.iter().any(|k| k.id == c.id) {
                tracing::warn!("palette: the command {:?} of {source:?} is there twice, the first one stays", c.id);
                refused.push(c.id);
            } else {
                kept.push(c);
            }
        }
        if kept.is_empty() {
            self.sources.remove(source);
        } else {
            self.sources.insert(source.to_string(), kept);
        }
        refused
    }

    /// The commands of the sources (not the Global actions).
    pub fn commands(&self) -> impl Iterator<Item = &Command> {
        self.sources.values().flatten()
    }

    /// Is the box open (a list or a step)?
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The Global action chosen in the list, once: the app runs it the way its key would (PAL-006).
    pub fn take_action(&mut self) -> Option<Action> {
        self.queued.take()
    }

    /// Does a command with this id exist now (a source's or a Global action)?
    fn exists(&self, id: &str) -> bool {
        let (source, key) = split_id(id);
        self.commands().any(|c| c.id == id) || (source == ACTION_SOURCE && crate::keys::defs().any(|d| d.scope == Scope::Global && d.id == key && d.action != Action::CommandPalette && d.action != Action::MAIL_MENU))
    }

    /// The recently used ids, newest first, those that no longer exist left out (PAL-003).
    pub fn recent_ids(&self) -> Vec<String> {
        self.recent.ids().iter().filter(|id| self.exists(id)).cloned().collect()
    }

    /// Every command that is listed in `context`, with its current binding: the Global actions of the keymap, then the
    /// commands of the sources (PAL-002).
    pub fn items(&self, keymap: &Keymap, context: &Context) -> Vec<Item> {
        let recent = self.recent_ids();
        let place = |id: &str| recent.iter().position(|r| r == id);
        let group = crate::i18n::tr("palette-group-global");
        let actions = crate::keys::defs().filter(|d| d.scope == Scope::Global && !matches!(d.action, Action::CommandPalette | Action::MAIL_MENU) && (d.action != Action::NewDiagram || context.new_diagram)).map(|d| {
            let id = format!("{ACTION_SOURCE}:{}", d.id);
            let key = keymap.bindings(d.action).first().map(|b| b.display());
            Item { recent: place(&id), id, label: d.label.to_string(), group: group.clone(), key, run: Run::Action(d.action), also: String::new() }
        });
        let own =
            self.commands().filter(|c| c.when.met(context)).map(|c| Item { recent: place(&c.id), id: c.id.clone(), label: c.label.clone(), group: c.group.clone(), key: own_key(keymap, &c.id), run: c.run.clone(), also: c.also.clone() });
        actions.chain(own).collect()
    }

    /// The list for the text typed: [`fuzzy::order`] over [`Palette::items`].
    pub fn listed(&self, keymap: &Keymap, context: &Context, text: &str) -> Vec<Item> {
        fuzzy::order(self.items(keymap, context), text)
    }

    /// Get ready for a box or a flow: `root` is the vault the folders of a `Step::Folder` come from, `skip` the folders
    /// (vault-relative) it leaves out; the recent list of the device is read for the vault. The widget that has the
    /// keyboard is remembered and gets it back when the box closes.
    pub fn start(&mut self, ctx: &eframe::egui::Context, root: Option<&Path>, skip: Vec<PathBuf>) {
        self.root = root.map(Path::to_path_buf);
        self.skip = skip;
        self.recent = root.map(recent::Recent::load).unwrap_or_default();
        self.back_to = ctx.memory(|m| m.focused());
        self.flow = None;
        self.carried.clear();
    }

    /// Open the box on the list of commands for `context` (after [`Palette::start`]; nothing when it is open).
    pub fn open_box(&mut self, ctx: &eframe::egui::Context, context: Context, root: Option<&Path>, skip: Vec<PathBuf>) {
        if self.open.is_none() {
            self.start(ctx, root, skip);
            self.open = Some(Open { text: String::new(), sel: 0, context, step: None, last_text: String::new() });
        }
    }

    /// Close the box and end the flow: every answer is dropped (PAL-015). The keyboard goes back to where it was.
    pub fn close(&mut self, ctx: &eframe::egui::Context) {
        self.open = None;
        self.flow = None;
        self.carried.clear();
        self.asked = None;
        if let Some(id) = self.back_to.take() {
            ctx.memory_mut(|m| m.request_focus(id));
        }
    }

    /// Note that `id` was run: first in the recent list, on this device (PAL-003).
    pub(crate) fn used(&mut self, id: &str) {
        self.recent.touch(id);
        if let Some(root) = &self.root {
            self.recent.save(root);
        }
    }

    /// The vault and its left-out folders, for the folders of a step.
    pub(crate) fn vault(&self) -> Option<(&Path, &[PathBuf])> {
        self.root.as_deref().map(|r| (r, self.skip.as_slice()))
    }
}
