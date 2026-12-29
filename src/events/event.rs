//! The events of the log (DEV-133, DEV-134). A list of what is allowed: a variant has a field for each fact that may be
//! written and for nothing else. Text of a person (typed text, a note's path, a toast, a drawn label) has a field only
//! as an `Option` that its constructor fills when the run opted into content, and a count (`len`) beside it.

use eframe::egui;
use serde::Serialize;

/// A hash of a vault-relative path that names a note without telling its path (FNV-1a over the bytes of the path, `#` and 16
/// hex digits). The same path gives the same name in every run, on every system.
pub fn note_name(rel: &str) -> String {
    let hash = rel.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("#{hash:016x}")
}

/// What `rel` is called in the log: its hash, or the path itself when the run opted into content.
fn note_ref(rel: &str, content: bool) -> String {
    if content {
        rel.to_string()
    } else {
        note_name(rel)
    }
}

/// `text` when the run opted into content.
fn only_in_content(text: &str, content: bool) -> Option<String> {
    content.then(|| text.to_string())
}

/// Input of the person (or of a script), as the window got it.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Input {
    Key {
        key: String,
        mods: String,
        pressed: bool,
        repeat: bool,
    },
    Text {
        len: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Paste {
        len: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Ime {
        len: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Move {
        x: i32,
        y: i32,
    },
    Button {
        button: &'static str,
        pressed: bool,
        x: i32,
        y: i32,
    },
    Scroll {
        dx: i32,
        dy: i32,
    },
    Focus {
        focused: bool,
    },
}

/// The modifiers of a key as `ctrl+alt+shift+cmd` (`cmd` is the Command key of macOS), empty for none.
fn mods_name(m: egui::Modifiers) -> String {
    [(m.ctrl, "ctrl"), (m.alt, "alt"), (m.shift, "shift"), (m.mac_cmd, "cmd")].into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect::<Vec<_>>().join("+")
}

/// Keys that type no character: their names are no typed text.
const NAMED_KEYS: [&str; 18] = ["Enter", "Escape", "Tab", "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown", "Down", "Left", "Right", "Up", "Copy", "Cut", "Paste", "Menu"];

/// What a key is called in the log. Egui sends a `Key` event beside every `Text` event, so the name of a key that types a
/// character would spell the typed text: without content such a key (no ctrl, alt or cmd held; shift alone counts as none) is
/// `char`. Named keys (Enter, arrows, F-keys, ...) and chords keep their name.
fn key_label(key: egui::Key, m: egui::Modifiers, content: bool) -> String {
    let name = key.name();
    let function_key = name.strip_prefix('F').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let chord = m.ctrl || m.alt || m.mac_cmd || m.command;
    if content || chord || function_key || NAMED_KEYS.contains(&name) {
        name.to_string()
    } else {
        "char".to_string()
    }
}

impl Input {
    /// The events of the log that one frame's input makes, in the order of the input.
    pub fn from_raw(events: &[egui::Event], content: bool) -> Vec<Input> {
        let at = |p: egui::Pos2| (p.x.round() as i32, p.y.round() as i32);
        events
            .iter()
            .filter_map(|e| {
                Some(match e {
                    egui::Event::Key { key, pressed, repeat, modifiers, .. } => Input::Key { key: key_label(*key, *modifiers, content), mods: mods_name(*modifiers), pressed: *pressed, repeat: *repeat },
                    egui::Event::Text(t) => Input::Text { len: t.chars().count(), text: only_in_content(t, content) },
                    egui::Event::Paste(t) => Input::Paste { len: t.chars().count(), text: only_in_content(t, content) },
                    egui::Event::Ime(egui::ImeEvent::Commit(t) | egui::ImeEvent::Preedit { text: t, .. }) => Input::Ime { len: t.chars().count(), text: only_in_content(t, content) },
                    egui::Event::PointerMoved(p) => Input::Move { x: at(*p).0, y: at(*p).1 },
                    egui::Event::PointerButton { pos, button, pressed, .. } => {
                        let button = match button {
                            egui::PointerButton::Primary => "primary",
                            egui::PointerButton::Secondary => "secondary",
                            egui::PointerButton::Middle => "middle",
                            egui::PointerButton::Extra1 => "extra1",
                            egui::PointerButton::Extra2 => "extra2",
                        };
                        Input::Button { button, pressed: *pressed, x: at(*pos).0, y: at(*pos).1 }
                    }
                    egui::Event::MouseWheel { delta, .. } => Input::Scroll { dx: delta.x.round() as i32, dy: delta.y.round() as i32 },
                    egui::Event::WindowFocused(focused) => Input::Focus { focused: *focused },
                    _ => return None,
                })
            })
            .collect()
    }
}

/// What the window shows.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Ui {
    /// the view of the active tab changed
    View {
        view: String,
    },
    TabOpened {
        tab: u64,
        view: String,
    },
    TabClosed {
        tab: u64,
    },
    TabActivated {
        tab: u64,
    },
    /// a dialog opened or closed, by the id of its kind
    Modal {
        id: String,
        open: bool,
    },
    Toast {
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// a menu or popup opened or closed
    Menu {
        open: bool,
    },
    /// the keyboard went to a text field or came back; the widget only in content runs
    Focus {
        wants_keys: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        widget: Option<u64>,
    },
}

/// What happens to the vault's data.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum State {
    NoteOpened { note: String },
    NoteSaved { note: String },
    JobBegin { job: String },
    JobEnd { job: String },
}

impl State {
    pub fn note_opened(rel: &str, content: bool) -> State {
        State::NoteOpened { note: note_ref(rel, content) }
    }

    pub fn note_saved(rel: &str, content: bool) -> State {
        State::NoteSaved { note: note_ref(rel, content) }
    }
}

/// One event of the log (format `shale-events` version 1). New fields and kinds may be added, none changes or goes.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    Input(Input),
    /// a step of the `--keys` script was taken; `len` instead of the text of a step that types or carries data
    Step {
        index: usize,
        step: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        len: Option<usize>,
    },
    /// a check or wait of the script ended, or a step failed
    Check {
        index: usize,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    Ui(Ui),
    /// the editor's vim mode changed
    Vim {
        mode: &'static str,
    },
    State(State),
    /// labels that appeared or went this frame (content runs only)
    Drawn {
        appeared: Vec<String>,
        gone: Vec<String>,
    },
    /// input of a frame in which a secret is typed: nothing of it is kept
    Secret,
    /// a flow span (`flow.<flow>.<step>`, DEV-026) was entered or left in a `--dev` run: its name only (DEV-152)
    Span {
        name: String,
        phase: &'static str,
    },
    /// the file of a `--dev` run reached its size cap and stops growing (DEV-151)
    Truncated,
    /// the blind-spot report at the end of a `--dev` run: counts and names of kinds, nothing of the run's content (DEV-154)
    Coverage {
        never: Vec<String>,
        silent_frames: u32,
        dead_clicks: u32,
    },
}

/// The steps that carry typed text or other data of their own: only their verb and length are logged without content.
const DATA_STEPS: [&str; 6] = ["text", "type", "say", "dropdata", "write-config", "spawn-mcp"];

impl Event {
    /// The event of a script step as written (DEV-133): a step that types or carries data is its verb and `len` unless `content`.
    pub fn step(index: usize, raw: &str, content: bool) -> Event {
        match raw.split_once(':') {
            Some((verb, rest)) if !content && DATA_STEPS.contains(&verb) => Event::Step { index, step: format!("{verb}:"), len: Some(rest.chars().count()) },
            _ => Event::Step { index, step: raw.to_string(), len: None },
        }
    }

    /// The outcome of a check; its message names what was drawn, so only a content run keeps it.
    pub fn check(index: usize, ok: bool, message: Option<&str>, content: bool) -> Event {
        Event::Check { index, ok, message: message.and_then(|m| only_in_content(m, content)) }
    }

    pub fn toast(text: &str, content: bool) -> Event {
        Event::Ui(Ui::Toast { text: only_in_content(text, content) })
    }

    /// Drawn labels, each cut to 80 characters (content runs only).
    pub fn drawn(appeared: &[String], gone: &[String]) -> Event {
        let cut = |l: &[String]| l.iter().take(50).map(|s| s.chars().take(80).collect::<String>()).collect();
        Event::Drawn { appeared: cut(appeared), gone: cut(gone) }
    }
}
