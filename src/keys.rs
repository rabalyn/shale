//! The key registry (KEY-001…009): every user-definable action with its id, label, scope and
//! default bindings, and the [`Keymap`] that holds the user's changes and finds the action a
//! key press belongs to.
//!
//! To add an action: one line in `actions!` below (variant, stable id, label, scope, defaults),
//! then `keymap.poll(input, scope)` in the code of that scope already returns it. A sequence is
//! a default like `"Space f f"`; a new scope is a variant of [`Scope`] plus its name.

use crate::keymap_view::Layout;
use crate::typed_ahead::{self, TypedAhead};
use eframe::egui::{Event, InputState, Key, Modifiers};
use std::collections::{BTreeMap, HashMap};

pub mod actions;
pub mod sources;

pub use actions::{all_defs as defs, SourceAction};
pub use sources::SourceScope;

/// Where a binding is active. A [`Scope::Global`] key wins over every other scope.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Scope {
    Global,
    FileList,
    SearchResults,
    /// The list windows with a search field (NAV-049): the pickers (NAV-020, NAV-022), the quick switcher (NAV-021) and the font list.
    /// The field has the keyboard, so a key here is an arrow, Enter, Esc or a chord with Ctrl or Alt.
    ListWindow,
    /// The scope of a source (EXT-047): the mail view, the chat's input box, ...: a handle to its registry entry, which says
    /// what the rules of the keymap need to know (`keys::sources`). The scopes of the sources built in are [`Scope::MAIL_VIEW`]
    /// and [`Scope::CHAT_BOX`].
    Source(SourceScope),
    /// The search and find keys (KEY-040): sequences with Space as the leader (or a Ctrl / Alt chord), read in every main
    /// view (editor in normal mode, reading view, mail, calendar, Feeds, tasks, graph, …) while no text field has the keyboard.
    MainViews,
    /// The buttons of a note (KEY-014): active while the focused pane shows a note, in the editor and in the reading view.
    NoteView,
    /// The keys that only make sense while the text of an editable note is being edited (KEY-051): active while the
    /// editor has the keyboard. The one scope that may shadow a Global key (`Keymap::shadows_of`, KEY-052).
    Editor,
    /// Vim-lite normal mode (EDIT-015): sequences that start with Space.
    EditorNormal,
    /// The keys of the boards (KEY-078): active while a board has the keyboard and no text field does. It overlaps Global
    /// only, so its bare Shift keys (Shift+H / Shift+L move a card) clash with nothing of the views.
    Boards,
}

impl Scope {
    /// The scopes in the order the keybindings list shows them.
    pub const ALL: [Scope; 13] = [
        Scope::Global,
        Scope::FileList,
        Scope::SearchResults,
        Scope::ListWindow,
        Scope::MAIL_VIEW,
        Scope::MainViews,
        Scope::NoteView,
        Scope::Editor,
        Scope::EditorNormal,
        Scope::Boards,
        Scope::FORGE_TREE,
        Scope::SHARED_LISTS,
        Scope::CHAT_BOX,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Scope::Global => "Everywhere",
            Scope::FileList => "File list (Ctrl+Shift+E)",
            Scope::SearchResults => "Search results",
            Scope::ListWindow => "List windows (pickers, quick switcher)",
            Scope::Source(s) => s.descriptor().label,
            Scope::MainViews => "Main views (search and find)",
            Scope::NoteView => "Note view",
            Scope::Editor => "Editor (text box has the keyboard)",
            Scope::EditorNormal => "Vim-style editing, normal mode",
            Scope::Boards => "Boards (a board has the keyboard)",
        }
    }

    /// Bare keys that are fixed in this scope and cannot be given to an action.
    fn reserved(self) -> &'static [Key] {
        match self {
            Scope::Global => &[],
            Scope::FileList => &[Key::Enter, Key::Escape],
            Scope::SearchResults => &[Key::Enter, Key::Escape, Key::Slash],
            Scope::ListWindow => &[],
            Scope::Source(s) => s.descriptor().reserved,
            Scope::MainViews => &[],
            Scope::NoteView | Scope::Editor => &[],
            Scope::Boards => &[Key::Enter, Key::Escape, Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown],
            // every key vim-lite uses in normal mode (EDIT-011…014), with or without Shift; but see
            // `Keymap::check`: Shift+K is no vim key (the link preview has it, EDIT-033)
            Scope::EditorNormal => &[
                Key::H,
                Key::J,
                Key::K,
                Key::L,
                Key::W,
                Key::B,
                Key::G,
                Key::N,
                Key::O,
                Key::I,
                Key::A,
                Key::X,
                Key::V,
                Key::P,
                Key::D,
                Key::Y,
                Key::U,
                Key::C,
                Key::E,
                Key::Num0,
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
                Key::Colon,
                Key::Slash,
                Key::Escape,
                Key::Enter,
                Key::Backspace,
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::ArrowUp,
                Key::ArrowDown,
            ],
        }
    }

    /// Two scopes can see the same key press when they are the same, one is Global, they are
    /// the note view, the editor and vim-style normal mode (the editor shows a note, KEY-014, KEY-051), or one is the
    /// main views (KEY-040), which are read in the mail view, the note view, the editor and normal mode. The chat box sees only itself. Symmetric.
    pub(crate) fn overlaps(self, other: Scope) -> bool {
        // the keys of a scope that is read before the Global ones and only while its widget has the keyboard (the chat box,
        // CHAT-522) shadow a Global key there and clash with nothing but each other
        let isolated = |s: Scope| s.source_desc().is_some_and(|d| d.isolated);
        if isolated(self) || isolated(other) {
            return self == other;
        }
        let in_note = |s: Scope| matches!(s, Scope::NoteView | Scope::Editor | Scope::EditorNormal);
        // the scope of a source whose view also reads the search and find keys (the mail view, KEY-040)
        let in_main = |s: Scope| s.source_desc().is_some_and(|d| d.overlaps_main_views);
        self == other
            || self == Scope::Global
            || other == Scope::Global
            || (in_note(self) && in_note(other))
            || (self == Scope::MainViews && in_main(other))
            || (other == Scope::MainViews && in_main(self))
            || (self == Scope::MainViews && in_note(other))
            || (other == Scope::MainViews && in_note(self))
    }

    /// Does a text box have the keyboard while the keys of this scope are read, so that a binding needs Ctrl or Alt and must
    /// leave the keys of text editing alone (KEY-005)?
    fn is_text_scope(self) -> bool {
        matches!(self, Scope::Global | Scope::NoteView | Scope::Editor) || self.source_desc().is_some_and(|d| d.text_input)
    }
}

/// One key press: a key with modifiers (`ctrl` is Ctrl, or Cmd on a Mac).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: Key,
}

impl Chord {
    pub fn new(mods: Modifiers, key: Key) -> Chord {
        Chord { ctrl: mods.command, alt: mods.alt, shift: mods.shift, key }
    }

    fn modifiers(self) -> Modifiers {
        let mut m = Modifiers::NONE;
        if self.ctrl {
            m |= Modifiers::COMMAND;
        }
        if self.alt {
            m |= Modifiers::ALT;
        }
        if self.shift {
            m |= Modifiers::SHIFT;
        }
        m
    }

    /// The modifiers a keyboard gives for this chord (tests): on a Mac (`mac`) its Ctrl is the Cmd key.
    #[cfg(test)]
    pub(crate) fn event_modifiers(self, mac: bool) -> Modifiers {
        Modifiers { alt: self.alt, ctrl: self.ctrl && !mac, shift: self.shift, mac_cmd: self.ctrl && mac, command: self.ctrl }
    }

    /// The stored text, e.g. `Ctrl+Shift+F`.
    pub fn to_text(self) -> String {
        let mut s = String::new();
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if on {
                s.push_str(name);
            }
        }
        s.push_str(self.key.name());
        s
    }

    /// What the user reads: like the text, with arrows and a lower-case letter for a bare key.
    pub fn display(self) -> String {
        let key = match self.key {
            Key::ArrowLeft => "←".to_string(),
            Key::ArrowRight => "→".to_string(),
            Key::ArrowUp => "↑".to_string(),
            Key::ArrowDown => "↓".to_string(),
            Key::Escape => "Esc".to_string(),
            k if k.symbol_or_name().chars().count() == 1 && !self.ctrl && !self.alt && !self.shift => k.symbol_or_name().to_lowercase(),
            k => k.symbol_or_name().to_string(),
        };
        let mut s = String::new();
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if on {
                s.push_str(name);
            }
        }
        s + key.as_str()
    }

    pub fn parse(text: &str) -> Result<Chord, String> {
        let bad = || format!("“{text}” is not a key");
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        let mut rest = text;
        while let Some((m, tail)) = rest.split_once('+').filter(|(_, t)| !t.is_empty()) {
            match m {
                "Ctrl" => ctrl = true,
                "Alt" => alt = true,
                "Shift" => shift = true,
                _ => return Err(bad()),
            }
            rest = tail;
        }
        let key = Key::from_name(rest).ok_or_else(bad)?;
        Ok(Chord { ctrl, alt, shift, key })
    }
}

/// One or more chords typed one after the other.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Binding(pub Vec<Chord>);

impl Binding {
    /// `Ctrl+W`, `Space f f` (chords separated by spaces).
    pub fn parse(text: &str) -> Result<Binding, String> {
        let chords = text.split_whitespace().map(Chord::parse).collect::<Result<Vec<_>, _>>()?;
        if chords.is_empty() {
            return Err("an empty binding".into());
        }
        Ok(Binding(chords))
    }

    pub fn to_text(&self) -> String {
        self.0.iter().map(|c| c.to_text()).collect::<Vec<_>>().join(" ")
    }

    pub fn display(&self) -> String {
        self.0.iter().map(|c| c.display()).collect::<Vec<_>>().join(" ")
    }

    /// Equal, or one is the start of the other (then the shorter one would always win).
    fn clashes(&self, other: &Binding) -> bool {
        let n = self.0.len().min(other.0.len());
        self.0[..n] == other.0[..n]
    }
}

/// Is `a`, `b` a pair whose overlap is a shadowing and no clash (KEY-052, KEY-076)?
fn is_shadow_pair(a: Action, b: Action) -> bool {
    matches!(
        (a, b),
        (Action::NoteReplace, Action::FocusSidebar)
            | (Action::FocusSidebar, Action::NoteReplace)
            | (Action::NormalAlternate, Action::FocusPane6)
            | (Action::FocusPane6, Action::NormalAlternate)
            | (Action::NormalPageDown, Action::NoteFind)
            | (Action::NoteFind, Action::NormalPageDown)
            | (Action::NormalPageUp, Action::SidebarLeft)
            | (Action::SidebarLeft, Action::NormalPageUp)
            | (Action::NormalJumpBack, Action::QuickSwitcher)
            | (Action::QuickSwitcher, Action::NormalJumpBack)
    )
}

#[derive(Clone)]
pub struct Def {
    pub action: Action,
    pub id: &'static str,
    pub label: &'static str,
    pub scope: Scope,
    pub defaults: &'static [&'static str],
}

macro_rules! actions {
    ($($variant:ident => $id:literal, $label:literal, $scope:ident, [$($default:literal),*];)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
        pub enum Action { $($variant,)* Source(SourceAction) }
        /// The registry: one row per user-definable action, in the order the list shows them.
        pub const DEFS: &[Def] = &[$(Def { action: Action::$variant, id: $id, label: $label, scope: Scope::$scope, defaults: &[$($default),*] }),*];
    };
}

actions! {
    // no default keys (KEY-075): the panes have Ctrl+0 to Ctrl+9 and, in vim normal mode, Space w h / l
    FocusSidebar => "global.focus_sidebar", "Keyboard one place to the left (pane, then left sidebar)", Global, [];
    // EXT-570: no default key; again it goes on to the lists of the next add-on
    SharedListsShow => "global.shared_lists", "Show the shared lists (again: those of the next add-on)", Global, [];
    FocusEditor => "global.focus_editor", "Keyboard one place to the right (sidebar, then panes)", Global, [];
    ShowFiles => "global.show_files", "File list with the keyboard in it", Global, ["Ctrl+Shift+E"];
    Search => "global.search", "Search notes, mail and posts", Global, ["Ctrl+Shift+F"];
    MailView => "global.mail_view", "Mail view", Global, ["Ctrl+Shift+M"];
    QuickSwitcher => "global.quick_switcher", "Quick switcher", Global, ["Ctrl+P", "Ctrl+O"];
    GoToHeading => "global.go_to_heading", "Go to a heading of the open note", Global, ["Ctrl+Shift+O"];
    ReopenTab => "global.reopen_tab", "Reopen the last closed tab", Global, ["Ctrl+Shift+T"];
    CommandPalette => "global.command_palette", "Command palette", Global, ["Ctrl+Shift+P"];
    NewNote => "global.new_note", "New note", Global, ["Ctrl+N"];
    // only while an add-on can make a diagram (EXT-513); no default key
    NewDiagram => "global.new_diagram", "New draw.io diagram", Global, [];
    ShapePanel => "global.shape_panel", "Shapes panel of a drawing: open or close", Global, [];
    ShapePicker => "global.shape_picker", "Shapes picker of a drawing", Global, [];
    ShapeNotices => "global.shape_notices", "About these shapes of a drawing", Global, [];
    UpdateShapes => "global.update_shapes", "Update shapes of a drawing", Global, [];
    CableColours => "global.cable_colours", "Coloured cables of a drawing: on or off", Global, [];
    CableColoursOff => "global.cable_colours_off", "Coloured cables of a drawing: off", Global, [];
    CableColoursOwn => "global.cable_colours_own", "Coloured cables of a drawing: each cable its own", Global, [];
    CableColoursByKind => "global.cable_colours_kind", "Coloured cables of a drawing: one hue per kind", Global, [];
    StraightenConnection => "global.straighten_connection", "Straighten connection of a drawing", Global, [];
    ConnectDrawing => "global.connect_drawing", "Connect a device or cable of a drawing", Global, [];
    RemoveBends => "global.remove_bends", "Remove the bends of the selected cables of a drawing", Global, [];
    SignalTints => "global.signal_tints", "Tints of the signal way in a drawing: on or off", Global, [];
    ToggleReading => "global.toggle_reading", "Edit / reading view", Global, ["Ctrl+E"];
    Back => "global.back", "Back", Global, ["Alt+Left"];
    Forward => "global.forward", "Forward", Global, ["Alt+Right"];
    CloseTab => "global.close_tab", "Close tab", Global, ["Ctrl+W"];
    Save => "global.save", "Save now", Global, ["Ctrl+S"];
    Settings => "global.settings", "Settings", Global, ["Ctrl+Comma"];
    DataUsage => "global.data_usage", "Data usage (what Shale keeps on disk, its caches)", Global, ["Ctrl+Shift+D"];
    DifferingPrivateNotes => "global.differing_private_notes", "Differing private notes", Global, [];
    KeymapView => "global.keymap", "Keymap (the keyboard with every shortcut, in a tab)", Global, ["Ctrl+Shift+Y"];
    UserGuide => "global.user_guide", "Open the user guide", Global, ["F1"];
    PrevTab => "global.prev_tab", "Previous tab", Global, ["Ctrl+PageUp"];
    NextTab => "global.next_tab", "Next tab", Global, ["Ctrl+PageDown"];
    // no default keys: Ctrl+Shift+PageUp / PageDown are the thread's (NAV-016)
    PinTab => "global.pin_tab", "Pin or unpin tab", Global, [];
    MoveTabLeft => "global.move_tab_left", "Move tab left", Global, [];
    MoveTabRight => "global.move_tab_right", "Move tab right", Global, [];
    FocusRightSidebar => "global.focus_right_sidebar", "Keyboard into the right sidebar", Global, [];
    SidebarLeftWider => "global.left_sidebar_wider", "Left sidebar wider", Global, [];
    SidebarLeftNarrower => "global.left_sidebar_narrower", "Left sidebar narrower", Global, [];
    SidebarRightWider => "global.right_sidebar_wider", "Right sidebar wider", Global, [];
    SidebarRightNarrower => "global.right_sidebar_narrower", "Right sidebar narrower", Global, [];
    PaneWider => "global.pane_wider", "Pane wider", Global, [];
    PaneNarrower => "global.pane_narrower", "Pane narrower", Global, [];
    PictureWider => "global.picture_wider", "Picture at the cursor: wider", Global, [];
    PictureNarrower => "global.picture_narrower", "Picture at the cursor: narrower", Global, [];
    TextCursor => "global.text_cursor", "Text cursor in the reading view, mail or message", Global, [];
    SplitRight => "global.split_right", "Split right: open this tab in a new pane to the right", Global, ["Ctrl+Backslash"];
    NextPane => "global.next_pane", "Focus the next pane", Global, ["F6"];
    PrevPane => "global.prev_pane", "Focus the previous pane", Global, ["Shift+F6"];
    ClosePane => "global.close_pane", "Close the pane (with its tabs)", Global, ["Ctrl+Shift+W"];
    NotifyList => "global.notify_list", "List of notifications: open it with the keyboard in it, or close it", Global, ["Ctrl+Shift+H"];
    NotifyOpenNewest => "global.notify_open_newest", "Open the newest unread notification", Global, [];
    NotifyNext => "global.notify_next", "Open the next unread notification (cycles through them)", Global, ["Ctrl+Shift+X"];
    NotifyDismissAll => "global.notify_dismiss_all", "Dismiss all notifications (banners go, all are marked read)", Global, ["Ctrl+Shift+R"];
    CaptureOpen => "capture.open", "Capture: the one-key menu of the drop-ins and captures", Global, ["Ctrl+Shift+N"];
    // no default key (TASK-010)
    TickTask => "global.tick_task", "Tick a to-do…", Global, [];
    NotifyDnd => "global.notify_dnd", "Do not disturb: switch it on or off (notifications are only listed)", Global, ["Ctrl+Shift+A"];
    AlternateView => "global.alternate_view", "Alternate view: swap with the previous view of this tab (again: back)", Global, ["Ctrl+Tab"];
    // the interface size (CFG-099): these work in every place, also in a dialog
    InterfaceLarger => "global.interface_larger", "Interface size: larger", Global, ["Ctrl+Plus", "Ctrl+Equals", "Ctrl+Shift+Plus"];
    InterfaceSmaller => "global.interface_smaller", "Interface size: smaller", Global, ["Ctrl+Minus"];
    InterfaceReset => "global.interface_reset", "Interface size: back to 100 %", Global, [];
    // Ctrl+0: the left sidebar, Ctrl+1 to Ctrl+9: the Nth pane in screen order (KEY-075)
    FocusPane0 => "global.focus_pane_0", "Sidebar / file list", Global, ["Ctrl+0"];
    FocusPane1 => "global.focus_pane_1", "Pane 1", Global, ["Ctrl+1"];
    FocusPane2 => "global.focus_pane_2", "Pane 2", Global, ["Ctrl+2"];
    FocusPane3 => "global.focus_pane_3", "Pane 3", Global, ["Ctrl+3"];
    FocusPane4 => "global.focus_pane_4", "Pane 4", Global, ["Ctrl+4"];
    FocusPane5 => "global.focus_pane_5", "Pane 5", Global, ["Ctrl+5"];
    FocusPane6 => "global.focus_pane_6", "Pane 6", Global, ["Ctrl+6"];
    FocusPane7 => "global.focus_pane_7", "Pane 7", Global, ["Ctrl+7"];
    FocusPane8 => "global.focus_pane_8", "Pane 8", Global, ["Ctrl+8"];
    FocusPane9 => "global.focus_pane_9", "Pane 9", Global, ["Ctrl+9"];
    // The thread of the note (KEY-050): Ctrl and Shift, so macOS has the same keys with Cmd
    ThreadPrevious => "global.thread_previous", "Previous message of the thread of the note", Global, ["Ctrl+Shift+PageUp"];
    ThreadNext => "global.thread_next", "Next message of the thread of the note", Global, ["Ctrl+Shift+PageDown"];
    ThreadOverview => "global.thread_overview", "Thread overview (the keyboard goes into its list)", Global, [];
    PreviewLink => "global.preview_link", "Preview the link at the cursor", Global, [];
    // The focus timer (FOCUS-014): Ctrl+Alt+P (KEY-074: Ctrl+Shift+P is the command palette), none on Windows; Ctrl+Shift+S skips
    FocusToggle => "global.focus_toggle", "Focus timer: start the chosen preset, pause or go on", Global, ["Ctrl+Alt+P"];
    FocusSkip => "global.focus_skip", "Focus timer: skip the phase that is on", Global, ["Ctrl+Shift+S"];
    // The ribbon (KEY-015): its first ten shown items by position, and the sidebar toggles; no default on macOS
    RibbonSlot1 => "global.ribbon_1", "Ribbon: 1st item", Global, ["Alt+1"];
    RibbonSlot2 => "global.ribbon_2", "Ribbon: 2nd item", Global, ["Alt+2"];
    RibbonSlot3 => "global.ribbon_3", "Ribbon: 3rd item", Global, ["Alt+3"];
    RibbonSlot4 => "global.ribbon_4", "Ribbon: 4th item", Global, ["Alt+4"];
    RibbonSlot5 => "global.ribbon_5", "Ribbon: 5th item", Global, ["Alt+5"];
    RibbonSlot6 => "global.ribbon_6", "Ribbon: 6th item", Global, ["Alt+6"];
    RibbonSlot7 => "global.ribbon_7", "Ribbon: 7th item", Global, ["Alt+7"];
    RibbonSlot8 => "global.ribbon_8", "Ribbon: 8th item", Global, ["Alt+8"];
    RibbonSlot9 => "global.ribbon_9", "Ribbon: 9th item", Global, ["Alt+9"];
    RibbonSlot10 => "global.ribbon_10", "Ribbon: 10th item", Global, ["Alt+0"];
    SidebarLeft => "global.sidebar_left", "Show or hide the left sidebar", Global, ["Ctrl+B", "Alt+Comma"];
    SidebarRight => "global.sidebar_right", "Show or hide the right sidebar", Global, ["Alt+Period"];
    // The buttons of a note (KEY-015): the formatting toolbar, the view header and the tab bar; no default on macOS
    NoteBold => "note.bold", "Note: Bold button", NoteView, ["Alt+B"];
    NoteItalic => "note.italic", "Note: Italic button", NoteView, ["Alt+I"];
    NoteStrike => "note.strike", "Note: Strikethrough button", NoteView, ["Alt+S"];
    NoteHighlight => "note.highlight", "Note: Highlight button", NoteView, ["Alt+H"];
    NoteCode => "note.code", "Note: Inline code button", NoteView, ["Alt+C"];
    NoteHighlightColour => "note.highlight_colour", "Note: Highlight colour button (applies the current colour)", NoteView, ["Alt+Y"];
    NoteFontColour => "note.font_colour", "Note: Font colour button (applies the current colour)", NoteView, ["Alt+F"];
    NoteHighlightPalette => "note.highlight_palette", "Note: Highlight colour palette (opens it, the ▾ of the button)", NoteView, ["Alt+Shift+Y"];
    NoteFontPalette => "note.font_palette", "Note: Font colour palette (opens it, the ▾ of the button)", NoteView, ["Alt+Shift+F"];
    NoteHeading => "note.heading", "Note: Heading level button (opens its menu)", NoteView, ["Alt+E"];
    NoteBullet => "note.bullet", "Note: Bullet list button", NoteView, ["Alt+U"];
    NoteNumbered => "note.numbered", "Note: Numbered list button", NoteView, ["Alt+O"];
    NoteTask => "note.task", "Note: Task button", NoteView, ["Alt+T"];
    NoteQuote => "note.quote", "Note: Quote button", NoteView, ["Alt+Q"];
    NoteCodeBlock => "note.code_block", "Note: Code block button", NoteView, ["Alt+K"];
    NoteRule => "note.rule", "Note: Horizontal rule button", NoteView, ["Alt+R"];
    NotePageBreak => "note.page_break", "Note: Page break button", NoteView, ["Alt+J"];
    NoteTable => "note.table", "Note: Table button", NoteView, ["Alt+A"];
    NoteWikiLink => "note.wiki_link", "Note: Link to a note button", NoteView, ["Alt+L"];
    NoteWebLink => "note.web_link", "Note: Web link button", NoteView, ["Alt+W"];
    NoteEmbed => "note.embed", "Note: Embed button (opens the file picker)", NoteView, ["Alt+M"];
    NoteCarousel => "note.carousel", "Note: Image carousel button (a carousel callout with a picture)", NoteView, ["Alt+Shift+M"];
    NoteAttendees => "note.attendees", "Note: Attendee list (a box of the people who are present)", NoteView, [];
    NoteTurnIntoNote => "note.turn_into_note", "Note: turn the selection into a note", NoteView, [];
    NoteChangeType => "note.change_type", "Note: change the type", NoteView, [];
    NoteGroup => "note.group", "Note: Contact group (a link to it, or its people)", NoteView, [];
    NoteCallout => "note.callout", "Note: Callout button (opens its menu of the callout types)", NoteView, [];
    NoteInsertMenu => "note.insert_menu", "Note: Insert menu (every entry usable by keyboard)", NoteView, ["Alt+Shift+I"];
    NoteLinkMenu => "note.link_menu", "Note: Link menu (every entry usable by keyboard)", NoteView, ["Alt+Shift+K"];
    NoteClear => "note.clear", "Note: Clear formatting button", NoteView, ["Alt+X"];
    // The buttons of the thesis bar (EDIT-130 to EDIT-132, EDIT-150)
    NoteCite => "note.cite", "Note: Insert citation button (thesis bar; opens the picker of keys)", NoteView, ["Alt+Shift+B"];
    NoteReference => "note.reference", "Note: Insert reference button (thesis bar; opens the picker of labels)", NoteView, ["Alt+Shift+R"];
    NoteLabel => "note.label", "Note: Label button (thesis bar; asks for an id)", NoteView, ["Alt+Shift+N"];
    NoteMarkers => "note.thesis_insert", "Note: Insert menu button (thesis bar; markers and blocks, opens its menu)", NoteView, ["Alt+Shift+T"];
    NotePart => "note.thesis_part", "Note: Part menu button (thesis bar; opens its menu)", NoteView, ["Alt+Shift+P"];
    NoteCaptions => "note.thesis_captions", "Note: Captions menu button (thesis bar; opens its menu)", NoteView, ["Alt+Shift+C"];
    NoteFormula => "note.formula", "Note: Formula… button (thesis bar; opens the formula builder)", NoteView, ["Alt+Shift+E"];
    NoteThesisBar => "note.thesis_bar", "Note: Show or hide the thesis bar for this tab", NoteView, [];
    NoteReading => "note.reading", "Note: Edit / reading view button", NoteView, ["Alt+V"];
    NotePreview => "note.preview", "Note: Markdown preview button", NoteView, ["Alt+P"];
    // The actions of the note bar of a sink (#1174, #1175): definable, with no default key
    NoteSinkCheck => "note.sink_check", "Note: Check the connection of the sink this note goes to", NoteView, [];
    NoteSinkOpen => "note.sink_open", "Note: Open this note's page at the sink", NoteView, [];
    NoteSinkCookie => "note.sink_cookie", "Note: Update the session cookie of the sink", NoteView, [];
    NoteMenu => "note.menu", "Note: ⋯ menu button (opens its menu)", NoteView, ["Alt+D"];
    NoteNewTab => "note.new_tab", "Note: New tab button", NoteView, ["Alt+N"];
    // EXT-125: the command of the link "Open in <add-on>" at the top of an imported item; no default key
    NoteOpenSource => "note.open_source", "Open the note's item in its source (for example an imported ticket in Zammad)", NoteView, [];
    // Folding (KEY-030…KEY-034, KEY-077): Ctrl+Shift+[ / ] (the brackets typed with Shift are the curly ones) and VS Code's Ctrl+K sequences, so macOS has the same keys
    NoteFold => "note.fold", "Fold the block at the cursor (again: the block around it)", NoteView, ["Ctrl+Shift+OpenBracket", "Ctrl+Shift+OpenCurlyBracket"];
    NoteUnfold => "note.unfold", "Unfold the block at the cursor", NoteView, ["Ctrl+Shift+CloseBracket", "Ctrl+Shift+CloseCurlyBracket"];
    NoteFoldAll => "note.fold_all", "Fold every block of the note", NoteView, ["Ctrl+K Ctrl+0"];
    NoteUnfoldAll => "note.unfold_all", "Unfold every block of the note", NoteView, ["Ctrl+K Ctrl+J"];
    // KEY-035…KEY-037
    NoteCopyCode => "note.copy_code", "Copy the code of the code block at the cursor", NoteView, ["Ctrl+Shift+C"];
    // Paste as Markdown (CLIP-056): Ctrl+Alt+V (Cmd+Option+V on macOS), because Ctrl+Shift+V is a paste of its own in the text box
    NotePasteMarkdown => "note.paste_markdown", "Paste as Markdown (the web page on the clipboard, as Markdown at the cursor)", NoteView, ["Ctrl+Alt+V"];
    // find in the note (KEY-054, EDIT-135)
    NoteFind => "note.find", "Find in the note (opens the find bar)", NoteView, ["Ctrl+F"];
    NoteFindNext => "note.find_next", "Go to the next match of the find bar", NoteView, ["F3"];
    NoteFindPrev => "note.find_prev", "Go to the previous match of the find bar", NoteView, ["Shift+F3"];
    LinkDownload => "note.link_download", "Switch link and download for this pick", Editor, ["Alt+Shift+L"];
    // the choice of one download in the list of a link source (EXT-450)
    LinkSize => "note.link_size", "Next size of the picture that is downloaded", Editor, ["Alt+Shift+S"];
    LinkLocation => "note.link_location", "Keep or remove the location of the picture that is downloaded", Editor, ["Alt+Shift+G"];
    NoteFollowLink => "note.follow_link", "Follow the link under the cursor", Editor, ["Alt+Enter"];
    // the one key that shadows a Global one while the editor has the keyboard (KEY-051, KEY-054); the chat box keys are listed after it (EXT-067)
    NoteReplace => "note.replace", "Find and replace in the note (opens the find bar with its replace row)", Editor, ["Ctrl+H"];
    NormalAlternate => "normal.alternate_view", "Back to the previous view of this tab (again: forward)", EditorNormal, ["Space Tab", "Ctrl+6"];
    // vim's page keys (EDIT-294, KEY-081): Ctrl+F and Ctrl+B shadow the find bar and the left sidebar in normal mode only
    NormalPageDown => "normal.page_down", "Move a page down (vim: Ctrl+F)", EditorNormal, ["Ctrl+F"];
    NormalPageUp => "normal.page_up", "Move a page up (vim: Ctrl+B)", EditorNormal, ["Ctrl+B"];
    NormalHalfPageDown => "normal.half_page_down", "Move half a page down (vim: Ctrl+D)", EditorNormal, ["Ctrl+D"];
    NormalHalfPageUp => "normal.half_page_up", "Move half a page up (vim: Ctrl+U)", EditorNormal, ["Ctrl+U"];
    // vim's jump list (EDIT-303): Ctrl+O shadows the second key of the quick switcher in normal mode only
    NormalJumpBack => "normal.jump_back", "Jump back to where the last jump left (vim: Ctrl+O)", EditorNormal, ["Ctrl+O"];
    NormalJumpForward => "normal.jump_forward", "Jump forward again after going back (vim: Ctrl+I)", EditorNormal, ["Ctrl+I"];
    // fold with z, as vim does (KEY-077)
    NormalFold => "normal.fold", "Fold the block at the cursor", EditorNormal, ["Z C"];
    NormalUnfold => "normal.unfold", "Unfold the block at the cursor", EditorNormal, ["Z O"];
    NormalFoldAll => "normal.fold_all", "Fold every block of the note", EditorNormal, ["Z Shift+M"];
    NormalUnfoldAll => "normal.unfold_all", "Unfold every block of the note", EditorNormal, ["Z Shift+R"];
    NormalFindFile => "normal.find_file", "Find a file by name", MainViews, ["Space F F"];
    NormalSearchAll => "normal.search_all", "Search notes, mail and posts", MainViews, ["Space F G"];
    // vim's Ctrl+W moves, here the windows are the panes: Space w h / j / k / l (KEY-075)
    NormalPaneLeft => "normal.pane_left", "Keyboard one place to the left (pane, then left sidebar)", MainViews, ["Space W H"];
    NormalPaneRight => "normal.pane_right", "Keyboard one place to the right (sidebar, then panes)", MainViews, ["Space W L"];
    NormalPaneNext => "normal.pane_next", "Focus the next pane", MainViews, ["Space W J"];
    NormalPanePrev => "normal.pane_prev", "Focus the previous pane", MainViews, ["Space W K"];
    NormalToggleTask => "normal.toggle_task", "Check or uncheck the task", MainViews, ["Space Space"];
    // BOARD-008
    MainBoards => "main.boards", "Show the boards", MainViews, ["Space B"];
    // BOARD-033, KEY-078: Shift+L / Shift+H in the scope of the boards; Alt+Shift+Right / Left stay, because Alt+Left / Alt+Right are back / forward (Global)
    BoardCardNextLane => "board.card_next_lane", "Boards: move the selected card to the next lane", Boards, ["Shift+L", "Alt+Shift+Right"];
    BoardCardPrevLane => "board.card_prev_lane", "Boards: move the selected card to the previous lane", Boards, ["Shift+H", "Alt+Shift+Left"];
    NormalLinkPreview => "normal.link_preview", "Preview the link under the cursor (again: into the preview)", EditorNormal, ["Shift+K"];
    TreeNextFile => "files.next_file", "Next file", FileList, ["J", "Down"];
    TreePrevFile => "files.prev_file", "Previous file", FileList, ["K", "Up"];
    TreeNextFolder => "files.next_folder", "Next folder", FileList, ["Shift+J"];
    TreePrevFolder => "files.prev_folder", "Previous folder", FileList, ["Shift+K"];
    TreeToggleFolder => "files.toggle_folder", "Open or close the folder", FileList, ["Space"];
    // L into the folder, H out of it (KEY-078); the link moves to Shift+I
    TreeIntoFolder => "files.into_folder", "Into the folder (open it, or step into it)", FileList, ["L", "Right"];
    TreeOutOfFolder => "files.out_of_folder", "Out of the folder (close it, or go to its parent)", FileList, ["H", "Left"];
    TreeInsertLink => "files.insert_link", "Insert a link to the file into the open note", FileList, ["Shift+I"];
    HitNext => "search.next_hit", "Next hit", SearchResults, ["J", "Down"];
    HitPrev => "search.prev_hit", "Previous hit", SearchResults, ["K", "Up"];
    HitNextFile => "search.next_file", "First hit of the next file or group", SearchResults, ["Shift+J", "Ctrl+J"];
    HitPrevFile => "search.prev_file", "First hit of the previous file or group", SearchResults, ["Shift+K", "Ctrl+K"];
    // (Shift+Tab before Tab: egui lets a bare key match with Shift held)
    HitSourcePrev => "search.prev_source", "Previous source only (notes, mail, posts), then the default sources", SearchResults, ["Shift+Tab"];
    HitSourceNext => "search.next_source", "Next source only (notes, mail, posts), then the default sources", SearchResults, ["Tab"];
    HitForm => "search.filter_form", "Show or hide the filter form (the gear button) of the sidebar search", SearchResults, ["Ctrl+Shift+G"];
    // List windows (NAV-049): the keys of the pickers, the quick switcher and the font list
    ListNext => "list.next", "Next line of a list window", ListWindow, ["Down", "Ctrl+J"];
    ListPrev => "list.prev", "Previous line of a list window", ListWindow, ["Up", "Ctrl+K"];
    ListOpen => "list.open", "Open the selected line of a list window", ListWindow, ["Enter"];
    ListClose => "list.close", "Close a list window", ListWindow, ["Escape"];
    // the next / previous group of a list window that has groups, such as the command palette (PAL-009, KEY-079)
    ListNextGroup => "list.next_group", "First line of the next group of a list window", ListWindow, ["Ctrl+Shift+J"];
    ListPrevGroup => "list.prev_group", "First line of the previous group of a list window", ListWindow, ["Ctrl+Shift+K"];
    // the search of everything (NAV-055)
    ListSourcePrev => "list.prev_source", "Previous source only in the search of everything, then the default sources", ListWindow, ["Shift+Tab"];
    ListSourceNext => "list.next_source", "Next source only in the search of everything (notes, mail, posts), then the default sources", ListWindow, ["Tab"];
    // the filter and sort form of the search (QUERY-027)
    ListForm => "list.filter_form", "Show or hide the filter form (the gear button) in the search of everything", ListWindow, ["Ctrl+Shift+G"];
}

impl Action {
    pub fn def(self) -> &'static Def {
        match self {
            Action::Source(s) => &s.entry().def,
            _ => DEFS.iter().find(|d| d.action == self).expect("every action has a row in DEFS"),
        }
    }

    /// The default keys on Linux and Windows, or on macOS when `mac`; none on Windows (`windows`) for an action that
    /// has no key there; on a `layout` that types the default key only with AltGr, the key of `altgr_default` (KEY-069).
    fn defaults_for(self, mac: bool, windows: bool, layout: Option<Layout>) -> Vec<Binding> {
        if (mac && self.is_alt_key()) || (windows && self.is_unbound_on_windows()) {
            return vec![];
        }
        let own = if mac { self.mac_defaults().unwrap_or(self.def().defaults) } else { self.def().defaults };
        let texts = layout.and_then(|l| self.altgr_default(mac, l)).unwrap_or(own);
        texts.iter().map(|d| Binding::parse(d).expect("the defaults in DEFS are valid")).collect()
    }

    /// The default keys of a layout that types the key of the default (a bracket, the backslash) only with AltGr, which is
    /// Ctrl+Alt on Windows and cannot be pressed with Ctrl or Alt there; the other layouts keep the default (KEY-069).
    /// Every key here is typed with no modifier on the layouts it is for (a test checks it with the tables of the
    /// layouts) and is free on every system.
    pub fn altgr_default(self, mac: bool, layout: Layout) -> Option<&'static [&'static str]> {
        use Layout::{French, German, Italian, Nordic, Spanish};
        let on = |layouts: &[Layout]| layouts.contains(&layout);
        match self {
            Action::SplitRight if on(&[German, French, Spanish, Nordic]) => Some(&["Ctrl+F6"]),
            Action::MAIL_ATT_NEXT if on(&[German, French, Spanish, Italian, Nordic]) => Some(&["N"]),
            // the brackets of the fold keys (KEY-077)
            Action::NoteFold if on(&[German, French, Spanish, Italian, Nordic]) => Some(&["Ctrl+F8"]),
            Action::NoteUnfold if on(&[German, French, Spanish, Italian, Nordic]) => Some(&["Ctrl+F11"]),
            // the brackets of macOS (KEY-019)
            Action::Back if mac && on(&[German, French, Spanish, Italian, Nordic]) => Some(&["Ctrl+Alt+Z"]),
            Action::Forward if mac && on(&[German, French, Spanish, Italian, Nordic]) => Some(&["Ctrl+Alt+X"]),
            _ => None,
        }
    }

    /// The defaults of macOS where they differ from the table, because the app menu or the system
    /// keeps the key of Linux and Windows (KEY-019): Cmd+H hides the app, Option+arrows move in text.
    fn mac_defaults(self) -> Option<&'static [&'static str]> {
        Some(match self {
            Action::Back => &["Ctrl+OpenBracket"],
            Action::Forward => &["Ctrl+CloseBracket"],
            // Cmd+Tab is the system's (KEY-076): the alternate view has Cmd+Opt+6
            Action::AlternateView => &["Ctrl+Alt+6"],
            // Cmd+B for the sidebar, without the Option key of the other default (KEY-077)
            Action::SidebarLeft => &["Ctrl+B"],
            Action::PrevTab => &["Ctrl+Alt+Left"],
            Action::NextTab => &["Ctrl+Alt+Right"],
            // F3 is Mission Control on macOS
            Action::NoteFindNext => &["Ctrl+G"],
            Action::NoteFindPrev => &["Ctrl+Shift+G"],
            // Cmd+H is the system's Hide: the Find and Replace key of Xcode and other Mac editors
            Action::NoteReplace => &["Ctrl+Alt+F"],
            _ => return None,
        })
    }

    /// The Alt keys of the buttons of a note, of the open mail (MAIL-229) and of the ribbon (KEY-015): on macOS, where Option+letter
    /// types characters, they have no default key.
    pub fn is_alt_key(self) -> bool {
        let d = self.def();
        (d.scope == Scope::NoteView && !d.defaults.is_empty() && d.defaults.iter().all(|k| k.starts_with("Alt+")))
            || d.id.starts_with("global.ribbon_")
            || (d.id.starts_with("global.sidebar_") && d.action != Action::SidebarLeft)
            || d.id.starts_with("mail.button_")
    }

    /// The actions with no default key on Windows (KEY-019, CLIP-056): their key on the other systems is a Ctrl+Alt chord
    /// with a character, which Windows reserves for AltGr, so the person binds one in Settings → Keybindings.
    pub fn is_unbound_on_windows(self) -> bool {
        matches!(self, Action::NotePasteMarkdown | Action::FocusToggle)
    }

    /// Whether the key belongs to the open list of a text box, which takes it itself ([`LinkKey`]): reading the scope for the window leaves it alone, else
    /// the list would never see it (EXT-447).
    fn is_of_link_list(self) -> bool {
        LINK_LIST_ACTIONS.contains(&self)
    }

    /// The keys that open the list of a menu (KEY-090).
    pub fn opens_key_list(self) -> bool {
        matches!(self, Action::NoteInsertMenu | Action::NoteLinkMenu | Action::NoteMarkers | Action::NotePart | Action::NoteCaptions)
    }

    /// The actions of the thesis bar (EDIT-130 to EDIT-132, EDIT-150): none has a default key.
    pub fn is_thesis_button(self) -> bool {
        THESIS_ACTIONS.contains(&self)
    }

    /// The number (0 to 9) of the pane a `FocusPane` action puts the keyboard in: 0 is the left sidebar (KEY-075).
    pub fn pane_number(self) -> Option<usize> {
        FOCUS_PANES.iter().position(|&a| a == self)
    }

    /// The place (0 to 9) of the ribbon item a `RibbonSlot` action opens.
    pub fn ribbon_slot(self) -> Option<usize> {
        RIBBON_SLOTS.iter().position(|&a| a == self)
    }
}

/// The actions whose keys the open list of a text box takes itself (EXT-447, EXT-450).
const LINK_LIST_ACTIONS: [Action; 3] = [Action::LinkDownload, Action::LinkSize, Action::LinkLocation];

/// The buttons of the thesis bar and the action that shows the bar (EDIT-130 to EDIT-132, EDIT-150).
pub const THESIS_ACTIONS: [Action; 8] = [Action::NoteCite, Action::NoteReference, Action::NoteLabel, Action::NoteMarkers, Action::NotePart, Action::NoteCaptions, Action::NoteFormula, Action::NoteThesisBar];

/// The actions of Ctrl+0 (the left sidebar) to Ctrl+9 (the ninth pane), in order (KEY-075).
pub const FOCUS_PANES: [Action; 10] = [Action::FocusPane0, Action::FocusPane1, Action::FocusPane2, Action::FocusPane3, Action::FocusPane4, Action::FocusPane5, Action::FocusPane6, Action::FocusPane7, Action::FocusPane8, Action::FocusPane9];

/// The actions of the first ten ribbon items, in order (KEY-015).
pub const RIBBON_SLOTS: [Action; 10] =
    [Action::RibbonSlot1, Action::RibbonSlot2, Action::RibbonSlot3, Action::RibbonSlot4, Action::RibbonSlot5, Action::RibbonSlot6, Action::RibbonSlot7, Action::RibbonSlot8, Action::RibbonSlot9, Action::RibbonSlot10];

/// The keys in force of one action of the lists of a text box, which has no keymap (EXT-447, EXT-450): the window puts them into the context
/// ([`Keymap::publish_link_switch`]); where nothing did, the default.
#[derive(Clone)]
pub struct LinkKey(Vec<Binding>);

fn link_key(ctx: &eframe::egui::Context, a: Action) -> LinkKey {
    ctx.data(|d| d.get_temp::<LinkKey>(eframe::egui::Id::unique(("key-of-a-link-list", a.def().id)))).unwrap_or_else(|| LinkKey(Keymap::from_overrides(&Default::default()).bindings(a)))
}

/// The key that turns a pick between link and download ([`Action::LinkDownload`]).
pub fn link_switch(ctx: &eframe::egui::Context) -> LinkKey {
    link_key(ctx, Action::LinkDownload)
}

/// The key for the next size of a downloaded picture ([`Action::LinkSize`]).
pub fn link_size(ctx: &eframe::egui::Context) -> LinkKey {
    link_key(ctx, Action::LinkSize)
}

/// The key that keeps or removes the location of a downloaded picture ([`Action::LinkLocation`]).
pub fn link_location(ctx: &eframe::egui::Context) -> LinkKey {
    link_key(ctx, Action::LinkLocation)
}

impl LinkKey {
    /// Takes the key out of the frame's input if it was pressed, with the character it typed (Option+Shift+L is a letter on a Mac).
    pub fn take(&self, input: &mut InputState) -> bool {
        let pressed = self.0.iter().any(|b| b.0.len() == 1 && consume_exact(input, b.0[0]));
        if pressed {
            input.events.retain(|e| !matches!(e, Event::Text(_)));
        }
        pressed
    }

    /// The key as the line under a list shows it; none while the action has no key.
    pub fn hint(&self) -> Option<String> {
        self.0.first().map(Binding::display)
    }
}

/// Ctrl chords of text editing, which a Global binding must not swallow.
const RESERVED_TEXT: [(bool, Key); 7] = [(false, Key::A), (false, Key::C), (false, Key::V), (false, Key::X), (false, Key::Z), (false, Key::Y), (true, Key::Z)];

/// A chord that types no character: with Ctrl or Alt, a function key or the Menu key.
fn types_nothing(c: Chord) -> bool {
    c.ctrl || c.alt || c.key.name() == "Menu" || c.key.name().strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok())
}

/// Take this chord's key press out of the frame's input, if it was pressed with exactly these
/// modifiers (so Ctrl+Alt+L is not Ctrl+L). A bare key, or an Alt key (without Ctrl), also takes the
/// character it typed, so a binding like `Space f f` or `Alt+B` never reaches a text box or vim as typing.
fn consume_exact(input: &mut InputState, c: Chord) -> bool {
    let want = c.modifiers();
    let mut found = false;
    input.events.retain(|e| {
        let hit = matches!(e, Event::Key { key, pressed: true, modifiers, .. } if *key == c.key && modifiers.matches_exact(want));
        found |= hit;
        !hit
    });
    if found && !c.ctrl {
        let typed = if c.key == Key::Space { " ".to_string() } else { c.key.symbol_or_name().to_string() };
        if let Some(i) = input.events.iter().position(|e| matches!(e, Event::Text(t) if t.eq_ignore_ascii_case(&typed))) {
            input.events.remove(i);
        }
    }
    found
}

/// A modifier pressed on its own: backends report these as keys of their own (`ControlLeft`, …)
/// before the key of the chord, so they are no chord and no key that breaks a sequence.
pub(crate) fn is_modifier_key(key: Key) -> bool {
    matches!(key, Key::ShiftLeft | Key::ShiftRight | Key::ControlLeft | Key::ControlRight | Key::AltLeft | Key::AltRight | Key::SuperLeft | Key::SuperRight)
}

/// The sign of Shift in a badge (KEY-016); the monospace font of the app has it, the proportional one has not.
pub const SHIFT_MARK: char = '\u{21e7}';

/// How long an unfinished sequence waits for its next key (KEY-009).
pub const SEQUENCE_TIMEOUT: f64 = 1.5;

pub struct Keymap {
    custom: BTreeMap<Action, Vec<Binding>>,
    /// What the keymap file holds for an action of an extension that is not registered (not installed, say): kept as it
    /// was and written back unchanged (EXT-080).
    kept: BTreeMap<String, Vec<String>>,
    /// Whose defaults the keymap starts from: macOS has none for the Alt keys of the buttons (KEY-015).
    mac: bool,
    /// Windows: an action that has no default key there starts unbound (`Action::is_unbound_on_windows`).
    windows: bool,
    /// The keyboard layout of the person, once known: it gives some actions another default (`Action::altgr_default`, KEY-069).
    layout: Option<Layout>,
    /// The chords typed so far of an unfinished sequence, per scope, and the time (egui seconds)
    /// of the last one (KEY-009).
    pending: HashMap<Scope, (Vec<Chord>, f64)>,
    /// Set while the keybindings dialog records a key: nothing may trigger meanwhile.
    pub recording: bool,
    /// What a poll took out of its frame to act later (KEY-091); the app hands it over at the end of the frame.
    rest: TypedAhead,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap::from_overrides(&BTreeMap::new())
    }
}

impl Keymap {
    /// The keymap with the defaults of macOS (`mac`) or of Linux and Windows, and no changes.
    #[cfg(test)]
    pub fn for_os(mac: bool) -> Keymap {
        Keymap::on(mac, false)
    }

    /// The keymap with the defaults of Windows, and no changes.
    #[cfg(test)]
    pub fn for_windows() -> Keymap {
        Keymap::on(false, true)
    }

    fn on(mac: bool, windows: bool) -> Keymap {
        Keymap { custom: BTreeMap::new(), kept: BTreeMap::new(), mac, windows, layout: None, pending: HashMap::new(), recording: false, rest: TypedAhead::default() }
    }

    /// This keymap for a keyboard layout (KEY-069): the defaults that the layout types only with AltGr are the other ones.
    pub fn with_layout(mut self, layout: Option<Layout>) -> Keymap {
        self.layout = layout;
        self
    }

    /// The layout the defaults are for, `None` when it is not known.
    pub fn layout(&self) -> Option<Layout> {
        self.layout
    }

    /// Use the defaults of `layout` from now on (KEY-069); what the person set stays as it is.
    pub fn set_layout(&mut self, layout: Layout) {
        self.layout = Some(layout);
    }

    /// The keymap for the saved changes (`"id" -> ["binding", …]`). What is unknown, unreadable
    /// or in conflict is ignored (KEY-007).
    pub fn from_overrides(saved: &BTreeMap<String, Vec<String>>) -> Keymap {
        Keymap::from_overrides_on(saved, cfg!(target_os = "macos"), cfg!(target_os = "windows"))
    }

    /// `from_overrides` on the given system (the defaults differ, KEY-015).
    #[cfg(test)]
    pub fn from_overrides_for(saved: &BTreeMap<String, Vec<String>>, mac: bool) -> Keymap {
        Keymap::from_overrides_on(saved, mac, false)
    }

    /// `from_overrides` on macOS (`mac`), Windows (`windows`) or Linux (neither).
    pub fn from_overrides_on(saved: &BTreeMap<String, Vec<String>>, mac: bool, windows: bool) -> Keymap {
        let mut k = Keymap::on(mac, windows);
        for d in defs() {
            let Some(texts) = saved.get(d.id) else { continue };
            // an empty list is an action the user cleared: it stays unbound
            if let Ok(b) = texts.iter().map(|t| Binding::parse(t)).collect::<Result<Vec<Binding>, String>>() {
                k.custom.insert(d.action, b);
            }
        }
        // an id that is the key of an action of an extension, and is not registered, is kept as it was (EXT-080)
        for (id, texts) in saved {
            if crate::registry::Key::parse(id).is_ok() && !defs().any(|d| d.id == id) {
                k.kept.insert(id.clone(), texts.clone());
            }
        }
        // drop the changes that clash with another action, one by one
        for a in k.custom.keys().copied().collect::<Vec<_>>() {
            let bindings = k.bindings(a);
            if bindings.iter().any(|b| k.check(a, b).is_err()) {
                k.custom.remove(&a);
            }
        }
        k
    }

    /// The changes to store (KEY-007).
    pub fn overrides(&self) -> BTreeMap<String, Vec<String>> {
        let mut saved: BTreeMap<String, Vec<String>> = self.custom.iter().map(|(a, b)| (a.def().id.to_string(), b.iter().map(Binding::to_text).collect())).collect();
        saved.extend(self.kept.clone());
        saved
    }

    pub fn bindings(&self, a: Action) -> Vec<Binding> {
        self.custom.get(&a).cloned().unwrap_or_else(|| self.defaults(a))
    }

    /// The defaults of `a` here: those of the layout (KEY-069), unless a key the person set is one of them, which
    /// keeps its action.
    fn defaults(&self, a: Action) -> Vec<Binding> {
        let own = a.defaults_for(self.mac, self.windows, self.layout);
        let plain = a.defaults_for(self.mac, self.windows, None);
        if own != plain && self.custom.iter().any(|(other, bs)| *other != a && bs.iter().any(|b| own.contains(b))) {
            return plain;
        }
        // Ctrl+Shift+N was the key of another command (KEY-087): a person who gave it away keeps that, and Capture has none
        let taken = |o: &Binding| self.custom.iter().any(|(other, bs)| *other != a && other.def().scope.overlaps(a.def().scope) && bs.iter().any(|b| b.clashes(o)));
        if a == Action::CaptureOpen && own.iter().any(taken) {
            return vec![];
        }
        own
    }

    /// The text of the key of `a` for a badge: `B`, `1`, `,`, and `⇧Y` for Alt+Shift+Y (KEY-016); `None`
    /// without a single-chord Alt key (with or without Shift, but not with Ctrl).
    pub fn alt_badge(&self, a: Action) -> Option<String> {
        let c = self.bindings(a).into_iter().find(|b| b.0.len() == 1 && b.0[0].alt && !b.0[0].ctrl)?.0[0];
        // the arrows as the key column writes them: the badge's font has no `⏴`
        let key = match c.key {
            Key::ArrowLeft => "←".to_string(),
            Key::ArrowRight => "→".to_string(),
            Key::ArrowUp => "↑".to_string(),
            Key::ArrowDown => "↓".to_string(),
            k => k.symbol_or_name().to_uppercase(),
        };
        Some(if c.shift { format!("{SHIFT_MARK}{key}") } else { key })
    }

    /// Does the keymap start from the defaults of macOS (KEY-019).
    pub fn is_mac(&self) -> bool {
        self.mac
    }

    /// Does the keymap start from the defaults of Windows.
    pub fn is_windows(&self) -> bool {
        self.windows
    }

    pub fn is_default(&self, a: Action) -> bool {
        !self.custom.contains_key(&a)
    }

    /// The bindings as the user reads them, e.g. `j / ↓`; `not set` for a cleared action.
    pub fn display(&self, a: Action) -> String {
        let b = self.bindings(a);
        if b.is_empty() {
            return "not set".to_string();
        }
        b.iter().map(Binding::display).collect::<Vec<_>>().join(" / ")
    }

    /// The key of `a` as a hint on a button or menu entry (MAIL-072): the bindings as `display` shows
    /// them, `None` for an action that is not bound.
    pub fn hint(&self, a: Action) -> Option<String> {
        (!self.bindings(a).is_empty()).then(|| self.display(a))
    }

    /// Makes the keys of the link lists known to the text boxes (see [`link_switch`], [`link_size`], [`link_location`]).
    pub fn publish_link_switch(&self, ctx: &eframe::egui::Context) {
        for a in LINK_LIST_ACTIONS {
            let keys = LinkKey(self.bindings(a));
            ctx.data_mut(|d| d.insert_temp(eframe::egui::Id::unique(("key-of-a-link-list", a.def().id)), keys));
        }
    }

    /// Take the key press of `a` out of the frame's input: true when one of its bindings (single
    /// chords, as a list window has, NAV-049) was pressed. Nothing while a key is being recorded.
    pub fn take(&self, input: &mut InputState, a: Action) -> bool {
        !self.recording && self.bindings(a).iter().any(|b| b.0.len() == 1 && consume_exact(input, b.0[0]))
    }

    /// [`Keymap::take`] for the keys that type nothing (with Ctrl or Alt, a function key, the Menu key): safe to read
    /// before any view has had the keyboard.
    pub fn take_untyped(&self, input: &mut InputState, a: Action) -> bool {
        !self.recording && self.bindings(a).iter().any(|b| b.0.len() == 1 && types_nothing(b.0[0]) && consume_exact(input, b.0[0]))
    }

    /// The menu key in its place among the keys of the frame (KEY-091, KEY-092), read before the other shortcuts:
    /// taken when no press stands before it, and what follows it waits. After another press it waits itself, so that
    /// press acts first.
    pub fn take_untyped_in_order(&mut self, input: &mut InputState, a: Action) -> bool {
        if self.recording {
            return false;
        }
        let chords: Vec<Chord> = self.bindings(a).iter().filter(|b| b.0.len() == 1 && types_nothing(b.0[0])).map(|b| b.0[0]).collect();
        let Some((at, chord)) = input.events.iter().enumerate().find_map(|(at, e)| chords.iter().find(|c| is_press_of(e, **c)).map(|c| (at, *c))) else { return false };
        if input.events[..at].iter().any(|e| is_new_press(e) || (!matches!(e, Event::Key { .. }) && typed_ahead::is_keyboard(e))) {
            self.wait(input, at);
            return false;
        }
        let next = take_press(input, at, chord.ctrl);
        self.wait(input, next);
        true
    }

    /// Every press from the event at `at` on leaves the frame. It goes in front of what an earlier poll of this frame
    /// took: that was typed later.
    fn wait(&mut self, input: &mut InputState, at: usize) {
        let mut rest = TypedAhead::default();
        rest.take_from(input, at);
        rest.append(std::mem::take(&mut self.rest));
        self.rest = rest;
    }

    /// What the polls of this frame left for later, for [`typed_ahead::keep`].
    pub fn take_rest(&mut self) -> TypedAhead {
        std::mem::take(&mut self.rest)
    }

    /// Can `a` take `b`? The error is the message for the user (KEY-004, KEY-005).
    pub fn check(&self, a: Action, b: &Binding) -> Result<(), String> {
        self.check_rules(a, b)?;
        match self.clashes_of(a, b).first() {
            Some(other) => Err(format!("{} is already used by “{}”", b.display(), other.def().label)),
            None => Ok(()),
        }
    }

    /// The rules for a binding of `a` that no overwrite can lift: Ctrl or Alt, reserved keys, fixed
    /// keys (KEY-005). The error is the message for the user.
    pub fn check_rules(&self, a: Action, b: &Binding) -> Result<(), String> {
        let scope = a.def().scope;
        let first = b.0[0];
        let function_key = first.key.name().strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok());
        // the menu key of a row may be a single letter, as it could while it was the mail view's alone: it is then read there only
        if scope.is_text_scope() && !types_nothing(first) && a != Action::MAIL_MENU {
            return Err(format!("{} needs Ctrl or Alt: a shortcut that works everywhere must not get in the way of typing", b.display()));
        }
        // a bare key would take the single keys of the views (j, k, …): the main views start with Space
        if scope == Scope::MainViews && !first.ctrl && !first.alt && first.key != Key::Space {
            return Err(format!("{} needs Space, Ctrl or Alt: the single keys belong to the views", b.display()));
        }
        // a list window has a text field with the keyboard: one chord, and a key that is no typing
        if scope == Scope::ListWindow {
            if b.0.len() > 1 {
                return Err(format!("{} is a sequence; a list window takes one key", b.display()));
            }
            let no_typing = matches!(first.key, Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown | Key::Enter | Key::Escape | Key::Tab) || function_key;
            if !first.ctrl && !first.alt && !no_typing {
                return Err(format!("{} needs Ctrl or Alt: the search field of the window has the keyboard", b.display()));
            }
        }
        // the shared lists read one key at a time (EXT-571)
        if scope == Scope::SHARED_LISTS && b.0.len() > 1 {
            return Err(format!("{} is a sequence; the shared lists take one key", b.display()));
        }
        if b.0.len() == 1 && scope.is_text_scope() && RESERVED_TEXT.iter().any(|(shift, key)| first.ctrl && !first.alt && first.shift == *shift && first.key == *key) {
            return Err(format!("{} is reserved for text editing", b.display()));
        }
        // a fixed key cannot start a binding (also not a sequence, which it would never complete)
        // Ctrl+R redoes in vim normal mode (EDIT-021)
        // the editor moves rows with Alt+Up / Alt+Down (EDIT-026 lists, KEY-014)
        let moves_rows = matches!(scope, Scope::NoteView | Scope::Editor) && first.alt && !first.ctrl && matches!(first.key, Key::ArrowUp | Key::ArrowDown);
        let vim_redo = matches!(scope, Scope::EditorNormal | Scope::MainViews) && first.ctrl && !first.alt && !first.shift && first.key == Key::R;
        // vim-lite has a plain k but no K (EDIT-033)
        let shift_k_is_free = scope == Scope::EditorNormal && first.shift && first.key == Key::K;
        if (!first.ctrl && !first.alt && scope.reserved().contains(&first.key) && !shift_k_is_free) || vim_redo || moves_rows {
            return Err(format!("{} has a fixed meaning here", b.display()));
        }
        Ok(())
    }

    /// The other actions, in the order of `DEFS`, that `b` would clash with if `a` took it: a binding
    /// equal to it or the start of it (or the other way round) in the same or an overlapping scope
    /// (KEY-004, KEY-017, KEY-018).
    pub fn clashes_of(&self, a: Action, b: &Binding) -> Vec<Action> {
        let scope = a.def().scope;
        defs().filter(|d| d.action != a && d.scope.overlaps(scope) && !is_shadow_pair(a, d.action) && self.bindings(d.action).iter().any(|o| o.clashes(b))).map(|d| d.action).collect()
    }

    /// The deliberate shadowings (KEY-051, KEY-052, KEY-076): taking `b`, `note.replace` shadows `global.focus_sidebar` while that is on
    /// the same key (equal or the start of one another), and the other way round; `normal.alternate_view` shadows `global.focus_pane_6`
    /// the same way, and `normal.page_down` / `normal.page_up` (Ctrl+F, Ctrl+B) shadow `note.find` / `global.sidebar_left`, and `normal.jump_back` (Ctrl+O) shadows `global.quick_switcher`'s second key. No other pair is ever a shadowing.
    pub fn shadows_of(&self, a: Action, b: &Binding) -> Vec<Action> {
        let other = match a {
            Action::NoteReplace => Action::FocusSidebar,
            Action::FocusSidebar => Action::NoteReplace,
            Action::NormalAlternate => Action::FocusPane6,
            Action::FocusPane6 => Action::NormalAlternate,
            Action::NormalPageDown => Action::NoteFind,
            Action::NoteFind => Action::NormalPageDown,
            Action::NormalPageUp => Action::SidebarLeft,
            Action::SidebarLeft => Action::NormalPageUp,
            Action::NormalJumpBack => Action::QuickSwitcher,
            Action::QuickSwitcher => Action::NormalJumpBack,
            _ => return vec![],
        };
        if self.bindings(other).iter().any(|o| o.clashes(b)) {
            vec![other]
        } else {
            vec![]
        }
    }

    /// The dimmed lines under the keys of `a` on the Keybindings tab for a shadowing (KEY-053); none when there is none.
    pub fn shadow_notes(&self, a: Action) -> Vec<String> {
        self.bindings(a)
            .iter()
            .flat_map(|b| {
                self.shadows_of(a, b).into_iter().map(|other| match a {
                    Action::NoteReplace => format!("{} in the editor; elsewhere “{}” keeps it", b.display(), other.def().label),
                    Action::NormalPageDown | Action::NormalPageUp | Action::NormalJumpBack => format!("{} in vim normal mode; elsewhere “{}” keeps it", b.display(), other.def().label),
                    Action::NoteFind | Action::SidebarLeft | Action::QuickSwitcher => format!("In vim normal mode, {} does “{}” instead", b.display(), other.def().label),
                    Action::NormalAlternate => format!("{} in vim normal mode; elsewhere “{}” keeps it", b.display(), other.def().label),
                    Action::FocusPane6 => format!("In vim normal mode, {} does “{}” instead", b.display(), other.def().label),
                    _ => format!("In the editor, {} does “{}” instead", b.display(), other.def().label),
                })
            })
            .collect()
    }

    /// Give `a` the binding `b` (in addition to its others when `adding`, else replacing them) and take
    /// the clashing bindings away from the actions that have them, only those (KEY-018); an action left
    /// without a key is stored as cleared (KEY-007). Nothing changes when a rule refuses `b`.
    pub fn overwrite(&mut self, a: Action, b: Binding, adding: bool) -> Result<(), String> {
        self.check_rules(a, &b)?;
        for other in self.clashes_of(a, &b) {
            let kept = self.bindings(other).into_iter().filter(|o| !o.clashes(&b)).collect();
            self.store(other, kept);
        }
        if adding {
            self.add(a, b)
        } else {
            self.set(a, b)
        }
    }

    /// Give `a` this one binding (replacing its others); nothing changes when it is refused.
    pub fn set(&mut self, a: Action, b: Binding) -> Result<(), String> {
        self.check(a, &b)?;
        self.store(a, vec![b]);
        Ok(())
    }

    /// Give `a` this binding in addition to its others (KEY-006); nothing changes when it is refused.
    pub fn add(&mut self, a: Action, b: Binding) -> Result<(), String> {
        self.check(a, &b)?;
        let mut all = self.bindings(a);
        if !all.contains(&b) {
            all.push(b);
        }
        self.store(a, all);
        Ok(())
    }

    /// Leave `a` without a key; it stays so until it is reset (KEY-007).
    pub fn clear(&mut self, a: Action) {
        self.custom.insert(a, vec![]);
    }

    /// Keep these bindings of `a` as a change, or forget the change when they are the defaults.
    fn store(&mut self, a: Action, all: Vec<Binding>) {
        if self.defaults(a) == all {
            self.custom.remove(&a);
        } else {
            self.custom.insert(a, all);
        }
    }

    /// Forget the chords of an unfinished sequence of this scope (its keys are not being read).
    pub fn cancel(&mut self, scope: Scope) {
        self.pending.remove(&scope);
    }

    pub fn reset(&mut self, a: Action) {
        self.custom.remove(&a);
    }

    pub fn reset_all(&mut self) {
        self.custom.clear();
    }

    /// Does a sequence of `scope` wait for its next chord at time `now` (KEY-009)? Then the Global keys are not read, so that the
    /// second chord of `Ctrl+K Ctrl+0` is not the Global `Ctrl+0` (KEY-077).
    pub fn is_waiting(&self, scope: Scope, now: f64) -> bool {
        self.pending.get(&scope).is_some_and(|(c, at)| !c.is_empty() && now - at < SEQUENCE_TIMEOUT)
    }

    /// The keys of the sequence that waits for its next key at time `now`, e.g. `Space f`, for
    /// the status bar; `None` when nothing waits or the wait is over (KEY-009).
    pub fn pending_text(&self, now: f64) -> Option<(String, f64)> {
        self.pending.values().find(|(c, at)| !c.is_empty() && now - at < SEQUENCE_TIMEOUT).map(|(c, at)| (Binding(c.clone()).display(), SEQUENCE_TIMEOUT - (now - at)))
    }

    /// The action of this scope whose binding was just completed by the keys pressed this frame
    /// (the keys are consumed). Starting a sequence returns `None` and remembers its chords; a
    /// key that continues no sequence forgets them (KEY-009).
    pub fn poll(&mut self, input: &mut InputState, scope: Scope) -> Option<Action> {
        self.poll_in(input, &[scope])
    }

    /// `poll` over several scopes read together as one (the main views and vim-style normal mode
    /// both start with Space, so one sequence must see both). The unfinished sequence is kept under
    /// the first scope.
    pub fn poll_in(&mut self, input: &mut InputState, scopes: &[Scope]) -> Option<Action> {
        self.poll_with(input, scopes, false)
    }

    /// Takes a key of `action` that is one chord out of the input, if it was pressed: for the few keys that work whatever has
    /// the keyboard (the interface size, CFG-099). Nothing while a key is being recorded.
    pub fn take_single(&self, input: &mut InputState, action: Action) -> bool {
        !self.recording && self.bindings(action).iter().any(|b| b.0.len() == 1 && consume_exact(input, b.0[0]))
    }

    /// `poll` that reads only the bindings of one chord: a key that starts a sequence is left alone (the file list and the
    /// search results have the keyboard, so Ctrl+K there is theirs, KEY-077).
    pub fn poll_single(&mut self, input: &mut InputState, scope: Scope) -> Option<Action> {
        self.poll_with(input, &[scope], true)
    }

    /// The presses of the frame are read in the order pressed (KEY-091). A finished binding takes every press after it
    /// out of the frame, and so does one that stands after a press that no binding of these scopes takes: that press
    /// acts first, the binding in the next frame.
    fn poll_with(&mut self, input: &mut InputState, scopes: &[Scope], single_only: bool) -> Option<Action> {
        let scope = scopes[0];
        if self.recording {
            return None;
        }
        let now = input.time;
        if self.pending.get(&scope).is_some_and(|(_, at)| now - at >= SEQUENCE_TIMEOUT) {
            self.pending.remove(&scope);
        }
        // only a key pressed completes, continues or breaks a sequence: a frame with none reads no binding (PERF-056)
        if !input.events.iter().any(|e| matches!(e, Event::Key { pressed: true, .. })) {
            return None;
        }
        // a menu key that types is the mail view's alone (UX-003): it reads it itself
        let bound: Vec<(Action, Binding)> = defs()
            .filter(|d| scopes.contains(&d.scope) && !d.action.is_of_link_list())
            .flat_map(|d| self.bindings(d.action).into_iter().map(move |b| (d.action, b)))
            .filter(|(a, b)| !(single_only && b.0.len() > 1) && (*a != Action::MAIL_MENU || types_nothing(b.0[0])))
            .collect();
        let mut pending: Vec<Chord> = self.pending.get(&scope).map(|(c, _)| c.clone()).unwrap_or_default();
        let mut at = 0;
        // a press before this one is nobody's here
        let mut passed = false;
        while at < input.events.len() {
            let event = &input.events[at];
            if !is_new_press(event) {
                passed |= !matches!(event, Event::Key { .. }) && typed_ahead::is_keyboard(event);
                at += 1;
                continue;
            }
            let depth = pending.len();
            let hit = bound.iter().find(|(_, b)| b.0.len() > depth && b.0[..depth] == pending[..] && is_press_of(event, b.0[depth]));
            let Some((action, binding)) = hit else {
                // the sequence is broken, and the key is no new start
                pending.clear();
                self.pending.remove(&scope);
                passed = true;
                at += 1;
                continue;
            };
            if passed {
                self.wait(input, at);
                return None;
            }
            let chord = binding.0[depth];
            at = take_press(input, at, chord.ctrl);
            take_repeats(input, at, chord);
            if binding.0.len() == depth + 1 {
                self.pending.remove(&scope);
                self.wait(input, at);
                return Some(*action);
            }
            pending.push(chord);
            self.pending.insert(scope, (pending.clone(), now));
        }
        None
    }
}

/// A key pressed that is no modifier alone.
fn is_new_press(event: &Event) -> bool {
    matches!(event, Event::Key { key, pressed: true, .. } if !is_modifier_key(*key))
}

/// Is `event` the press of this chord, with exactly its modifiers?
fn is_press_of(event: &Event, c: Chord) -> bool {
    matches!(event, Event::Key { key, pressed: true, modifiers, .. } if *key == c.key && modifiers.matches_exact(c.modifiers()))
}

/// Takes the press at `at` out of the input, with the text it typed: the first one before the next press, whatever it
/// says (Shift+7 types "/"). A chord with Ctrl types none; what arrives then stays and belongs to it. Returns where the
/// reading goes on.
fn take_press(input: &mut InputState, at: usize, ctrl: bool) -> usize {
    input.events.remove(at);
    let text = input.events[at..].iter().take_while(|e| !is_new_press(e)).position(|e| matches!(e, Event::Text(_)));
    match text {
        Some(i) if ctrl => at + i + 1,
        Some(i) => {
            input.events.remove(at + i);
            at
        }
        None => at,
    }
}

/// The repeats of a held key that follow its press in the frame are part of that press.
fn take_repeats(input: &mut InputState, at: usize, c: Chord) {
    while let Some(next) = input.events[at..].iter().position(is_new_press).map(|i| at + i) {
        if !matches!(input.events[next], Event::Key { repeat: true, .. }) || !is_press_of(&input.events[next], c) {
            break;
        }
        take_press(input, next, c.ctrl);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, Event, RawInput};

    /// The keymap of Linux and Windows, whatever system the tests run on (KEY-015: macOS has no Alt defaults).
    fn linux() -> Keymap {
        Keymap::for_os(false)
    }

    /// The keymap of Linux with "Keyboard one place to the left" on Ctrl+H, as a person can set it (it has no default, KEY-075).
    fn linux_with_ctrl_h() -> Keymap {
        let mut k = linux();
        k.set(Action::FocusSidebar, b("Ctrl+H")).unwrap();
        k
    }

    fn b(s: &str) -> Binding {
        Binding::parse(s).unwrap()
    }

    // spec: KEY-001, KEY-012, KEY-017
    #[test]
    fn every_default_parses_and_has_no_conflict() {
        // on macOS the Alt defaults are simply not bound, but their strings still parse and check
        let keymaps = [Keymap::for_os(false), Keymap::for_os(true), Keymap::for_windows()];
        let mut ids = std::collections::HashSet::new();
        for d in defs() {
            assert!(ids.insert(d.id), "double id {}", d.id);
            // the buttons of the thesis bar (EDIT-130), the carousel button (EDIT-169), the callout button (EDIT-200), the two actions that move the keyboard one place (KEY-075) the thread overview (KEY-074), the preview of the link at the cursor (EXT-438), the command of the link to the source (EXT-125) the differing private notes (SYNC-223), the new diagram (EXT-513), the coloured cables (DRAW-051), the tints of the signal way (DRAW-057), straighten connection (DRAW-059), the shape panel and picker of a drawing (SHAPE-018, SHAPE-020), Update shapes (SHAPE-119), the shared lists (EXT-570) and going back to the interface size 100 % (CFG-099) have no default key
            assert!(
                !d.defaults.is_empty()
                    || d.action.is_thesis_button()
                    || matches!(
                        d.action,
                        Action::NoteCarousel
                            | Action::NoteAttendees
                            | Action::NewDiagram
                            | Action::ShapeNotices
                            | Action::ShapePanel
                            | Action::ShapePicker
                            | Action::UpdateShapes
                            | Action::CableColours
                            | Action::CableColoursOff
                            | Action::CableColoursOwn
                            | Action::CableColoursByKind
                            | Action::SignalTints
                            | Action::InterfaceReset
                            | Action::StraightenConnection
                            | Action::ConnectDrawing
                            | Action::RemoveBends
                            | Action::NoteTurnIntoNote
                            | Action::NoteChangeType
                            | Action::NoteGroup
                            | Action::NoteCallout
                            | Action::NotifyOpenNewest
                            | Action::NoteSinkCheck
                            | Action::NoteSinkOpen
                            | Action::NoteSinkCookie
                            | Action::FocusSidebar
                            | Action::FocusEditor
                            | Action::ThreadOverview
                            | Action::PreviewLink
                            | Action::NoteOpenSource
                            | Action::DifferingPrivateNotes
                            | Action::SharedListsShow
                            | Action::TickTask
                            | Action::PinTab
                            | Action::MoveTabLeft
                            | Action::MoveTabRight
                            | Action::FocusRightSidebar
                            | Action::TextCursor
                            | Action::SidebarLeftWider
                            | Action::SidebarLeftNarrower
                            | Action::SidebarRightWider
                            | Action::SidebarRightNarrower
                            | Action::PaneWider
                            | Action::PaneNarrower
                            | Action::PictureWider
                            | Action::PictureNarrower
                    ),
                "{} has no default",
                d.id
            );
            for text in d.defaults.iter().chain(d.action.mac_defaults().unwrap_or(&[])) {
                let bind = Binding::parse(text).unwrap_or_else(|e| panic!("{}: {e}", d.id));
                assert_eq!(bind.to_text(), *text, "defaults are written the way they are stored");
                for k in &keymaps {
                    assert_eq!(k.check(d.action, &bind), Ok(()), "{} {text}", d.id);
                }
            }
        }
    }

    // spec: KEY-002, MAIL-061, KEY-012, KEY-013, KEY-058
    #[test]
    fn the_definable_actions_are_the_listed_ones() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/spec/links-and-editor.md")).unwrap();
        let row = text.lines().find(|l| l.starts_with("| KEY-002 |")).unwrap();
        let (k, mac) = (linux(), Keymap::for_os(true));
        for d in defs().filter(|d| d.scope == Scope::Global) {
            let shown = k.display(d.action);
            assert!(row.contains(&shown), "KEY-002 does not name {shown} ({})", d.id);
            // macOS shows the same, except the Alt keys of the ribbon and the sidebars (not set) and the keys of KEY-019
            let on_mac = match d.action.mac_defaults() {
                _ if d.action.is_alt_key() => "not set".to_string(),
                Some(keys) => keys.iter().map(|t| b(t).display()).collect::<Vec<_>>().join(" / "),
                None => shown,
            };
            assert_eq!(mac.display(d.action), on_mac, "{}", d.id);
        }
        assert_eq!(defs().filter(|d| d.scope == Scope::NoteView).count(), 27 + 5 + 8 + 3 + 1 + 1 + 1 + 3 + 2 + 1 + 1 + 1 + 1);
        assert_eq!(defs().filter(|d| d.scope == Scope::CHAT_BOX).count(), 4);
        // (+ the actions of #1157: go to heading, reopen tab, pane 0 to 9; fold with z; Space w; into / out of the folder; mail pane out / in)
        // (+ the vim jump list of EDIT-303: normal.jump_back, normal.jump_forward)
        // (+ the favourite key of the forge tree, FRG-297)
        // (+ the preview of the link at the cursor, EXT-438: a 1)
        // (+ Turn selection into note and Change type, EDIT-450, EDIT-460: a 2, no default)
        // (+ note.link_download, EXT-447: a 1)
        // (+ note.link_size and note.link_location, EXT-450: a 2)
        // (+ the attendee list, EDIT-467: a 1, no default)
        // (+ the differing private notes, SYNC-223: a 1, no default)
        // (+ the new diagram, EXT-513: a 1, no default)
        // (+ the contact groups in the insert menus, #1746: a 1, no default)
        // (+ the Insert list by keyboard, KEY-090: a 1)
        // (+ the list of notifications, NOTIF-026: a 1)
        // (+ the interface size, CFG-099: 3, one of them with no default)
        // (+ the shared lists, EXT-570: 20, and changing them, EXT-602: 5)
        // (+ follow the link under the cursor, EDIT-023: 1)
        // (+ the keyboard into the right sidebar, NAV-011: the last 1, no default)
        // (+ the sizes of sidebars and panes, LAY-018: the last 6, no default)
        // (+ the width of the picture at the cursor, EDIT-052: the last 2, no default)
        // (+ the text cursor, TXT-013: the last 1, no default)
        // (+ pin and move the tab, NAV-016: the last 3, no default)
        // (+ Tick a to-do, TASK-010: the last 1, no default)
        // (+ the Link list by keyboard, #1786: the last 1; the thesis buttons were actions already)
        // (+ the shapes panel and picker of a drawing, SHAPE-074: a 2, no default)
        // (+ the coloured cables, DRAW-051: a 1, no default)
        // (+ one hue per kind, the other two ways and the tints of the signal way, DRAW-056, DRAW-057: a 4, no default)
        // (+ straighten connection, DRAW-059: a 1, no default)
        // (+ the notices of the shapes of a drawing, #1775: a 1, no default)
        // (+ Update shapes, SHAPE-119: a 1, no default)
        assert_eq!(
            defs().count(),
            39 + 37
                + 7
                + 12
                + 7
                + 27
                + 6
                + 8
                + 4
                + 2
                + 3
                + 1
                + 1
                + 4
                + 1
                + 1
                + 2
                + 12
                + 4
                + 4
                + 2
                + 2
                + 1
                + 1
                + 3
                + 4
                + 2
                + 1
                + 1
                + 1
                + 2
                + 2
                + 1
                + 1
                + 1
                + 1
                + 1
                + 1
                + 3
                + 20
                + 5
                + 1
                + 3
                + 1
                + 1
                + 6
                + 2
                + 1
                + 2
                + 1
                + 4
                + 1
                + 1
                + 1
                + 1
                + 1
                + 1
        );
    }

    // spec: KEY-074, PAL-001, PAL-009
    #[test]
    fn key_074_the_palette_and_the_focus_timer_have_their_new_keys() {
        let (linux, mac) = (Keymap::for_os(false), Keymap::for_os(true));
        for k in [&linux, &mac] {
            assert_eq!(k.bindings(Action::CommandPalette), vec![b("Ctrl+Shift+P")], "Cmd+Shift+P on macOS");
            assert_eq!(k.bindings(Action::FocusToggle), vec![b("Ctrl+Alt+P")], "the focus timer moved");
            assert_eq!(k.check(Action::CommandPalette, &b("Ctrl+Shift+P")), Ok(()));
            assert_eq!(k.check(Action::FocusToggle, &b("Ctrl+Alt+P")), Ok(()));
            // the two list-window actions of PAL-009
            assert_eq!(k.bindings(Action::ListNextGroup), vec![b("Ctrl+Shift+J")]);
            assert_eq!(k.bindings(Action::ListPrevGroup), vec![b("Ctrl+Shift+K")]);
        }
        assert_eq!((Action::CommandPalette.def().id, Action::CommandPalette.def().scope), ("global.command_palette", Scope::Global));
        assert_eq!((Action::ListNextGroup.def().id, Action::ListNextGroup.def().scope), ("list.next_group", Scope::ListWindow));
        assert_eq!((Action::ListPrevGroup.def().id, Action::ListPrevGroup.def().scope), ("list.prev_group", Scope::ListWindow));
        assert!(!Action::CommandPalette.is_alt_key() && !Action::FocusToggle.is_alt_key(), "Cmd and Opt keep both on macOS (KEY-019)");
        // the old key of the focus timer is the palette's: it clashes with it now
        assert_eq!(linux.check(Action::FocusSkip, &b("Ctrl+Shift+P")), Err("Ctrl+Shift+P is already used by “Command palette”".to_string()));
    }

    // spec: KEY-074, KEY-019
    #[test]
    fn key_074_the_focus_timer_has_no_default_on_windows() {
        let win = Keymap::for_windows();
        assert!(win.bindings(Action::FocusToggle).is_empty(), "Ctrl+Alt+character is AltGr on Windows");
        assert_eq!(win.display(Action::FocusToggle), "not set");
        assert_eq!(win.bindings(Action::CommandPalette), vec![b("Ctrl+Shift+P")], "the palette has its key there");
        assert_eq!(win.bindings(Action::FocusSkip), vec![b("Ctrl+Shift+S")]);
        assert!(Action::FocusToggle.is_unbound_on_windows() && !Action::FocusSkip.is_unbound_on_windows());
        // the person can bind a key of their own there
        let mut k = Keymap::for_windows();
        k.set(Action::FocusToggle, b("Ctrl+Shift+F9")).unwrap();
        assert_eq!(k.bindings(Action::FocusToggle), vec![b("Ctrl+Shift+F9")]);
    }

    // spec: KEY-014
    #[test]
    fn the_note_view_overlaps_global_and_vim_normal_mode_both_ways_and_alt_arrows_are_the_editors() {
        let mut k = linux();
        // the editor's own Alt+Up / Alt+Down (moving rows) cannot start a binding there, also not in a sequence
        for text in ["Alt+Up", "Alt+Down", "Alt+Up X"] {
            assert!(k.check(Action::NoteBold, &b(text)).unwrap_err().contains("fixed meaning"), "{text}");
        }
        assert_eq!(k.check(Action::NoteBold, &b("Alt+B")), Ok(()), "its own key");
        // a binding that would type is refused, as in Global
        assert!(k.check(Action::NoteBold, &b("G")).unwrap_err().contains("needs Ctrl or Alt"));
        // against Global ...
        assert_eq!(k.check(Action::NoteBold, &b("Alt+Left")), Err("Alt+← is already used by “Back”".to_string()));
        assert_eq!(k.check(Action::Save, &b("Alt+B")), Err("Alt+B is already used by “Note: Bold button”".to_string()));
        // ... and against vim-style normal mode, from both sides
        k.set(Action::NormalFindFile, b("Ctrl+Alt+Q")).unwrap();
        assert_eq!(k.check(Action::NoteBold, &b("Ctrl+Alt+Q")), Err("Ctrl+Alt+Q is already used by “Find a file by name”".to_string()));
        assert_eq!(k.check(Action::NormalSearchAll, &b("Alt+I")), Err("Alt+I is already used by “Note: Italic button”".to_string()));
        assert_eq!(k.check(Action::NormalSearchAll, &b("Alt+B Alt+B")), Err("Alt+B Alt+B is already used by “Note: Bold button”".to_string()));
        // the other scopes do not see the note view's keys: the mail view has Alt+I of its own
        assert_eq!(k.check(Action::TreeNextFile, &b("Alt+B")), Ok(()));
        assert_eq!(k.check(Action::MAIL_BTN_IMPORT, &b("Alt+I")), Ok(()));
        // the overlap is symmetric for every pair of scopes
        for a in Scope::ALL {
            for c in Scope::ALL {
                assert_eq!(a.overlaps(c), c.overlaps(a), "{a:?} {c:?}");
            }
        }
        // on macOS, where Alt+B is no default, the Alt keys are free, and Alt+Up stays the editor's
        let mut m = Keymap::for_os(true);
        assert_eq!(m.check(Action::Save, &b("Alt+B")), Ok(()));
        assert_eq!(m.check(Action::NormalSearchAll, &b("Alt+I")), Ok(()));
        assert!(m.check(Action::NoteBold, &b("Alt+Up")).unwrap_err().contains("fixed meaning"));
        m.set(Action::NoteBold, b("Alt+B")).unwrap();
        assert_eq!(m.check(Action::Save, &b("Alt+B")), Err("Alt+B is already used by “Note: Bold button”".to_string()));
        // a saved change that clashes is ignored on load (KEY-007)
        let saved: BTreeMap<String, Vec<String>> = [("note.bold".to_string(), vec!["Alt+Left".to_string()]), ("normal.find_file".to_string(), vec!["Alt+I".to_string()])].into_iter().collect();
        assert!(Keymap::from_overrides_for(&saved, false).overrides().is_empty());
    }

    // spec: KEY-015, EDIT-066, KEY-034
    #[test]
    fn the_alt_keys_of_the_buttons_have_defaults_on_linux_and_windows_but_none_on_macos() {
        let (linux, mac) = (Keymap::for_os(false), Keymap::for_os(true));
        let alt: Vec<&Def> = defs().filter(|d| d.action.is_alt_key()).collect();
        // (the left sidebar has Ctrl+B besides Alt+, since #1157, so it is no Alt key: KEY-074)
        // (+ the Link list and the seven keys of the thesis bar, #1786)
        assert_eq!(alt.len(), 27 + 12 + 10 + 8 - 1);
        for d in &alt {
            assert!(!linux.bindings(d.action).is_empty(), "{} has a default on Linux", d.id);
            assert!(mac.bindings(d.action).is_empty(), "{} has none on macOS", d.id);
            assert!(matches!(d.scope, Scope::NoteView | Scope::Global | Scope::MAIL_VIEW));
        }
        // everything else has the same keys on both, except the actions of KEY-019 that have their own on macOS (KEY-080)
        for d in defs().filter(|d| !d.action.is_alt_key() && d.action.mac_defaults().is_none()) {
            assert_eq!(linux.bindings(d.action), mac.bindings(d.action), "{}", d.id);
        }
        assert_eq!(linux.bindings(Action::NoteBold), vec![b("Alt+B")]);
        assert_eq!(linux.bindings(Action::NotePageBreak), vec![b("Alt+J")], "the page break button (EDIT-066)");
        assert!(mac.bindings(Action::NotePageBreak).is_empty());
        assert_eq!(linux.bindings(Action::RibbonSlot10), vec![b("Alt+0")]);
        assert_eq!(linux.display(Action::RibbonSlot1), "Alt+1");
        assert_eq!(linux.display(Action::SidebarLeft), "Ctrl+B / Alt+,");
        assert_eq!(linux.display(Action::SidebarRight), "Alt+.");
        assert_eq!(Action::RibbonSlot3.ribbon_slot(), Some(2));
        assert_eq!(Action::NoteBold.ribbon_slot(), None);
        // KEY-007: a change is what differs from the defaults of the system
        let mut m = Keymap::for_os(true);
        m.set(Action::NoteBold, b("Alt+B")).unwrap();
        assert_eq!(m.overrides().get("note.bold"), Some(&vec!["Alt+B".to_string()]), "on macOS Alt+B is a change");
        let mut l = Keymap::for_os(false);
        l.set(Action::NoteBold, b("Alt+B")).unwrap();
        assert!(l.overrides().is_empty(), "on Linux it is the default");
        l.clear(Action::NoteBold);
        assert_eq!(l.overrides().get("note.bold"), Some(&vec![]));
        // what a Mac user saved is read back as it was
        let back = Keymap::from_overrides_for(&m.overrides(), true);
        assert_eq!(back.bindings(Action::NoteBold), vec![b("Alt+B")]);
        // the badge and underline text of a single Alt chord
        assert_eq!(linux.alt_badge(Action::NoteBold).as_deref(), Some("B"));
        assert_eq!(linux.alt_badge(Action::RibbonSlot1).as_deref(), Some("1"));
        assert_eq!(linux.alt_badge(Action::SidebarLeft).as_deref(), Some(","));
        assert_eq!(linux.alt_badge(Action::Save), None, "Ctrl+S is no Alt key");
        assert_eq!(mac.alt_badge(Action::NoteBold), None);
    }

    // spec: KEY-016, KEY-015
    #[test]
    fn an_alt_shift_key_has_a_badge_with_the_shift_sign_and_the_colour_keys_do_not_clash() {
        let (linux, mac) = (Keymap::for_os(false), Keymap::for_os(true));
        assert_eq!(linux.bindings(Action::NoteHighlightColour), vec![b("Alt+Y")]);
        assert_eq!(linux.bindings(Action::NoteFontColour), vec![b("Alt+F")]);
        assert_eq!(linux.bindings(Action::NoteHighlightPalette), vec![b("Alt+Shift+Y")]);
        assert_eq!(linux.bindings(Action::NoteFontPalette), vec![b("Alt+Shift+F")]);
        assert_eq!(linux.alt_badge(Action::NoteHighlightColour).as_deref(), Some("Y"), "an Alt+letter key shows just the letter");
        assert_eq!(linux.alt_badge(Action::NoteHighlightPalette).as_deref(), Some("\u{21e7}Y"));
        assert_eq!(linux.alt_badge(Action::NoteFontPalette).as_deref(), Some("\u{21e7}F"));
        assert_eq!(linux.alt_badge(Action::Back).as_deref(), Some("←"), "an arrow key shows the arrow");
        assert_eq!(linux.alt_badge(Action::Forward).as_deref(), Some("→"));
        // a key with Ctrl has no badge
        let mut k = Keymap::for_os(false);
        k.set(Action::NoteHighlightPalette, b("Ctrl+Alt+Y")).unwrap();
        assert_eq!(k.alt_badge(Action::NoteHighlightPalette), None);
        // no default clashes with another action, the new actions are Alt keys without a default on macOS
        for a in [Action::NoteHighlightColour, Action::NoteFontColour, Action::NoteHighlightPalette, Action::NoteFontPalette] {
            assert!(a.is_alt_key());
            assert!(mac.bindings(a).is_empty(), "{a:?} has no default on macOS");
            for bind in linux.bindings(a) {
                assert_eq!(linux.check(a, &bind), Ok(()), "{a:?}");
            }
        }
        // Alt+Y and Alt+Shift+Y are told apart when a key is pressed
        let mut k = linux;
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::Y, Modifiers::ALT)]), Some(Action::NoteHighlightColour));
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::Y, Modifiers::ALT | Modifiers::SHIFT)]), Some(Action::NoteHighlightPalette));
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::F, Modifiers::ALT | Modifiers::SHIFT)]), Some(Action::NoteFontPalette));
    }

    // spec: KEY-030, KEY-031, KEY-032, KEY-033, KEY-034, KEY-077
    #[test]
    fn the_fold_keys_have_the_same_defaults_on_every_system_and_clash_with_nothing() {
        let (linux, mac) = (Keymap::for_os(false), Keymap::for_os(true));
        // (the brackets typed with Shift are the curly ones: both are the key)
        for (a, keys) in [
            (Action::NoteFold, &["Ctrl+Shift+OpenBracket", "Ctrl+Shift+OpenCurlyBracket"][..]),
            (Action::NoteUnfold, &["Ctrl+Shift+CloseBracket", "Ctrl+Shift+CloseCurlyBracket"][..]),
            (Action::NoteFoldAll, &["Ctrl+K Ctrl+0"][..]),
            (Action::NoteUnfoldAll, &["Ctrl+K Ctrl+J"][..]),
        ] {
            assert!(!a.is_alt_key(), "{keys:?} is no Alt key");
            for k in [&linux, &mac] {
                assert_eq!(k.bindings(a), keys.iter().map(|t| b(t)).collect::<Vec<_>>());
                for t in keys {
                    assert_eq!(k.check(a, &b(t)), Ok(()), "{t}");
                }
            }
        }
        assert_eq!(linux.check(Action::NoteFold, &b("Ctrl+Shift+F")), Err("Ctrl+Shift+F is already used by “Search notes, mail and posts”".to_string()));
    }

    // spec: KEY-035, KEY-036
    #[test]
    fn the_copy_code_key_is_the_same_on_every_system_and_clashes_with_nothing() {
        let (linux, mac) = (Keymap::for_os(false), Keymap::for_os(true));
        assert!(!Action::NoteCopyCode.is_alt_key());
        for k in [&linux, &mac] {
            assert_eq!(k.bindings(Action::NoteCopyCode), vec![b("Ctrl+Shift+C")]);
            assert_eq!(k.check(Action::NoteCopyCode, &b("Ctrl+Shift+C")), Ok(()));
        }
    }

    // spec: KEY-017, KEY-040, KEY-054
    #[test]
    fn no_two_actions_of_scopes_that_are_active_together_clash_on_any_system() {
        let sets: [&[Scope]; 11] = [
            &[Scope::CHAT_BOX],
            &[Scope::Global, Scope::Boards],
            &[Scope::Global, Scope::FileList],
            &[Scope::Global, Scope::SearchResults],
            &[Scope::Global, Scope::ListWindow],
            &[Scope::Global, Scope::MAIL_VIEW, Scope::MainViews],
            &[Scope::Global, Scope::NoteView],
            &[Scope::Global, Scope::NoteView, Scope::EditorNormal],
            &[Scope::Global, Scope::NoteView, Scope::Editor],
            &[Scope::Global, Scope::NoteView, Scope::Editor, Scope::EditorNormal],
            &[Scope::Global, Scope::MainViews, Scope::NoteView, Scope::Editor, Scope::EditorNormal],
        ];
        for (system, mac) in [("linux", false), ("windows", false), ("macos", true)] {
            let k = Keymap::for_os(mac);
            for set in sets {
                let actions: Vec<&Def> = defs().filter(|d| set.contains(&d.scope)).collect();
                for (i, x) in actions.iter().enumerate() {
                    for y in &actions[i + 1..] {
                        // the one listed shadowing is no clash (KEY-052)
                        if is_shadow_pair(x.action, y.action) {
                            continue;
                        }
                        for bx in k.bindings(x.action) {
                            for by in k.bindings(y.action) {
                                assert!(!bx.clashes(&by), "{system}: {} and {} both use {}", x.id, y.id, bx.display());
                            }
                        }
                    }
                }
            }
        }
        // the sets are every combination that can be active together: no other two scopes overlap
        for a in Scope::ALL {
            for c in Scope::ALL {
                let together = a == c || sets.iter().any(|s| s.contains(&a) && s.contains(&c));
                assert_eq!(a.overlaps(c), together, "{a:?} {c:?}");
            }
        }
    }

    // spec: KEY-003
    #[test]
    fn bindings_read_and_write_as_text() {
        assert_eq!(b("Ctrl+Shift+F").to_text(), "Ctrl+Shift+F");
        assert_eq!(b("Space f f").0.len(), 3);
        assert_eq!(b("Space F F").to_text(), "Space F F");
        assert_eq!(b("Alt+Left").display(), "Alt+←");
        assert_eq!(b("J").display(), "j");
        assert_eq!(b("Ctrl+J").display(), "Ctrl+J");
        assert_eq!(b("Ctrl+Comma").display(), "Ctrl+,");
        assert!(Binding::parse("").is_err() && Binding::parse("Ctrl+").is_err() && Binding::parse("Hyper+H").is_err());
        // every key writes to text it can be read back from
        for key in Key::ALL {
            let c = Chord { ctrl: true, alt: false, shift: true, key: *key };
            assert_eq!(Chord::parse(&c.to_text()), Ok(c), "{key:?}");
        }
    }

    // spec: KEY-004
    #[test]
    fn conflicts_are_found_in_a_scope_and_against_global_only() {
        let mut k = linux_with_ctrl_h();
        // the message names the other action
        assert_eq!(k.check(Action::FocusEditor, &b("Ctrl+H")), Err("Ctrl+H is already used by “Keyboard one place to the left (pane, then left sidebar)”".to_string()));
        // a Global key shadows the other scopes ...
        assert_eq!(k.check(Action::TreeNextFile, &b("Ctrl+H")), Err("Ctrl+H is already used by “Keyboard one place to the left (pane, then left sidebar)”".to_string()));
        // ... and a scope key blocks a new Global one
        assert_eq!(k.check(Action::Back, &b("Ctrl+J")), Err("Ctrl+J is already used by “First hit of the next file or group”".to_string()));
        // within a scope; the same key in unrelated scopes is fine
        assert_eq!(k.check(Action::TreePrevFile, &b("J")), Err("j is already used by “Next file”".to_string()));
        assert_eq!(k.check(Action::HitNext, &b("J")), Ok(()), "own old key");
        assert_eq!(k.check(Action::HitPrev, &b("Ctrl+J")), Err("Ctrl+J is already used by “First hit of the next file or group”".to_string()));
        k.set(Action::TreeNextFolder, b("Ctrl+Alt+J")).unwrap();
        assert_eq!(k.check(Action::HitPrev, &b("Ctrl+J")), Err("Ctrl+J is already used by “First hit of the next file or group”".to_string()));
        assert_eq!(k.check(Action::HitNextFile, &b("Ctrl+Alt+J")), Ok(()), "File list and Search results do not see each other");
        // a sequence clashes with its own start
        k.set(Action::TreeToggleFolder, b("Space f f")).unwrap();
        assert!(k.check(Action::TreePrevFile, &b("Space")).is_err());
        assert!(k.check(Action::TreePrevFile, &b("Space f g")).is_ok());
        assert!(k.check(Action::TreePrevFile, &b("Space f f g")).is_err());
    }

    // spec: KEY-018
    #[test]
    fn clashes_of_finds_equal_and_prefix_clashes_in_scopes_that_are_active_together() {
        let mut k = linux_with_ctrl_h();
        // equal, in the same scope and against Global
        assert_eq!(k.clashes_of(Action::TreePrevFile, &b("J")), vec![Action::TreeNextFile]);
        assert_eq!(k.clashes_of(Action::TreeNextFile, &b("J")), vec![], "its own key is no clash");
        assert_eq!(k.clashes_of(Action::TreeNextFile, &b("Ctrl+H")), vec![Action::FocusSidebar]);
        // Note view against Global, and the other way round
        assert_eq!(k.clashes_of(Action::NoteBold, &b("Ctrl+E")), vec![Action::ToggleReading]);
        assert_eq!(k.clashes_of(Action::Save, &b("Alt+B")), vec![Action::NoteBold]);
        // Note view against vim normal mode
        k.set(Action::NoteBold, b("Ctrl+Alt+K")).unwrap();
        assert_eq!(k.clashes_of(Action::NormalAlternate, &b("Ctrl+Alt+K")), vec![Action::NoteBold]);
        assert_eq!(k.clashes_of(Action::NoteBold, &b("Space Tab")), vec![Action::NormalAlternate]);
        // unrelated scopes do not clash
        assert_eq!(k.clashes_of(Action::HitNext, &b("J")), vec![]);
        // a prefix clash names every action: Space f against Space f f and Space f g
        k.set(Action::TreeToggleFolder, b("Space f f")).unwrap();
        k.set(Action::TreePrevFile, b("Space f g")).unwrap();
        assert_eq!(k.clashes_of(Action::TreeNextFile, &b("Space f")), vec![Action::TreePrevFile, Action::TreeToggleFolder]);
        // the rules of KEY-005 are no clashes
        assert_eq!(k.clashes_of(Action::Save, &b("G")), vec![]);
        assert!(k.check_rules(Action::Save, &b("G")).is_err());
    }

    // spec: KEY-018, KEY-007
    #[test]
    fn overwrite_takes_only_the_clashing_bindings_and_stores_an_emptied_action_as_cleared() {
        let mut k = linux();
        let down = k.bindings(Action::TreeNextFile);
        assert!(down.len() > 1, "the action has more than one key by default");
        k.overwrite(Action::TreePrevFile, b("J"), false).unwrap();
        assert_eq!(k.bindings(Action::TreePrevFile), vec![b("J")]);
        assert_eq!(k.bindings(Action::TreeNextFile), down.into_iter().filter(|d| !d.clashes(&b("J"))).collect::<Vec<_>>(), "its other keys stay");
        // an action left without a key is stored as cleared and survives the config
        k.overwrite(Action::TreeToggleFolder, b("Ctrl+Alt+R"), false).unwrap();
        let only = k.bindings(Action::NewNote);
        assert_eq!(only.len(), 1, "New note has one key by default");
        k.overwrite(Action::FocusSidebar, only[0].clone(), true).unwrap();
        assert_eq!(k.bindings(Action::NewNote), vec![]);
        assert_eq!(k.overrides().get("global.new_note"), Some(&vec![]));
        assert!(k.bindings(Action::FocusSidebar).contains(&only[0]), "adding keeps the other keys");
        let k2 = Keymap::from_overrides_for(&k.overrides(), false);
        assert_eq!(k2.bindings(Action::NewNote), vec![]);
        assert_eq!(k2.display(Action::NewNote), "not set");
        assert_eq!(k2.overrides(), k.overrides());
        // a prefix clash takes both sequences
        k.set(Action::TreeToggleFolder, b("Space f f")).unwrap();
        k.set(Action::HitNext, b("Space f g")).unwrap();
        k.overwrite(Action::TreeNextFile, b("Space f"), false).unwrap();
        assert_eq!(k.bindings(Action::TreeToggleFolder), vec![]);
        assert_eq!(k.bindings(Action::TreeNextFile), vec![b("Space f")]);
        assert_eq!(k.bindings(Action::HitNext), vec![b("Space f g")], "another scope, kept");
        // a rule still refuses and changes nothing
        let before = k.overrides();
        assert!(k.overwrite(Action::Save, b("Ctrl+C"), false).unwrap_err().contains("reserved"));
        assert_eq!(k.overrides(), before);
    }

    // spec: KEY-005
    #[test]
    fn reserved_and_plain_global_keys_are_refused() {
        let k = linux();
        assert!(k.check(Action::Save, &b("G")).unwrap_err().contains("needs Ctrl or Alt"));
        assert!(k.check(Action::Save, &b("F5")).is_ok(), "a function key does not get in the way of typing");
        assert!(k.check(Action::Save, &b("Space g")).is_err());
        assert!(k.check(Action::Save, &b("Ctrl+C")).unwrap_err().contains("reserved"));
        assert!(k.check(Action::Save, &b("Ctrl+Shift+Z")).unwrap_err().contains("reserved"));
        assert_eq!(k.check(Action::Save, &b("Ctrl+Shift+L")), Ok(()));
        assert!(k.check(Action::TreeNextFile, &b("Enter")).unwrap_err().contains("fixed"));
        assert!(k.check(Action::HitNext, &b("Slash")).unwrap_err().contains("fixed"));
        assert_eq!(k.check(Action::TreeNextFile, &b("Slash")), Ok(()));
    }

    // spec: EDIT-015, KEY-005
    #[test]
    fn the_keys_of_vim_normal_mode_cannot_be_bound() {
        let k = linux();
        let a = Action::NormalAlternate;
        for text in ["H", "Shift+W", "G", "0", "4", "Slash", "Colon", "Escape", "Enter", "Backspace", "ArrowDown", "G X", "Shift+O Tab", "U", "Shift+U", "Ctrl+R", "Ctrl+R X"] {
            assert!(k.check(a, &b(text)).unwrap_err().contains("fixed meaning"), "{text}");
        }
        // after the leader any key is free, and Ctrl chords are no vim keys
        assert_eq!(k.check(a, &b("Space G")), Ok(()));
        assert_eq!(k.check(a, &b("Space Tab")), Ok(()));
        assert_eq!(k.check(a, &b("Ctrl+J")), Ok(()));
        // the other scopes keep their own fixed keys
        assert_eq!(k.check(Action::HitNext, &b("H")), Ok(()));
    }

    // spec: EDIT-015
    #[test]
    fn a_sequence_key_does_not_leave_its_typed_character() {
        let ctx = egui::Context::default();
        let mut k = linux();
        for (key, text) in [(Key::Space, " "), (Key::Tab, "")] {
            let mut events = vec![key_event(key, Modifiers::NONE)];
            events.push(Event::Text(text.to_string()));
            let (mut act, mut left) = (None, usize::MAX);
            let mut full = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                act = ui.input_mut(|i| k.poll(i, Scope::EditorNormal));
                left = ui.input(|i| i.events.iter().filter(|e| matches!(e, Event::Text(t) if !t.is_empty())).count());
            });
            full.textures_delta.clear();
            assert_eq!(left, 0, "{key:?} left its character for the text box");
            assert_eq!(act, (key == Key::Tab).then_some(Action::NormalAlternate));
        }
    }

    // spec: KEY-007
    #[test]
    fn overrides_round_trip_through_the_config_file() {
        let mut k = linux();
        assert!(k.overrides().is_empty(), "only changes are stored");
        k.set(Action::FocusSidebar, b("Ctrl+Alt+B")).unwrap();
        k.set(Action::TreeToggleFolder, b("Space f f")).unwrap();
        k.set(Action::Save, b("Ctrl+S")).unwrap();
        assert_eq!(k.overrides().len(), 2, "a binding put back to its default is no change");
        let mut cfg = crate::config::Config { keybindings: k.overrides(), ..Default::default() };
        let dir = test_dir::TestDir::new("keys-cfg");
        let path = dir.join("config.toml");
        crate::config::write_private(&path, crate::config::text::to_toml(&cfg).as_bytes()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"global.focus_sidebar\" = [\"Ctrl+Alt+B\"]") && text.contains("version = 4"), "{text}");
        let (loaded, problem) = crate::config::Config::load_from(&path);
        assert_eq!(problem, None);
        let k2 = Keymap::from_overrides_for(&loaded.keybindings, false);
        assert_eq!(k2.bindings(Action::FocusSidebar), vec![b("Ctrl+Alt+B")]);
        assert_eq!(k2.bindings(Action::TreeToggleFolder), vec![b("Space f f")]);
        assert_eq!(k2.bindings(Action::FocusEditor), Action::FocusEditor.defaults_for(false, false, None));
        // a file without the field means all defaults
        cfg.keybindings.clear();
        assert!(Keymap::from_overrides_for(&cfg.keybindings, false).overrides().is_empty());
    }

    // spec: KEY-007
    #[test]
    fn bad_overrides_in_the_config_are_ignored() {
        let saved: BTreeMap<String, Vec<String>> = [
            ("global.nonsense", vec!["Ctrl+Q"]),
            ("global.back", vec!["Ctrl+Hyper"]),
            ("global.forward", vec![]),
            // takes the key of "Keyboard one place to the left (pane, then left sidebar)", which keeps it
            ("global.close_tab", vec!["Ctrl+H"]),
            ("global.new_note", vec!["Ctrl+Alt+N"]),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.into_iter().map(String::from).collect()))
        .collect();
        let k = Keymap::from_overrides_for(&saved, false);
        // an empty list is a cleared action (KEY-007), not a bad entry
        assert_eq!(k.overrides().keys().collect::<Vec<_>>(), ["global.forward", "global.new_note"]);
        assert!(k.is_default(Action::Back) && k.is_default(Action::CloseTab));
    }

    // spec: MAIL-072
    #[test]
    fn a_hint_is_the_bindings_as_shown_and_nothing_for_an_unbound_action() {
        let mut k = linux();
        assert_eq!(k.hint(Action::MAIL_FLAG).as_deref(), Some("s / f"));
        assert_eq!(k.hint(Action::MAIL_RETRY).as_deref(), Some("Shift+S"));
        k.set(Action::MAIL_RETRY, Binding::parse("G").unwrap()).unwrap();
        assert_eq!(k.hint(Action::MAIL_RETRY).as_deref(), Some("g"));
        k.clear(Action::MAIL_FLAG);
        assert_eq!(k.hint(Action::MAIL_FLAG), None);
    }

    // spec: KEY-007, KEY-006
    #[test]
    fn a_cleared_action_stays_unbound() {
        let mut k = linux();
        k.clear(Action::MAIL_FLAG);
        assert!(k.bindings(Action::MAIL_FLAG).is_empty() && !k.is_default(Action::MAIL_FLAG));
        assert_eq!(k.display(Action::MAIL_FLAG), "not set");
        assert_eq!(frame(&mut k, Scope::MAIL_VIEW, vec![key_event(Key::S, Modifiers::NONE)]), None, "s does nothing now");
        assert_eq!(frame(&mut k, Scope::MAIL_VIEW, vec![key_event(Key::F, Modifiers::NONE)]), None, "nor does f");
        // stored as an empty list, read back as unbound
        assert_eq!(k.overrides().get("mail.flag"), Some(&vec![]));
        let k2 = Keymap::from_overrides_for(&k.overrides(), false);
        assert!(k2.bindings(Action::MAIL_FLAG).is_empty());
        // the freed keys can go to another action; reset brings the defaults back
        let mut k2 = k2;
        k2.set(Action::MAIL_READ, b("S")).unwrap();
        k2.reset(Action::MAIL_FLAG);
        assert_eq!(k2.check(Action::MAIL_FLAG, &b("S")), Err("s is already used by “Mark read or unread”".to_string()));
        k.reset(Action::MAIL_FLAG);
        assert!(k.overrides().is_empty());
    }

    // spec: KEY-006
    #[test]
    fn add_keeps_the_other_bindings() {
        let mut k = linux();
        k.add(Action::TreeNextFile, b("Ctrl+Alt+J")).unwrap();
        assert_eq!(k.bindings(Action::TreeNextFile), vec![b("J"), b("Down"), b("Ctrl+Alt+J")]);
        k.add(Action::TreeNextFile, b("Ctrl+Alt+J")).unwrap();
        assert_eq!(k.bindings(Action::TreeNextFile).len(), 3, "the same binding twice is one");
        // a refused one changes nothing and names the other action
        assert_eq!(k.add(Action::TreeNextFile, b("K")), Err("k is already used by “Previous file”".to_string()));
        assert_eq!(k.bindings(Action::TreeNextFile).len(), 3);
        // adding the missing default of a changed action ends in "not changed"
        k.set(Action::MAIL_FLAG, b("S")).unwrap();
        k.add(Action::MAIL_FLAG, b("F")).unwrap();
        assert!(k.is_default(Action::MAIL_FLAG));
    }

    // spec: KEY-010, MAIL-238
    #[test]
    fn a_bare_key_does_not_fire_with_shift_or_alt() {
        let mut k = linux();
        let sc = Scope::MAIL_VIEW;
        // the Alt key of a letter is the action of the button of the open mail (MAIL-229), never the bare key's
        for (key, bare, shift, alt) in [
            (Key::S, Some(Action::MAIL_FLAG), Some(Action::MAIL_RETRY), None),
            (Key::R, Some(Action::MAIL_REPLY), Some(Action::MAIL_REPLY_ALL), Some(Action::MAIL_BTN_REPLY)),
            (Key::F, Some(Action::MAIL_FLAG), Some(Action::MAIL_FORWARD), Some(Action::MAIL_BTN_FORWARD)),
            (Key::D, Some(Action::MAIL_DELETE), Some(Action::MAIL_DELETE_LOCAL), Some(Action::MAIL_BTN_DELETE)),
        ] {
            assert_eq!(frame(&mut k, sc, vec![key_event(key, Modifiers::NONE)]), bare, "{key:?}");
            assert_eq!(frame(&mut k, sc, vec![key_event(key, Modifiers::SHIFT)]), shift, "Shift+{key:?}");
            assert_eq!(frame(&mut k, sc, vec![key_event(key, Modifiers::ALT)]), alt, "Alt+{key:?}");
        }
        // in a sequence too: a later chord needs its exact modifiers
        k.set(Action::MAIL_MOVE, b("G X")).unwrap();
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::G, Modifiers::NONE)]), None);
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::X, Modifiers::SHIFT)]), None);
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::G, Modifiers::NONE)]), None);
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::X, Modifiers::NONE)]), Some(Action::MAIL_MOVE));
    }

    // spec: KEY-009, PERF-056
    #[test]
    fn a_waiting_sequence_is_shown_and_times_out() {
        let ctx = egui::Context::default();
        let mut k = linux();
        k.set(Action::TreeToggleFolder, b("Space f f")).unwrap();
        let at = |k: &mut Keymap, t: f64, key: Key| {
            let mut out = None;
            let mut full = ctx.run_ui(RawInput { time: Some(t), events: vec![key_event(key, Modifiers::NONE)], ..Default::default() }, |ui| out = ui.input_mut(|i| k.poll(i, Scope::FileList)));
            full.textures_delta.clear();
            out
        };
        assert_eq!(k.pending_text(10.0), None);
        at(&mut k, 10.0, Key::Space);
        at(&mut k, 10.2, Key::F);
        assert_eq!(k.pending_text(10.5).map(|p| p.0), Some("Space f".to_string()));
        let left = k.pending_text(10.5).unwrap().1;
        assert!((left - 1.2).abs() < 1e-9, "{left}");
        assert_eq!(k.pending_text(11.8), None, "after 1.5 s the status bar drops it");
        // the dropped sequence does not complete late: the last f starts nothing
        assert_eq!(at(&mut k, 12.0, Key::F), None);
        assert_eq!(k.pending_text(12.1), None);
        // within the time it completes, and a completed one shows nothing
        at(&mut k, 20.0, Key::Space);
        at(&mut k, 21.0, Key::F);
        assert_eq!(at(&mut k, 22.4, Key::F), Some(Action::TreeToggleFolder));
        assert_eq!(k.pending_text(22.5), None);
    }

    // spec: KEY-009
    #[test]
    fn key_009_a_modifier_key_does_not_cancel_a_waiting_sequence() {
        let mut k = linux();
        k.set(Action::TreeToggleFolder, b("Space Ctrl+F")).unwrap();
        let sc = Scope::FileList;
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::Space, Modifiers::NONE)]), None);
        // a real keyboard reports Ctrl as a key of its own before the F
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::ControlLeft, Modifiers::COMMAND)]), None);
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::F, Modifiers::COMMAND)]), Some(Action::TreeToggleFolder));
        // any other key still cancels
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::Space, Modifiers::NONE)]), None);
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::G, Modifiers::NONE)]), None);
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::F, Modifiers::COMMAND)]), None);
    }

    // spec: PERF-056
    #[test]
    fn perf_056_a_frame_without_a_key_pressed_reads_no_binding_and_leaves_a_waiting_sequence() {
        let mut k = linux();
        k.set(Action::TreeToggleFolder, b("Space f f")).unwrap();
        let sc = Scope::FileList;
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::Space, Modifiers::NONE)]), None);
        let released = Event::Key { key: Key::F, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
        for events in [vec![], vec![Event::Text("f".into())], vec![Event::Copy], vec![Event::Cut], vec![Event::Paste("f".into())], vec![released], vec![Event::PointerMoved(egui::pos2(1.0, 1.0))]] {
            assert_eq!(frame(&mut k, sc, events), None);
        }
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::F, Modifiers::NONE)]), None, "the sequence still waits for its second key");
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::F, Modifiers::NONE)]), Some(Action::TreeToggleFolder), "and completes");
    }

    // spec: EXT-447, EXT-450
    #[test]
    fn ext_447_the_window_leaves_the_keys_of_a_link_list_to_the_list() {
        for (key, action) in [(Key::L, Action::LinkDownload), (Key::S, Action::LinkSize), (Key::G, Action::LinkLocation)] {
            let mut k = linux();
            let ctx = egui::Context::default();
            let events = vec![key_event(key, Modifiers::ALT | Modifiers::SHIFT)];
            let mut out = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                assert_eq!(ui.input_mut(|i| k.poll(i, Scope::Editor)), None, "{key:?}");
                let keys = LinkKey(k.bindings(action));
                assert!(ui.input_mut(|i| keys.take(i)), "the list still finds {key:?}");
            });
            out.textures_delta.clear();
        }
    }

    fn key_event(key: Key, mods: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: mods }
    }

    /// One frame with these events; what `poll` answered for the scope.
    fn frame(k: &mut Keymap, scope: Scope, events: Vec<Event>) -> Option<Action> {
        let ctx = egui::Context::default();
        let mut out = None;
        let mut full = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
            out = ui.input_mut(|i| k.poll(i, scope));
        });
        full.textures_delta.clear();
        out
    }

    // spec: KEY-063, CHAT-522
    #[test]
    fn key_063_the_keys_of_the_chat_box_are_read_before_the_global_ones_and_clash_only_with_each_other() {
        let mut k = linux();
        let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        for (a, key, id) in [(Action::CHAT_BOLD, "Ctrl+B", "chat.bold"), (Action::CHAT_ITALIC, "Ctrl+I", "chat.italic"), (Action::CHAT_CODE, "Ctrl+E", "chat.code"), (Action::CHAT_LINK, "Ctrl+K", "chat.link")] {
            assert_eq!((a.def().id, a.def().scope, k.bindings(a)), (id, Scope::CHAT_BOX, vec![b(key)]));
        }
        // Ctrl+E is the reading view elsewhere (Global): no clash is reported, the box reads it first and only in its scope
        assert!(k.clashes_of(Action::CHAT_CODE, &b("Ctrl+E")).is_empty());
        // Ctrl+I is vim's jump forward in normal mode (EDIT-303), a Global action on it would clash with that; the box's own key does not
        assert!(k.clashes_of(Action::CHAT_ITALIC, &b("Ctrl+I")).is_empty());
        assert_eq!(frame(&mut k, Scope::CHAT_BOX, vec![key_event(Key::E, ctrl)]), Some(Action::CHAT_CODE));
        assert_eq!(frame(&mut k, Scope::Global, vec![key_event(Key::E, ctrl)]), Some(Action::ToggleReading), "elsewhere the key is the Global action's");
        assert_eq!(frame(&mut k, Scope::CHAT_BOX, vec![key_event(Key::N, ctrl)]), None, "a Global key is not the box's");
        // two actions of the scope clash, and the rules of every text scope apply
        assert_eq!(k.check(Action::CHAT_BOLD, &b("Ctrl+I")), Err("Ctrl+I is already used by “Chat box: Italic button”".to_string()));
        assert!(k.check(Action::CHAT_BOLD, &b("G")).unwrap_err().contains("needs Ctrl or Alt"));
        assert!(k.check(Action::CHAT_BOLD, &b("Ctrl+C")).unwrap_err().contains("reserved for text editing"));
        assert_eq!(k.check(Action::CHAT_BOLD, &b("Ctrl+Alt+B")), Ok(()));
        // the macOS keys are the same; the scope is last in the list of the Keybindings tab
        assert_eq!(Keymap::for_os(true).bindings(Action::CHAT_BOLD), vec![b("Ctrl+B")]);
        assert_eq!(Scope::ALL.last(), Some(&Scope::CHAT_BOX));
    }

    // spec: KEY-005, EDIT-033, EDIT-015
    #[test]
    fn shift_k_is_the_link_preview_and_a_space_sequence_can_replace_it() {
        let mut k = linux();
        let a = Action::NormalLinkPreview;
        assert_eq!(k.bindings(a), vec![b("Shift+K")], "the default");
        assert_eq!(k.check(a, &b("Shift+K")), Ok(()), "Shift+K is no vim key");
        // plain k (up) and the other shifted vim keys stay fixed
        for text in ["K", "Shift+J", "Shift+O"] {
            assert!(k.check(a, &b(text)).unwrap_err().contains("fixed meaning"), "{text}");
        }
        // Space P is free: no clash with Space Tab, Space f f, Space f g
        assert_eq!(k.check(a, &b("Space P")), Ok(()));
        assert_eq!(k.check(Action::NormalAlternate, &b("Space Tab")), Ok(()));
        // the default fires on Shift+K, not on k
        let none = Modifiers::NONE;
        assert_eq!(frame(&mut k, Scope::EditorNormal, vec![key_event(Key::K, Modifiers::SHIFT)]), Some(a));
        assert_eq!(frame(&mut k, Scope::EditorNormal, vec![key_event(Key::K, none)]), None, "plain k stays vim's");
        // rebound: only the new sequence fires, the others still do
        k.set(a, b("Space P")).unwrap();
        assert!(k.check(Action::NormalFindFile, &b("Space P")).unwrap_err().contains("already used"), "the others cannot take it from the action");
        assert_eq!(frame(&mut k, Scope::EditorNormal, vec![key_event(Key::K, Modifiers::SHIFT)]), None);
        assert_eq!(frame(&mut k, Scope::EditorNormal, vec![key_event(Key::Space, none)]), None);
        assert_eq!(frame(&mut k, Scope::EditorNormal, vec![key_event(Key::P, none)]), Some(a));
        assert_eq!(frame(&mut k, Scope::EditorNormal, vec![key_event(Key::Space, none)]), None);
        assert_eq!(frame(&mut k, Scope::EditorNormal, vec![key_event(Key::Tab, none)]), Some(Action::NormalAlternate));
        assert_eq!(k.overrides().get("normal.link_preview"), Some(&vec!["Space P".to_string()]), "stored as a change (KEY-007)");
    }

    // spec: KEY-045, KEY-040
    #[test]
    fn key_045_space_space_is_free_in_main_views_and_does_not_clash_with_the_file_list() {
        let mut k = linux();
        let a = Action::NormalToggleTask;
        assert_eq!((a.def().id, a.def().label, a.def().scope), ("normal.toggle_task", "Check or uncheck the task", Scope::MainViews));
        assert_eq!(k.bindings(a), vec![b("Space Space")], "the default");
        assert_eq!(k.check(a, &b("Space Space")), Ok(()), "it is accepted in its own scope");
        // the file list keeps its plain Space (files.toggle_folder); the scopes do not overlap
        assert_eq!(k.bindings(Action::TreeToggleFolder), vec![b("Space")]);
        assert!(!Scope::MainViews.overlaps(Scope::FileList));
        assert_eq!(k.check(Action::TreeToggleFolder, &b("Space")), Ok(()));
        // it sits beside Space Tab, Space f f and Space f g
        assert_eq!(k.check(Action::NormalAlternate, &b("Space Tab")), Ok(()));
        assert!(k.check(Action::NormalFindFile, &b("Space Space")).unwrap_err().contains("already used"));
        assert!(k.check(Action::NormalAlternate, &b("Space Space")).unwrap_err().contains("already used"));
        // the sequence fires on its second Space, from either scope that is read in the editor
        let none = Modifiers::NONE;
        assert_eq!(frame(&mut k, Scope::MainViews, vec![key_event(Key::Space, none)]), None);
        assert_eq!(frame(&mut k, Scope::MainViews, vec![key_event(Key::Space, none)]), Some(a));
        // it can be changed like the others
        k.set(a, b("Space T")).unwrap();
        assert_eq!(k.overrides().get("normal.toggle_task"), Some(&vec!["Space T".to_string()]));
    }

    // spec: KEY-009, KEY-008
    #[test]
    fn a_sequence_fires_on_its_last_chord() {
        let mut k = linux_with_ctrl_h();
        k.set(Action::TreeToggleFolder, b("Space f f")).unwrap();
        let none = Modifiers::NONE;
        let sc = Scope::FileList;
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::Space, none)]), None, "the start of a sequence does nothing yet");
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::F, none)]), None);
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::F, none)]), Some(Action::TreeToggleFolder));
        // another key in between cancels it
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::Space, none)]), None);
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::G, none)]), None);
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::F, none)]), None);
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::F, none)]), None);
        // the old key is gone, a single chord still works, and scopes stay apart
        assert_eq!(frame(&mut k, sc, vec![key_event(Key::J, none)]), Some(Action::TreeNextFile));
        assert_eq!(frame(&mut k, Scope::SearchResults, vec![key_event(Key::Space, none)]), None);
        assert_eq!(frame(&mut k, Scope::Global, vec![key_event(Key::H, Modifiers::COMMAND)]), Some(Action::FocusSidebar));
        // nothing triggers while a key is being recorded
        k.recording = true;
        assert_eq!(frame(&mut k, Scope::Global, vec![key_event(Key::H, Modifiers::COMMAND)]), None);
    }

    // spec: KEY-040, KEY-043
    #[test]
    fn key_040_the_search_keys_are_in_their_own_scope_that_clashes_with_the_views_that_read_it() {
        let mut k = linux();
        for a in [Action::NormalFindFile, Action::NormalSearchAll] {
            assert_eq!(a.def().scope, Scope::MainViews);
        }
        assert_eq!(k.bindings(Action::NormalFindFile), vec![b("Space F F")]);
        assert_eq!(k.bindings(Action::NormalSearchAll), vec![b("Space F G")]);
        // ids are the stored names of the settings and stay as they were
        assert_eq!((Action::NormalFindFile.def().id, Action::NormalSearchAll.def().id), ("normal.find_file", "normal.search_all"));
        // the mail view reads it too: Space is no mail key now (the mark is x), and a mail key cannot take it back
        assert_eq!(k.bindings(Action::MAIL_MARK), vec![b("X")]);
        assert!(k.check(Action::MAIL_MARK, &b("Space")).unwrap_err().contains("already used"));
        assert!(k.check(Action::MAIL_MARK, &b("Space F")).unwrap_err().contains("already used"));
        // the single letters of the mail view stay free for it, also after a Space
        assert_eq!(k.check(Action::MAIL_MARK, &b("F")), Err("f is already used by “Set or clear the flag”".to_string()));
        // vim-style normal mode reads it too: Space Tab and Space F G side by side
        assert!(k.check(Action::NormalAlternate, &b("Space F G")).unwrap_err().contains("already used"));
        assert!(k.check(Action::NormalFindFile, &b("Space Tab")).unwrap_err().contains("already used"));
        // the file list and the search results have Space of their own and do not overlap it
        assert_eq!(k.check(Action::TreeToggleFolder, &b("Space")), Ok(()));
        assert!(!Scope::MainViews.overlaps(Scope::FileList) && !Scope::MainViews.overlaps(Scope::SearchResults) && !Scope::MainViews.overlaps(Scope::ListWindow));
        // a bare key would take the keys of every view
        assert!(k.check(Action::NormalFindFile, &b("J")).unwrap_err().contains("needs Space, Ctrl or Alt"));
        assert!(k.check(Action::NormalFindFile, &b("Ctrl+R")).unwrap_err().contains("fixed meaning"));
        assert_eq!(k.set(Action::NormalFindFile, b("Space P")), Ok(()));
        assert_eq!(k.set(Action::NormalSearchAll, b("Ctrl+Alt+S")), Ok(()));
        // one poll reads the main views and normal mode as one sequence
        let mut k = linux();
        let both = [Scope::MainViews, Scope::EditorNormal];
        let none = Modifiers::NONE;
        let poll = |k: &mut Keymap, key| {
            let ctx = egui::Context::default();
            let mut out = None;
            let mut full = ctx.run_ui(RawInput { events: vec![key_event(key, none)], ..Default::default() }, |ui| out = ui.input_mut(|i| k.poll_in(i, &both)));
            full.textures_delta.clear();
            out
        };
        assert_eq!(poll(&mut k, Key::Space), None);
        assert_eq!(poll(&mut k, Key::F), None);
        assert_eq!(poll(&mut k, Key::G), Some(Action::NormalSearchAll));
        assert_eq!(poll(&mut k, Key::Space), None);
        assert_eq!(poll(&mut k, Key::Tab), Some(Action::NormalAlternate));
    }

    // spec: NAV-071
    #[test]
    fn nav_071_the_glossary_of_the_user_guide_names_every_definable_action() {
        let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/userguide/Glossary.md")).unwrap();
        let mut missing = vec![];
        let (linux, mac) = (linux(), Keymap::for_os(true));
        for d in defs() {
            // by its id, or by every default key, each written as inline code (`Ctrl+W`)
            let by_id = text.contains(&format!("`{}`", d.id));
            let keys: Vec<String> = linux.bindings(d.action).iter().map(Binding::display).collect();
            if !by_id && !keys.iter().all(|k| text.contains(&format!("`{k}`"))) {
                missing.push(format!("{} ({}): {}", d.id, d.label, keys.join(" / ")));
            }
            // the keys macOS has instead, written the Mac way
            if d.action.mac_defaults().is_some() && !by_id {
                for b in mac.bindings(d.action) {
                    let shown = b.display().replace("Ctrl+", "Cmd+").replace("Alt+", "Opt+");
                    if !text.contains(&format!("`{shown}`")) {
                        missing.push(format!("{} on macOS: {shown}", d.id));
                    }
                }
            }
            // the section of Settings → Keybindings it is listed in
            if !text.contains(d.scope.label()) {
                missing.push(format!("{}: the section {:?}", d.id, d.scope.label()));
            }
        }
        assert!(missing.is_empty(), "docs/userguide/Glossary.md does not name: {missing:#?}");
    }

    // spec: NAV-006, EDIT-153, EDIT-141
    #[test]
    fn the_docs_list_every_default_binding() {
        let k = linux();
        for file in ["README.md", "docs/FEATURES.md"] {
            let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
            let table = text.split("\n## Keyboard\n").nth(1).unwrap_or_else(|| panic!("{file} has no Keyboard section")).split("\n## ").next().unwrap();
            for d in defs() {
                for bind in k.bindings(d.action) {
                    let shown = bind.display();
                    // as a whole word: "j" must not count for the j of "jump"
                    let found = table.match_indices(&shown).any(|(i, m)| {
                        let before = table[..i].chars().next_back();
                        let after = table[i + m.len()..].chars().next();
                        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
                        !word(before) && !word(after)
                    });
                    assert!(found, "{file}: the Keyboard table does not list {shown} ({})", d.label);
                }
            }
            // the keys macOS has instead (KEY-019), written the Mac way: Cmd and Opt for Ctrl and Alt
            for d in defs().filter(|d| d.action.mac_defaults().is_some()) {
                for bind in Keymap::for_os(true).bindings(d.action) {
                    let shown = bind.display().replace("Ctrl+", "Cmd+").replace("Alt+", "Opt+");
                    assert!(table.contains(&shown), "{file}: the Keyboard table does not list {shown} for macOS ({})", d.label);
                }
            }
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Os {
        Linux,
        Windows,
        Mac,
    }

    /// Why the chord is no default key on this system (KEY-019): what the system, the desktop or the
    /// app menu keeps for itself, or `None` when it is free. `Chord.ctrl` is Cmd on a Mac. For Linux
    /// it is the union of GNOME, KDE, XFCE, Cinnamon and MATE; Super is never a modifier of Shale.
    fn os_reserved(os: Os, scope: Scope, c: Chord) -> Option<&'static str> {
        let (ctrl, alt, shift, key) = (c.ctrl, c.alt, c.shift, c.key);
        let arrow = matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown);
        let function = (Key::F1..=Key::F12).contains(&key);
        match os {
            Os::Mac => match (ctrl, alt, shift, key) {
                (true, false, false, Key::H) => Some("Hide (app menu)"),
                (true, true, false, Key::H) => Some("Hide Others (app menu)"),
                (true, false, false, Key::Q) => Some("Quit (app menu)"),
                (true, false, true, Key::Q) => Some("Log out"),
                (true, false, false, Key::M) => Some("Minimise"),
                (true, false, false, Key::Tab) => Some("Switch app"),
                (true, false, false, Key::Space) => Some("Spotlight"),
                (true, true, false, Key::Space) => Some("Finder search"),
                (true, false, true, Key::Num3 | Key::Num4 | Key::Num5) => Some("Screenshot"),
                (true, false, false, Key::Backtick) => Some("Next window of the app"),
                (true, true, false, Key::Escape) => Some("Force Quit"),
                (true, true, false, Key::D) => Some("Dock"),
                (true, false, true, Key::Slash) => Some("Help menu"),
                // word and paragraph moves in text, which a shortcut runs before
                (false, true, false, _) if arrow && matches!(scope, Scope::Global | Scope::NoteView | Scope::Editor) => Some("Option+arrow moves in text"),
                _ => None,
            },
            Os::Windows => match (ctrl, alt, shift, key) {
                (false, true, false, Key::F4) => Some("close window"),
                (false, true, false, Key::Tab) => Some("switch window"),
                (false, true, false, Key::Space) => Some("window menu"),
                (false, true, false, Key::Escape) => Some("next window"),
                (true, false, false, Key::Escape) => Some("Start menu"),
                (true, false, true, Key::Escape) => Some("Task Manager"),
                (true, true, false, Key::Delete) => Some("security screen"),
                // AltGr arrives as Ctrl+Alt and types a character on many layouts
                (true, true, _, k) if k.symbol_or_name().chars().count() == 1 && !arrow => Some("AltGr + character"),
                _ => None,
            },
            Os::Linux => match (ctrl, alt, shift, key) {
                (true, true, false, _) if arrow => Some("switch workspace"),
                (true, true, false, Key::L) => Some("lock screen"),
                (true, true, false, Key::T) => Some("terminal"),
                (true, true, false, Key::D) => Some("show desktop"),
                (true, true, false, Key::Delete) => Some("log out"),
                (true, false, true, Key::U) => Some("Unicode input of IBus and GTK"),
                (true, true, false, Key::Backspace) => Some("kill the X server"),
                (true, true, false, Key::Escape) => Some("kill a window"),
                (false, true, false, _) if function => Some("Alt+F1…F12 of the desktops"),
                (false, true, false, Key::Tab) => Some("switch window"),
                (false, true, false, Key::Space) => Some("window menu"),
                (false, true, false, Key::Escape) => Some("next window"),
                (false, true, false, Key::Backtick) => Some("next window of the app"),
                _ => None,
            },
        }
    }

    // spec: KEY-019, KEY-058, KEY-054
    #[test]
    fn no_default_key_is_one_the_system_reserves_on_linux_windows_or_macos() {
        for (os, mac) in [(Os::Linux, false), (Os::Windows, false), (Os::Mac, true)] {
            let k = if matches!(os, Os::Windows) { Keymap::for_windows() } else { Keymap::for_os(mac) };
            let mut checked = 0;
            for d in defs() {
                for bind in k.bindings(d.action) {
                    checked += 1;
                    let first = bind.0[0];
                    assert_eq!(os_reserved(os, d.scope, first), None, "{os:?}: the default {} of {} is reserved", bind.display(), d.id);
                }
            }
            assert!(checked > 60, "{os:?}: {checked} defaults checked");
        }
    }

    // spec: KEY-019
    #[test]
    fn the_lists_of_reserved_keys_catch_the_old_defaults_and_not_the_new_ones() {
        let c = |t: &str| Chord::parse(t).unwrap();
        // what these defaults were: each is reserved on the system it was reported for
        for (os, scope, old) in [
            (Os::Mac, Scope::Global, "Ctrl+H"),
            (Os::Mac, Scope::Global, "Ctrl+Alt+H"),
            (Os::Mac, Scope::Global, "Alt+Left"),
            (Os::Windows, Scope::Global, "Ctrl+Alt+W"),
            (Os::Windows, Scope::Global, "Ctrl+Alt+L"),
            (Os::Linux, Scope::Global, "Ctrl+Alt+Left"),
            (Os::Linux, Scope::Global, "Ctrl+Alt+Right"),
            (Os::Linux, Scope::Global, "Ctrl+Alt+L"),
            (Os::Linux, Scope::NoteView, "Ctrl+Shift+U"),
        ] {
            assert!(os_reserved(os, scope, c(old)).is_some(), "{os:?} {old}");
        }
        // Alt+Left is the Back key on Linux and Windows, and Option+arrow only matters on a Mac
        assert_eq!(os_reserved(Os::Linux, Scope::Global, c("Alt+Left")), None);
        assert_eq!(os_reserved(Os::Windows, Scope::Global, c("Alt+Left")), None);
        assert_eq!(os_reserved(Os::Mac, Scope::FileList, c("Alt+Left")), None);
        // Ctrl+Alt+arrows are no AltGr keys on Windows; Ctrl+Shift+W is free everywhere
        assert_eq!(os_reserved(Os::Windows, Scope::Global, c("Ctrl+Alt+Left")), None);
        for os in [Os::Linux, Os::Windows, Os::Mac] {
            assert_eq!(os_reserved(os, Scope::Global, c("Ctrl+Shift+W")), None);
        }
    }

    // spec: KEY-019, KEY-080
    #[test]
    fn key_080_macos_has_its_own_defaults_for_the_listed_actions() {
        let (linux, mac) = (Keymap::for_os(false), Keymap::for_os(true));
        for (action, on_linux, on_mac) in [
            (Action::Back, "Alt+Left", "Ctrl+OpenBracket"),
            (Action::Forward, "Alt+Right", "Ctrl+CloseBracket"),
            (Action::PrevTab, "Ctrl+PageUp", "Ctrl+Alt+Left"),
            (Action::NextTab, "Ctrl+PageDown", "Ctrl+Alt+Right"),
            // Cmd+Tab is the system's (KEY-019, KEY-076)
            (Action::AlternateView, "Ctrl+Tab", "Ctrl+Alt+6"),
            (Action::NoteReplace, "Ctrl+H", "Ctrl+Alt+F"),
        ] {
            assert_eq!(linux.bindings(action), vec![b(on_linux)], "{action:?} on Linux and Windows");
            assert_eq!(mac.bindings(action), vec![b(on_mac)], "{action:?} on macOS");
            assert!(linux.is_default(action) && mac.is_default(action));
        }
        // the focus sidebar / editor actions have no default any more, so the macOS keys of KEY-019 for them are gone (KEY-075)
        for a in [Action::FocusSidebar, Action::FocusEditor] {
            assert!(a.mac_defaults().is_none() && linux.bindings(a).is_empty() && mac.bindings(a).is_empty());
        }
        // the left sidebar has Cmd+B on macOS, besides Alt+, elsewhere (KEY-074)
        assert_eq!(linux.bindings(Action::SidebarLeft), vec![b("Ctrl+B"), b("Alt+Comma")]);
        assert_eq!(mac.bindings(Action::SidebarLeft), vec![b("Ctrl+B")]);
        assert!(!Action::SidebarLeft.is_alt_key() && Action::SidebarRight.is_alt_key());
        // the pane keys are the same on both, and close pane only differs in what Ctrl means
        assert_eq!(linux.bindings(Action::PrevPane), vec![b("Shift+F6")]);
        assert_eq!(linux.bindings(Action::NextPane), vec![b("F6")]);
        assert_eq!(mac.bindings(Action::PrevPane), vec![b("Shift+F6")]);
        assert_eq!(mac.bindings(Action::NextPane), vec![b("F6")]);
        assert_eq!(linux.bindings(Action::ClosePane), vec![b("Ctrl+Shift+W")]);
        assert_eq!(mac.bindings(Action::ClosePane), vec![b("Ctrl+Shift+W")]);
        assert_eq!(mac.display(Action::Back), "Ctrl+[", "Chord.ctrl is Cmd on a Mac, the docs say Cmd+[");
        // the new keys pass the rules of KEY-005 (Shift+F6 is a function key)
        for action in [Action::PrevPane, Action::NextPane, Action::PrevTab, Action::NextTab, Action::ClosePane, Action::AlternateView] {
            for k in [&linux, &mac] {
                for bind in k.bindings(action) {
                    assert_eq!(k.check_rules(action, &bind), Ok(()), "{action:?} {}", bind.display());
                }
            }
        }
        // the user's own binding is not refused for being reserved (KEY-019): Ctrl+Alt+Left works on KDE
        let mut l = Keymap::for_os(false);
        assert_eq!(l.set(Action::PrevPane, b("Ctrl+Alt+Left")), Ok(()));
        assert_eq!(l.overrides().get("global.prev_pane"), Some(&vec!["Ctrl+Alt+Left".to_string()]));
    }

    // spec: CLIP-056, KEY-005
    #[test]
    fn clip_056_ctrl_alt_v_is_the_default_key_of_paste_as_markdown() {
        let a = Action::NotePasteMarkdown;
        let chord = Modifiers::COMMAND | Modifiers::ALT;
        let mut k = linux();
        assert_eq!(k.bindings(a), vec![b("Ctrl+Alt+V")]);
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::V, chord)]), Some(a));
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::V, Modifiers::COMMAND)]), None, "Ctrl+V stays the plain paste");
        // macOS: Ctrl is Cmd there, so the same chord is Cmd+Option+V; it is no Alt key of the buttons, so it is bound there too
        let mut m = Keymap::for_os(true);
        assert_eq!(m.bindings(a), vec![b("Ctrl+Alt+V")]);
        assert_eq!(frame(&mut m, Scope::NoteView, vec![key_event(Key::V, chord)]), Some(a));
        // Windows reserves Ctrl+Alt+<character> for AltGr (KEY-019): no default there, and the person can still bind one
        let mut w = Keymap::for_windows();
        assert_eq!(w.bindings(a), vec![]);
        assert!(w.is_default(a) && w.is_windows() && !k.is_windows());
        assert_eq!(frame(&mut w, Scope::NoteView, vec![key_event(Key::V, chord)]), None);
        assert_eq!(w.set(a, b("Ctrl+Alt+V")), Ok(()));
        assert_eq!(frame(&mut w, Scope::NoteView, vec![key_event(Key::V, chord)]), Some(a), "a key the person binds works");
        // it stays rebindable
        k.set(a, b("Ctrl+Alt+M")).unwrap();
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::V, chord)]), None);
    }

    // spec: KEY-051
    #[test]
    fn key_051_only_the_editor_scope_may_shadow_global() {
        let k = linux_with_ctrl_h();
        // the listed pair on its default key is a shadowing and no clash, from both sides
        assert_eq!(k.shadows_of(Action::NoteReplace, &b("Ctrl+H")), vec![Action::FocusSidebar]);
        assert_eq!(k.shadows_of(Action::FocusSidebar, &b("Ctrl+H")), vec![Action::NoteReplace]);
        assert_eq!(k.clashes_of(Action::NoteReplace, &b("Ctrl+H")), vec![]);
        assert_eq!(k.clashes_of(Action::FocusSidebar, &b("Ctrl+H")), vec![]);
        // no other action shadows anything, also not a Note view action over Global
        assert_eq!(k.shadows_of(Action::NoteBold, &b("Ctrl+H")), vec![]);
        assert_eq!(k.clashes_of(Action::NoteBold, &b("Ctrl+H")), vec![Action::FocusSidebar, Action::NoteReplace]);
        // the Editor scope overlaps Global, the note view, the main views and normal mode, and nothing else
        for other in [Scope::Global, Scope::NoteView, Scope::MainViews, Scope::EditorNormal, Scope::Editor] {
            assert!(Scope::Editor.overlaps(other) && other.overlaps(Scope::Editor), "{other:?}");
        }
        for other in [Scope::FileList, Scope::SearchResults, Scope::ListWindow, Scope::MAIL_VIEW] {
            assert!(!Scope::Editor.overlaps(other) && !other.overlaps(Scope::Editor), "{other:?}");
        }
    }

    // spec: KEY-051
    #[test]
    fn key_051_two_global_actions_or_two_editor_actions_still_clash() {
        let k = linux_with_ctrl_h();
        assert_eq!(k.clashes_of(Action::Save, &b("Ctrl+H")), vec![Action::FocusSidebar, Action::NoteReplace], "Global against Global, and against the Editor action");
        assert_eq!(k.check(Action::Save, &b("Ctrl+H")), Err("Ctrl+H is already used by “Keyboard one place to the left (pane, then left sidebar)”".to_string()));
        assert!(Scope::Editor.overlaps(Scope::Editor), "two Editor actions are in one scope, so they clash like any two");
        // the Editor action on another Global key is a clash
        assert_eq!(k.clashes_of(Action::NoteReplace, &b("Ctrl+W")), vec![Action::CloseTab]);
    }

    // spec: KEY-051
    #[test]
    fn key_051_any_other_editor_over_global_overlap_is_a_clash() {
        let mut k = linux();
        k.set(Action::NoteReplace, b("Ctrl+Alt+K")).unwrap();
        assert_eq!(k.shadows_of(Action::NoteReplace, &b("Ctrl+Alt+K")), vec![]);
        assert_eq!(k.check(Action::Save, &b("Ctrl+Alt+K")), Err("Ctrl+Alt+K is already used by “Find and replace in the note (opens the find bar with its replace row)”".to_string()));
        assert!(k.check(Action::CloseTab, &b("Ctrl+Alt+K")).is_err(), "any other Global action on that key is a clash too");
    }

    // spec: KEY-051
    #[test]
    fn key_051_editor_keys_follow_the_text_editing_rules() {
        let k = linux();
        assert!(k.check_rules(Action::NoteReplace, &b("G")).unwrap_err().contains("needs Ctrl or Alt"));
        assert!(k.check_rules(Action::NoteReplace, &b("Ctrl+Z")).unwrap_err().contains("reserved for text editing"));
        assert!(k.check_rules(Action::NoteReplace, &b("Ctrl+A")).is_err());
        assert!(k.check_rules(Action::NoteReplace, &b("Alt+Up")).unwrap_err().contains("fixed meaning"));
        assert_eq!(k.check_rules(Action::NoteReplace, &b("F4")), Ok(()), "a function key is fine");
        assert_eq!(k.check_rules(Action::NoteReplace, &b("Ctrl+Alt+R")), Ok(()));
    }

    // spec: KEY-052
    #[test]
    fn key_052_the_one_listed_shadowing_is_accepted_and_listed_not_refused() {
        let mut k = linux();
        // (focus sidebar has no default key since KEY-075: a person who binds it to Ctrl+H gets the pair)
        k.set(Action::FocusSidebar, b("Ctrl+H")).unwrap();
        assert_eq!(k.check(Action::NoteReplace, &b("Ctrl+H")), Ok(()));
        // moved away and back: still no overwrite question
        k.set(Action::NoteReplace, b("Ctrl+Alt+R")).unwrap();
        assert_eq!(k.set(Action::NoteReplace, b("Ctrl+H")), Ok(()));
        assert!(k.is_default(Action::NoteReplace) && !k.is_default(Action::FocusSidebar));
        // a sequence that starts with the key is the same pair
        assert_eq!(k.shadows_of(Action::NoteReplace, &b("Ctrl+H Ctrl+K")), vec![Action::FocusSidebar]);
        // and a saved keymap with the pair is kept on load (KEY-007)
        let saved: BTreeMap<String, Vec<String>> = [("note.replace".to_string(), vec!["Ctrl+H".to_string(), "Ctrl+Alt+R".to_string()])].into_iter().collect();
        assert_eq!(Keymap::from_overrides_for(&saved, false).bindings(Action::NoteReplace), vec![b("Ctrl+H"), b("Ctrl+Alt+R")]);
    }

    // spec: KEY-052
    #[test]
    fn key_052_clashes_of_leaves_out_the_shadowed_pair() {
        let mut k = linux();
        k.set(Action::FocusSidebar, b("Ctrl+H")).unwrap();
        assert_eq!(k.clashes_of(Action::NoteReplace, &b("Ctrl+H")), Vec::<Action>::new());
        assert_eq!(k.clashes_of(Action::FocusSidebar, &b("Ctrl+H")), Vec::<Action>::new());
        // an unrelated overlap is still listed
        assert_eq!(k.clashes_of(Action::NoteReplace, &b("Ctrl+E")), vec![Action::ToggleReading]);
    }

    // spec: KEY-052, KEY-081, EDIT-303
    #[test]
    fn key_075_the_defaults_shadow_nothing_on_any_system() {
        // (KEY-075: Ctrl+H is free of focus sidebar; the one shadowing left is vim's Ctrl+6 over pane 6, KEY-076)
        for mac in [false, true] {
            let k = Keymap::for_os(mac);
            let (mut replace, mut alternate) = (0, 0);
            for x in defs() {
                for bx in k.bindings(x.action) {
                    for y in k.shadows_of(x.action, &bx) {
                        assert!(is_shadow_pair(x.action, y), "{} shadows {y:?}", x.id);
                        // each pair is counted once, from the side of the scope that wins
                        replace += usize::from(x.action == Action::NoteReplace);
                        alternate += usize::from(x.action == Action::NormalAlternate);
                    }
                }
            }
            assert_eq!((replace, alternate), (0, 1), "mac: {mac}: note.replace shadows nothing, normal.alternate_view shadows pane 6");
        }
        let k = linux();
        assert!(k.bindings(Action::FocusSidebar).is_empty() && k.bindings(Action::FocusEditor).is_empty());
        assert_eq!(k.shadows_of(Action::NormalAlternate, &b("Ctrl+6")), vec![Action::FocusPane6]);
        assert_eq!(k.shadows_of(Action::FocusPane6, &b("Ctrl+6")), vec![Action::NormalAlternate]);
        assert_eq!(k.shadow_notes(Action::NormalAlternate), vec!["Ctrl+6 in vim normal mode; elsewhere “Pane 6” keeps it".to_string()]);
        assert_eq!(k.shadow_notes(Action::FocusPane6), vec!["In vim normal mode, Ctrl+6 does “Back to the previous view of this tab (again: forward)” instead".to_string()]);
        // vim's page keys (KEY-081): Ctrl+F and Ctrl+B shadow the find bar and the sidebar in normal mode, Ctrl+D and Ctrl+U shadow nothing
        assert_eq!(k.shadows_of(Action::NormalPageDown, &b("Ctrl+F")), vec![Action::NoteFind]);
        assert_eq!(k.shadows_of(Action::NormalPageUp, &b("Ctrl+B")), vec![Action::SidebarLeft]);
        assert_eq!(k.shadows_of(Action::NoteFind, &b("Ctrl+F")), vec![Action::NormalPageDown]);
        assert_eq!(k.shadows_of(Action::SidebarLeft, &b("Ctrl+B")), vec![Action::NormalPageUp]);
        assert!(k.shadows_of(Action::NormalHalfPageDown, &b("Ctrl+D")).is_empty() && k.shadows_of(Action::NormalHalfPageUp, &b("Ctrl+U")).is_empty());
        assert_eq!(k.shadow_notes(Action::NormalPageDown), vec!["Ctrl+F in vim normal mode; elsewhere “Find in the note (opens the find bar)” keeps it".to_string()]);
        assert_eq!(k.shadow_notes(Action::NormalPageUp), vec!["Ctrl+B in vim normal mode; elsewhere “Show or hide the left sidebar” keeps it".to_string()]);
        assert_eq!(k.shadow_notes(Action::NoteFind), vec!["In vim normal mode, Ctrl+F does “Move a page down (vim: Ctrl+F)” instead".to_string()]);
        assert_eq!(k.shadow_notes(Action::SidebarLeft), vec!["In vim normal mode, Ctrl+B does “Move a page up (vim: Ctrl+B)” instead".to_string()]);
        for a in [Action::NormalPageDown, Action::NormalPageUp, Action::NormalHalfPageDown, Action::NormalHalfPageUp] {
            assert_eq!(a.def().scope, Scope::EditorNormal);
        }
        // vim's jump list (EDIT-303): Ctrl+O shadows the quick switcher's second key in normal mode, Ctrl+I shadows nothing
        assert_eq!(texts(&k, Action::NormalJumpBack), vec!["Ctrl+O".to_string()]);
        assert_eq!(texts(&k, Action::NormalJumpForward), vec!["Ctrl+I".to_string()]);
        assert_eq!(k.shadows_of(Action::NormalJumpBack, &b("Ctrl+O")), vec![Action::QuickSwitcher]);
        assert_eq!(k.shadows_of(Action::QuickSwitcher, &b("Ctrl+O")), vec![Action::NormalJumpBack]);
        assert!(k.shadows_of(Action::NormalJumpForward, &b("Ctrl+I")).is_empty());
        assert_eq!(k.check(Action::NormalJumpBack, &b("Ctrl+O")), Ok(()), "a shadowing is no clash");
        assert_eq!(k.check(Action::NormalJumpForward, &b("Ctrl+I")), Ok(()));
        assert_eq!(k.shadow_notes(Action::NormalJumpBack), vec!["Ctrl+O in vim normal mode; elsewhere “Quick switcher” keeps it".to_string()]);
        assert_eq!(k.shadow_notes(Action::QuickSwitcher), vec!["In vim normal mode, Ctrl+O does “Jump back to where the last jump left (vim: Ctrl+O)” instead".to_string()]);
    }

    // spec: KEY-052
    #[test]
    fn key_052_close_tab_on_ctrl_h_is_a_reported_clash_with_note_replace_even_when_focus_sidebar_moved() {
        let mut k = linux();
        k.set(Action::FocusSidebar, b("Ctrl+H")).unwrap();
        assert_eq!(k.clashes_of(Action::CloseTab, &b("Ctrl+H")), vec![Action::FocusSidebar, Action::NoteReplace]);
        k.set(Action::FocusSidebar, b("Ctrl+Alt+B")).unwrap();
        assert_eq!(k.clashes_of(Action::CloseTab, &b("Ctrl+H")), vec![Action::NoteReplace]);
        assert!(k.check(Action::CloseTab, &b("Ctrl+H")).is_err());
        // on load such a keymap is ignored (KEY-007)
        let saved: BTreeMap<String, Vec<String>> = [("global.close_tab".to_string(), vec!["Ctrl+H".to_string()])].into_iter().collect();
        assert!(Keymap::from_overrides_for(&saved, false).overrides().is_empty());
        // moving note.replace off Ctrl+H leaves no overlap at all
        k.set(Action::NoteReplace, b("Ctrl+Alt+R")).unwrap();
        assert_eq!(k.clashes_of(Action::CloseTab, &b("Ctrl+H")), vec![]);
    }

    // spec: KEY-053
    #[test]
    fn key_053_the_notes_name_both_keys_as_the_tab_shows_them_and_go_with_the_shadowing() {
        let mut k = linux();
        k.set(Action::FocusSidebar, b("Ctrl+H")).unwrap();
        assert_eq!(k.shadow_notes(Action::NoteReplace), vec!["Ctrl+H in the editor; elsewhere “Keyboard one place to the left (pane, then left sidebar)” keeps it".to_string()]);
        assert_eq!(k.shadow_notes(Action::FocusSidebar), vec!["In the editor, Ctrl+H does “Find and replace in the note (opens the find bar with its replace row)” instead".to_string()]);
        assert!(k.shadow_notes(Action::Save).is_empty());
        k.set(Action::NoteReplace, b("Ctrl+Alt+R")).unwrap();
        assert!(k.shadow_notes(Action::NoteReplace).is_empty() && k.shadow_notes(Action::FocusSidebar).is_empty());
        assert!(Keymap::for_os(true).shadow_notes(Action::NoteReplace).is_empty());
    }

    // spec: KEY-054
    #[test]
    fn key_054_the_find_keys_have_the_listed_defaults_on_every_system() {
        let (linux, mac) = (Keymap::for_os(false), Keymap::for_os(true));
        for (action, scope, on_linux, on_mac) in [
            (Action::NoteFind, Scope::NoteView, "Ctrl+F", "Ctrl+F"),
            (Action::NoteReplace, Scope::Editor, "Ctrl+H", "Ctrl+Alt+F"),
            (Action::NoteFindNext, Scope::NoteView, "F3", "Ctrl+G"),
            (Action::NoteFindPrev, Scope::NoteView, "Shift+F3", "Ctrl+Shift+G"),
        ] {
            assert_eq!(action.def().scope, scope, "{action:?}");
            assert_eq!(linux.bindings(action), vec![b(on_linux)], "{action:?} on Linux and Windows");
            assert_eq!(mac.bindings(action), vec![b(on_mac)], "{action:?} on macOS");
            assert!(linux.is_default(action) && mac.is_default(action));
            assert!(!action.is_alt_key(), "none of them is an Alt key");
        }
    }

    // spec: KEY-054
    #[test]
    fn key_054_the_mac_default_of_replace_is_cmd_alt_f_and_none_is_cmd_h() {
        let mac = Keymap::for_os(true);
        for d in defs().filter(|d| d.id.starts_with("note.find") || d.id == "note.replace") {
            for bind in mac.bindings(d.action) {
                assert_ne!(bind, b("Ctrl+H"), "Cmd+H is the system's Hide: {}", d.id);
                assert_eq!(os_reserved(Os::Mac, d.scope, bind.0[0]), None, "{}", d.id);
            }
        }
        assert_eq!(os_reserved(Os::Mac, Scope::Editor, b("Ctrl+H").0[0]), Some("Hide (app menu)"));
        assert!(mac.bindings(Action::FocusSidebar).is_empty(), "no default on macOS or anywhere (KEY-075)");
        // on Linux and Windows Ctrl+Alt+F is no default (Windows reserves Ctrl+Alt+character)
        let k = linux();
        assert!(!defs().any(|d| k.bindings(d.action).contains(&b("Ctrl+Alt+F"))));
        assert!(os_reserved(Os::Windows, Scope::Editor, b("Ctrl+Alt+F").0[0]).is_some());
    }

    /// A list of key texts.
    macro_rules! v {
        ($($x:expr),*) => {
            vec![$($x.to_string()),*]
        };
    }

    fn texts(k: &Keymap, a: Action) -> Vec<String> {
        k.bindings(a).iter().map(Binding::to_text).collect()
    }

    // spec: KEY-073
    #[test]
    fn key_073_the_hjkl_defaults_follow_the_pattern_in_every_list() {
        let k = linux();
        // lists without a text field: no modifier for a line, Shift for a group, h / l out of and into, Shift+h / Shift+l move the item
        assert_eq!((texts(&k, Action::TreeNextFile), texts(&k, Action::TreePrevFile)), (v!["J", "Down"], v!["K", "Up"]));
        assert_eq!((texts(&k, Action::TreeNextFolder), texts(&k, Action::TreePrevFolder)), (v!["Shift+J"], v!["Shift+K"]));
        assert_eq!((texts(&k, Action::TreeIntoFolder), texts(&k, Action::TreeOutOfFolder)), (v!["L", "Right"], v!["H", "Left"]));
        assert_eq!((texts(&k, Action::HitNext), texts(&k, Action::HitPrev)), (v!["J", "Down"], v!["K", "Up"]));
        // (the Ctrl keys stay beside them where a text field can have the keyboard: the search box, the mail search)
        assert_eq!((texts(&k, Action::HitNextFile), texts(&k, Action::HitPrevFile)), (v!["Shift+J", "Ctrl+J"], v!["Shift+K", "Ctrl+K"]));
        assert_eq!((texts(&k, Action::MAIL_NEXT), texts(&k, Action::MAIL_PREV)), (v!["J", "Down"], v!["K", "Up"]));
        assert_eq!((texts(&k, Action::MAIL_NEXT_FOLDER), texts(&k, Action::MAIL_PREV_FOLDER)), (v!["Shift+J", "Ctrl+J"], v!["Shift+K", "Ctrl+K"]));
        assert_eq!((texts(&k, Action::MAIL_PANE_OUT), texts(&k, Action::MAIL_PANE_IN)), (v!["H"], v!["L"]));
        assert_eq!(texts(&k, Action::MAIL_LOAD), v!["Shift+L"], "the other mail keys do not change");
        assert_eq!((texts(&k, Action::BoardCardNextLane), texts(&k, Action::BoardCardPrevLane)), (v!["Shift+L", "Alt+Shift+Right"], v!["Shift+H", "Alt+Shift+Left"]));
        // lists with a text field: Ctrl for a line, Ctrl+Shift for a group
        assert_eq!((texts(&k, Action::ListNext), texts(&k, Action::ListPrev)), (v!["Down", "Ctrl+J"], v!["Up", "Ctrl+K"]));
        assert_eq!((texts(&k, Action::ListNextGroup), texts(&k, Action::ListPrevGroup)), (v!["Ctrl+Shift+J"], v!["Ctrl+Shift+K"]));
        // the stored ids do not change
        assert_eq!(Action::TreeNextFolder.def().id, "files.next_folder");
        assert_eq!(Action::HitNextFile.def().id, "search.next_file");
        assert_eq!(Action::MAIL_NEXT_FOLDER.def().id, "mail.next_folder");
        // H, J, K, L always mean left, down, up, right: no default of these letters in any list means anything else
        for (a, key) in [(Action::TreeNextFile, Key::J), (Action::TreePrevFile, Key::K), (Action::TreeIntoFolder, Key::L), (Action::TreeOutOfFolder, Key::H), (Action::MAIL_PANE_IN, Key::L), (Action::MAIL_PANE_OUT, Key::H)] {
            assert!(k.bindings(a).iter().any(|bind| bind.0[0].key == key && !bind.0[0].ctrl && !bind.0[0].alt && !bind.0[0].shift), "{a:?}");
        }
    }

    // spec: KEY-074, KEY-019
    #[test]
    fn key_074_the_global_defaults_are_the_vs_code_keys() {
        let (linux, mac, win) = (Keymap::for_os(false), Keymap::for_os(true), Keymap::for_windows());
        for k in [&linux, &mac, &win] {
            assert_eq!(texts(k, Action::QuickSwitcher), v!["Ctrl+P", "Ctrl+O"], "Ctrl+P first, Ctrl+O kept");
            assert_eq!(texts(k, Action::CommandPalette), v!["Ctrl+Shift+P"]);
            assert_eq!(texts(k, Action::ShowFiles), v!["Ctrl+Shift+E"]);
            assert_eq!(texts(k, Action::GoToHeading), v!["Ctrl+Shift+O"]);
            assert_eq!(texts(k, Action::ReopenTab), v!["Ctrl+Shift+T"]);
            assert!(k.bindings(Action::ThreadOverview).is_empty(), "the thread overview has no default key");
            assert_eq!(k.display(Action::ThreadOverview), "not set");
        }
        // Ctrl+Alt+P: the focus timer; none on Windows (KEY-019 reserves Ctrl+Alt+character there)
        assert_eq!(texts(&linux, Action::FocusToggle), v!["Ctrl+Alt+P"]);
        assert_eq!(texts(&mac, Action::FocusToggle), v!["Ctrl+Alt+P"]);
        assert!(win.bindings(Action::FocusToggle).is_empty());
        // Ctrl+B for the left sidebar besides Alt+, : an Alt key no more, so macOS has Cmd+B
        assert_eq!(texts(&linux, Action::SidebarLeft), v!["Ctrl+B", "Alt+Comma"]);
        assert_eq!(texts(&win, Action::SidebarLeft), v!["Ctrl+B", "Alt+Comma"]);
        assert_eq!(texts(&mac, Action::SidebarLeft), v!["Ctrl+B"]);
        assert!(!Action::SidebarLeft.is_alt_key());
        // the new actions are Global and definable
        for (a, id) in [(Action::GoToHeading, "global.go_to_heading"), (Action::ReopenTab, "global.reopen_tab")] {
            assert_eq!((a.def().id, a.def().scope), (id, Scope::Global));
        }
        assert_eq!(Action::GoToHeading.def().label, "Go to a heading of the open note");
        assert_eq!(Action::ReopenTab.def().label, "Reopen the last closed tab");
        // none of the old keys of the moved actions is bound any more
        assert!(!defs().any(|d| linux.bindings(d.action).contains(&b("Ctrl+Shift+B"))), "the old key of the file list is free");
        // Ctrl+Shift+O no longer folds all (KEY-077)
        assert_eq!(linux.bindings(Action::GoToHeading), vec![b("Ctrl+Shift+O")]);
        assert!(!linux.bindings(Action::NoteFoldAll).contains(&b("Ctrl+Shift+O")));
    }

    // spec: KEY-075
    #[test]
    fn key_075_ctrl_0_to_9_are_the_pane_keys_and_ctrl_h_l_have_no_default() {
        for k in [Keymap::for_os(false), Keymap::for_os(true), Keymap::for_windows()] {
            for (n, a) in FOCUS_PANES.iter().enumerate() {
                assert_eq!(texts(&k, *a), vec![format!("Ctrl+{n}")]);
                assert_eq!((a.pane_number(), a.def().id.to_string(), a.def().scope), (Some(n), format!("global.focus_pane_{n}"), Scope::Global));
                assert!(!a.is_alt_key());
            }
            assert!(k.bindings(Action::FocusSidebar).is_empty() && k.bindings(Action::FocusEditor).is_empty());
            // F6 / Shift+F6 cycle as before
            assert_eq!((texts(&k, Action::NextPane), texts(&k, Action::PrevPane)), (v!["F6"], v!["Shift+F6"]));
            // vim normal mode: Space w h / j / k / l, in the scope of the main views
            for (a, id, keys) in [
                (Action::NormalPaneLeft, "normal.pane_left", "Space W H"),
                (Action::NormalPaneRight, "normal.pane_right", "Space W L"),
                (Action::NormalPaneNext, "normal.pane_next", "Space W J"),
                (Action::NormalPanePrev, "normal.pane_prev", "Space W K"),
            ] {
                assert_eq!((a.def().id, a.def().scope, texts(&k, a)), (id, Scope::MainViews, vec![keys.to_string()]));
            }
        }
        assert_eq!(Action::FocusPane0.def().label, "Sidebar / file list");
        // Ctrl+H stays Find and replace in the editor and is free elsewhere; Ctrl+L is free
        let k = linux();
        assert_eq!(k.clashes_of(Action::Settings, &b("Ctrl+H")), vec![Action::NoteReplace]);
        assert_eq!(k.clashes_of(Action::Settings, &b("Ctrl+L")), Vec::<Action>::new());
        assert_eq!(texts(&k, Action::NoteReplace), v!["Ctrl+H"]);
    }

    // spec: KEY-076
    #[test]
    fn key_076_ctrl_tab_is_the_alternate_view_and_the_tabs_keep_the_page_keys() {
        let (linux, mac) = (Keymap::for_os(false), Keymap::for_os(true));
        assert_eq!(texts(&linux, Action::AlternateView), v!["Ctrl+Tab"]);
        assert_eq!(texts(&mac, Action::AlternateView), v!["Ctrl+Alt+6"], "Cmd+Tab is the system's");
        assert_eq!((texts(&linux, Action::PrevTab), texts(&linux, Action::NextTab)), (v!["Ctrl+PageUp"], v!["Ctrl+PageDown"]));
        assert_eq!((texts(&mac, Action::PrevTab), texts(&mac, Action::NextTab)), (v!["Ctrl+Alt+Left"], v!["Ctrl+Alt+Right"]));
        assert!(!defs().any(|d| linux.bindings(d.action).contains(&b("Ctrl+Shift+Tab"))), "Ctrl+Shift+Tab has no default");
        // vim normal mode only: Ctrl+6 as a second key of the alternate view, a deliberate shadowing of pane 6
        assert_eq!(texts(&linux, Action::NormalAlternate), v!["Space Tab", "Ctrl+6"]);
        assert_eq!(Action::NormalAlternate.def().scope, Scope::EditorNormal);
        assert_eq!(texts(&linux, Action::FocusPane6), v!["Ctrl+6"]);
        assert_eq!(linux.shadows_of(Action::NormalAlternate, &b("Ctrl+6")), vec![Action::FocusPane6]);
        assert_eq!(linux.clashes_of(Action::NormalAlternate, &b("Ctrl+6")), Vec::<Action>::new(), "listed, not a clash");
        assert_eq!(linux.clashes_of(Action::NormalAlternate, &b("Ctrl+7")), vec![Action::FocusPane7]);
        assert_eq!(linux.check(Action::NormalAlternate, &b("Ctrl+6")), Ok(()));
    }

    // spec: KEY-077
    #[test]
    fn key_077_a_sequence_of_two_ctrl_chords_parses_fires_and_clashes_with_nothing() {
        let mut k = linux();
        let ctrl = Modifiers::COMMAND;
        let seq = b("Ctrl+K Ctrl+0");
        assert_eq!((seq.0.len(), seq.to_text()), (2, "Ctrl+K Ctrl+0".to_string()));
        assert_eq!((texts(&k, Action::NoteFoldAll), texts(&k, Action::NoteUnfoldAll)), (v!["Ctrl+K Ctrl+0"], v!["Ctrl+K Ctrl+J"]));
        // it fires on its last chord, and Ctrl pressed on its own does not cancel the wait
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::K, ctrl)]), None);
        assert!(k.is_waiting(Scope::NoteView, 0.0) && !k.is_waiting(Scope::Global, 0.0), "the Global keys are not read while it waits");
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::ControlLeft, ctrl)]), None);
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::Num0, ctrl)]), Some(Action::NoteFoldAll));
        assert!(!k.is_waiting(Scope::NoteView, 0.0));
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::K, ctrl)]), None);
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::J, ctrl)]), Some(Action::NoteUnfoldAll));
        // another key in between cancels it
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::K, ctrl)]), None);
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::G, Modifiers::NONE)]), None);
        assert_eq!(frame(&mut k, Scope::NoteView, vec![key_event(Key::Num0, ctrl)]), None);
        // Ctrl+K as a first chord clashes with nothing in Global, Note view, Editor, normal mode or Main views, on any system
        for keymap in [Keymap::for_os(false), Keymap::for_os(true), Keymap::for_windows()] {
            for d in defs().filter(|d| d.scope.overlaps(Scope::NoteView)) {
                for bind in keymap.bindings(d.action) {
                    if d.action != Action::NoteFoldAll && d.action != Action::NoteUnfoldAll {
                        assert_ne!(bind.0[0], seq.0[0], "{} starts with Ctrl+K", d.id);
                    }
                }
            }
            assert_eq!(keymap.clashes_of(Action::NoteFoldAll, &seq), Vec::<Action>::new());
            assert_eq!(keymap.check(Action::NoteFoldAll, &seq), Ok(()), "KEY-005: it starts with Ctrl");
            assert_eq!(keymap.check(Action::NoteUnfoldAll, &b("Ctrl+K Ctrl+J")), Ok(()));
        }
        // the chat box's Ctrl+K link is in a scope of its own (KEY-063)
        assert_eq!(texts(&k, Action::CHAT_LINK), v!["Ctrl+K"]);
        // the old keys are free
        assert!(!defs().any(|d| k.bindings(d.action).iter().any(|bind| [b("Ctrl+Shift+I")].contains(bind))));
        // vim normal mode: z c, z o, z M, z R
        for (a, id, keys) in [(Action::NormalFold, "normal.fold", "Z C"), (Action::NormalUnfold, "normal.unfold", "Z O"), (Action::NormalFoldAll, "normal.fold_all", "Z Shift+M"), (Action::NormalUnfoldAll, "normal.unfold_all", "Z Shift+R")]
        {
            assert_eq!((a.def().id, a.def().scope, texts(&k, a)), (id, Scope::EditorNormal, vec![keys.to_string()]));
            assert_eq!(k.check(a, &b(keys)), Ok(()));
        }
        assert_eq!(k.bindings(Action::NormalFold)[0].display(), "z c");
    }

    // spec: KEY-077, KEY-069
    #[test]
    fn key_077_the_bracket_keys_have_a_replacement_on_altgr_layouts() {
        use Layout::{French, German, Italian, Nordic, Spanish, Uk, Us, UsIntl};
        for mac in [false, true] {
            for l in [German, French, Spanish, Italian, Nordic] {
                let k = Keymap::for_os(mac).with_layout(Some(l));
                assert_eq!((texts(&k, Action::NoteFold), texts(&k, Action::NoteUnfold)), (v!["Ctrl+F8"], v!["Ctrl+F11"]), "{l:?} mac {mac}");
                assert_eq!(k.check(Action::NoteFold, &b("Ctrl+F8")), Ok(()));
                assert_eq!(k.check(Action::NoteUnfold, &b("Ctrl+F11")), Ok(()));
            }
            // the layouts that type the brackets plainly keep them
            for l in [Us, Uk, UsIntl] {
                let k = Keymap::for_os(mac).with_layout(Some(l));
                assert_eq!(k.bindings(Action::NoteFold), Keymap::for_os(mac).bindings(Action::NoteFold), "{l:?}");
            }
        }
        // a key the person set is never changed
        let mut k = Keymap::for_os(false).with_layout(Some(German));
        k.set(Action::NoteFold, b("Ctrl+Alt+K")).unwrap();
        assert_eq!(texts(&k, Action::NoteFold), v!["Ctrl+Alt+K"]);
    }

    // spec: KEY-078
    #[test]
    fn key_078_l_is_into_the_folder_and_shift_i_inserts_the_link() {
        let k = linux();
        assert_eq!((Action::TreeIntoFolder.def().id, Action::TreeOutOfFolder.def().id), ("files.into_folder", "files.out_of_folder"));
        assert_eq!((Action::TreeIntoFolder.def().scope, Action::TreeOutOfFolder.def().scope, Action::TreeInsertLink.def().scope), (Scope::FileList, Scope::FileList, Scope::FileList));
        assert_eq!(texts(&k, Action::TreeIntoFolder), v!["L", "Right"]);
        assert_eq!(texts(&k, Action::TreeOutOfFolder), v!["H", "Left"]);
        assert_eq!(texts(&k, Action::TreeInsertLink), v!["Shift+I"]);
        assert_eq!(texts(&k, Action::TreeToggleFolder), v!["Space"], "space still opens and closes");
        assert_eq!(k.check(Action::TreeInsertLink, &b("Shift+I")), Ok(()));
        assert!(k.clashes_of(Action::TreeIntoFolder, &b("L")).is_empty());
        // the same on macOS: no Ctrl in them
        assert_eq!(texts(&Keymap::for_os(true), Action::TreeInsertLink), v!["Shift+I"]);
    }

    // spec: KEY-078
    #[test]
    fn key_078_the_boards_scope_clashes_with_nothing_but_global() {
        for a in [Action::BoardCardNextLane, Action::BoardCardPrevLane] {
            assert_eq!(a.def().scope, Scope::Boards);
        }
        for other in Scope::ALL {
            assert_eq!(Scope::Boards.overlaps(other), other == Scope::Boards || other == Scope::Global, "{other:?}");
            assert_eq!(other.overlaps(Scope::Boards), other == Scope::Boards || other == Scope::Global, "{other:?}");
        }
        let k = linux();
        // Shift+L and Shift+H are the mail view's and vim's keys, and clash with neither
        assert_eq!(texts(&k, Action::MAIL_LOAD), v!["Shift+L"]);
        assert_eq!(k.clashes_of(Action::BoardCardNextLane, &b("Shift+L")), Vec::<Action>::new());
        assert_eq!(k.check(Action::BoardCardPrevLane, &b("Shift+H")), Ok(()));
        // a Global key clashes with it, as everywhere
        assert_eq!(k.clashes_of(Action::BoardCardNextLane, &b("Ctrl+W")), vec![Action::CloseTab]);
        assert_eq!(Scope::Boards.label(), "Boards (a board has the keyboard)");
    }

    // spec: KEY-080, KEY-004, KEY-005, KEY-017, KEY-019
    #[test]
    fn key_080_the_new_defaults_clash_with_nothing_and_none_is_reserved() {
        let new_actions: Vec<Action> =
            [Action::QuickSwitcher, Action::GoToHeading, Action::ReopenTab, Action::ShowFiles, Action::SidebarLeft, Action::AlternateView, Action::NoteFold, Action::NoteUnfold, Action::NoteFoldAll, Action::NoteUnfoldAll]
                .into_iter()
                .chain(FOCUS_PANES)
                .chain([Action::NormalAlternate, Action::NormalFold, Action::NormalUnfold, Action::NormalFoldAll, Action::NormalUnfoldAll, Action::NormalPaneLeft, Action::NormalPaneRight, Action::NormalPaneNext, Action::NormalPanePrev])
                .chain([Action::TreeIntoFolder, Action::TreeOutOfFolder, Action::TreeInsertLink, Action::BoardCardNextLane, Action::BoardCardPrevLane, Action::MAIL_PANE_OUT, Action::MAIL_PANE_IN])
                .collect();
        for (os, mac) in [(Os::Linux, false), (Os::Windows, false), (Os::Mac, true)] {
            let k = if matches!(os, Os::Windows) { Keymap::for_windows() } else { Keymap::for_os(mac) };
            for a in &new_actions {
                for bind in k.bindings(*a) {
                    assert_eq!(os_reserved(os, a.def().scope, bind.0[0]), None, "{os:?}: {} of {} is reserved", bind.display(), a.def().id);
                    // (the one shadowing, vim's Ctrl+6, is listed and no clash: KEY-052, KEY-076)
                    assert_eq!(k.check(*a, &bind), Ok(()), "{os:?}: {} of {}", bind.display(), a.def().id);
                }
            }
            // every Global default starts with Ctrl, Alt, is a function key or the Menu key (KEY-005)
            for d in defs().filter(|d| d.scope == Scope::Global) {
                for bind in k.bindings(d.action) {
                    let first = bind.0[0];
                    assert!(types_nothing(first), "{os:?}: {} of {}", bind.display(), d.id);
                }
            }
        }
        // Ctrl+Alt+P is the one new key on a list of KEY-019, and it has no default on Windows; Ctrl+Tab is no default on macOS
        assert_eq!(os_reserved(Os::Windows, Scope::Global, b("Ctrl+Alt+P").0[0]), Some("AltGr + character"));
        assert!(Keymap::for_windows().bindings(Action::FocusToggle).is_empty());
        assert_eq!(os_reserved(Os::Mac, Scope::Global, b("Ctrl+Tab").0[0]), Some("Switch app"));
        assert!(!defs().any(|d| Keymap::for_os(true).bindings(d.action).contains(&b("Ctrl+Tab"))));
    }

    /// The press of a key, the character it typed and its release.
    fn tap(key: Key, text: &str) -> [Event; 3] {
        let release = Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
        [key_event(key, Modifiers::NONE), Event::Text(text.to_string()), release]
    }

    /// One frame: what `poll_in` answered, and the texts that stayed in the frame.
    fn polled(k: &mut Keymap, scopes: &[Scope], events: Vec<Event>) -> (Option<Action>, Vec<String>) {
        let ctx = egui::Context::default();
        let (mut action, mut texts) = (None, Vec::new());
        let mut full = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
            action = ui.input_mut(|i| k.poll_in(i, scopes));
            texts = ui.input(|i| i.events.iter().filter_map(|e| if let Event::Text(t) = e { Some(t.clone()) } else { None }).collect());
        });
        full.textures_delta.clear();
        (action, texts)
    }

    /// The keys that the polls left for the next frame.
    fn waiting(k: &mut Keymap) -> Vec<Key> {
        let ctx = egui::Context::default();
        typed_ahead::keep(&ctx, k.take_rest());
        let mut keys = Vec::new();
        let mut full = ctx.run_ui(RawInput::default(), |ui| {
            typed_ahead::bring_back(ui.ctx());
            keys = ui.input(|i| i.events.iter().filter_map(|e| if let Event::Key { key, .. } = e { Some(*key) } else { None }).collect());
        });
        full.textures_delta.clear();
        keys
    }

    // spec: KEY-091
    // the break: in `poll_with` walk the bindings instead of the presses, or take the `self.wait(input, at);` of a finished binding out
    #[test]
    fn key_091_the_key_pressed_first_acts_and_the_others_wait() {
        let mail = [Scope::MAIL_VIEW];
        for (first, second, action) in [((Key::C, "c"), (Key::D, "d"), Action::MAIL_COMPOSE), ((Key::D, "d"), (Key::C, "c"), Action::MAIL_DELETE)] {
            let mut k = linux();
            let events = [tap(first.0, first.1), tap(second.0, second.1)].concat();
            assert_eq!(polled(&mut k, &mail, events), (Some(action), vec![]));
            assert_eq!(waiting(&mut k), [second.0]);
        }
        // a held key: its repeats in the frame are part of the press (egui marks a key pressed again without a release)
        let mut k = linux();
        let held = [key_event(Key::D, Modifiers::NONE), Event::Text("d".into()), key_event(Key::D, Modifiers::NONE), Event::Text("d".into())];
        let events = [held.to_vec(), tap(Key::C, "c").to_vec()].concat();
        assert_eq!(polled(&mut k, &mail, events), (Some(Action::MAIL_DELETE), vec![]));
        assert_eq!(waiting(&mut k), [Key::C]);
    }

    // spec: KEY-091
    // the break: in `poll_with` take the `if passed` block out
    #[test]
    fn key_091_a_binding_behind_a_key_of_nobody_waits_for_the_next_frame() {
        let mut k = linux();
        let events = [tap(Key::Q, "q"), tap(Key::D, "d")].concat();
        assert_eq!(polled(&mut k, &[Scope::MAIL_VIEW], events), (None, vec!["q".to_string()]));
        assert_eq!(waiting(&mut k), [Key::D]);
        // two readers of one frame: the second one finds its earlier key
        let mut k = linux();
        let ctx = egui::Context::default();
        let events = [vec![key_event(Key::O, Modifiers::COMMAND)], tap(Key::C, "c").to_vec()].concat();
        let mut full = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
            assert_eq!(ui.input_mut(|i| k.poll(i, Scope::MAIL_VIEW)), None);
            assert_eq!(ui.input_mut(|i| k.poll(i, Scope::Global)), Some(Action::QuickSwitcher));
        });
        full.textures_delta.clear();
        assert_eq!(waiting(&mut k), [Key::C]);
    }

    // spec: KEY-091, KEY-009
    // the break: in `poll_with` `return None` after a chord that only starts a sequence
    #[test]
    fn key_091_a_sequence_typed_in_one_frame_works_and_a_broken_one_starts_nothing() {
        let mut k = linux();
        k.set(Action::TreeToggleFolder, b("Space f f")).unwrap();
        let list = [Scope::FileList];
        let events = [tap(Key::Space, " "), tap(Key::F, "f"), tap(Key::F, "f"), tap(Key::J, "j")].concat();
        assert_eq!(polled(&mut k, &list, events), (Some(Action::TreeToggleFolder), vec![]));
        assert_eq!(waiting(&mut k), [Key::J]);
        // the key that breaks a sequence is no new start; a sequence behind it waits
        let events = [tap(Key::Space, " "), tap(Key::G, "g"), tap(Key::Space, " "), tap(Key::F, "f")].concat();
        assert_eq!(polled(&mut k, &list, events), (None, vec!["g".to_string()]));
        assert_eq!(waiting(&mut k), [Key::Space, Key::F]);
        assert_eq!(polled(&mut k, &list, tap(Key::F, "f").to_vec()).0, None, "the sequence is gone");
    }
}
