//! The one list of what a person can put into a note (EDIT-328): the name, what is typed for the same thing, and the
//! action whose key does it. The toolbar, its menus, its tooltips and the right-click menu are made from it, so they cannot
//! say different things. Keys come from the bindings and the prefixes of link sources from the registry, both as they are now.

use crate::callout::Kind;
use crate::format::{callout_word, Cmd};
use crate::i18n::{tr, tr_args};
use crate::keys::Action;
use crate::markdown::Align;

pub mod lists;
pub mod row;

use row::Picture;

/// The commands of the toolbar that have a definable key (KEY-015).
pub const BUTTON_KEYS: [(Action, Cmd); 19] = [
    (Action::NoteBold, Cmd::Bold),
    (Action::NoteItalic, Cmd::Italic),
    (Action::NoteStrike, Cmd::Strike),
    (Action::NoteHighlight, Cmd::Highlight),
    (Action::NoteCode, Cmd::Code),
    (Action::NoteBullet, Cmd::Bullet),
    (Action::NoteNumbered, Cmd::Numbered),
    (Action::NoteTask, Cmd::Task),
    (Action::NoteQuote, Cmd::Quote),
    (Action::NoteCodeBlock, Cmd::CodeBlock),
    (Action::NoteRule, Cmd::Rule),
    (Action::NotePageBreak, Cmd::PageBreak),
    (Action::NoteTable, Cmd::Table),
    (Action::NoteWikiLink, Cmd::WikiLink),
    (Action::NoteWebLink, Cmd::WebLink),
    (Action::NoteEmbed, Cmd::Embed),
    (Action::NoteCarousel, Cmd::Carousel),
    (Action::NoteAttendees, Cmd::Attendees),
    (Action::NoteClear, Cmd::Clear),
];

/// The command a key of the note view runs, for the buttons that run one.
pub fn cmd_of(a: Action) -> Option<Cmd> {
    BUTTON_KEYS.iter().find(|(k, _)| *k == a).map(|(_, c)| *c)
}

/// The action whose key does `cmd`.
fn action_of(cmd: Cmd) -> Option<Action> {
    BUTTON_KEYS.iter().find(|(_, c)| *c == cmd).map(|(a, _)| *a)
}

/// What an entry does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// a command of `format`
    Cmd(Cmd),
    /// the formula builder
    Formula,
    /// the list of templates
    Template,
    /// a contact group, its link or its people, asked as the command does (EDIT-484)
    Group,
    /// the search list of notes, or of people, at the place (EDIT-330)
    LinkNote,
    LinkPerson,
    /// the search list of the link source of this owner (EXT-444)
    Source(String),
    /// something to insert from the link source of this owner: its list with Download chosen (EXT-445)
    Insert(String),
}

/// One entry of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    /// what a person types for the same thing; empty for what nobody types by hand
    pub syntax: String,
    pub action: Option<Action>,
    pub what: What,
    /// the icon of a link source, by the name the registry has for it; empty for every other entry
    pub icon: String,
    /// the picture of an entry that is no link source: a callout's icon, a colour
    mark: Option<Picture>,
    /// what the row is called where its tooltip would say more than its name
    said: Option<String>,
}

/// The keys bound now, of the actions that have one.
pub type Keys = [(Action, String)];

/// The actions an entry can have, to look their keys up.
pub fn actions() -> impl Iterator<Item = Action> {
    BUTTON_KEYS
        .iter()
        .map(|(a, _)| *a)
        .chain([
            Action::NoteHighlightColour,
            Action::NoteHighlightPalette,
            Action::NoteFontColour,
            Action::NoteFontPalette,
            Action::NoteHeading,
            Action::NoteCallout,
            Action::NoteTurnIntoNote,
            Action::NoteChangeType,
            Action::NoteGroup,
            Action::NoteInsertMenu,
            Action::NoteLinkMenu,
        ])
        .chain([Action::NoteMarkers, Action::NotePart, Action::NoteCaptions])
        .chain([Action::NoteFormula, Action::NoteCite, Action::NoteReference, Action::NoteLabel, Action::NoteCopyCode, Action::LinkDownload])
}

/// The key of `action` as it is written in the last column; empty when none is bound.
pub fn key_of(keys: &Keys, action: Option<Action>) -> String {
    action.and_then(|a| keys.iter().find(|(k, _)| *k == a)).map(|(_, h)| h.clone()).unwrap_or_default()
}

impl Item {
    fn new(name: String, syntax: impl Into<String>, action: Option<Action>, what: What) -> Item {
        Item { name, syntax: syntax.into(), action, what, icon: String::new(), mark: None, said: None }
    }

    /// An entry that is its name only: the line that opens a list, or one of the thesis bar's.
    pub fn plain(name: String, cmd: Cmd) -> Item {
        let said = Some(name.clone());
        Item { said, ..Item::new(name, "", None, What::Cmd(cmd)) }
    }

    /// An entry that is no command of `format`: what it does is its caller's to say.
    pub fn with_key(name: String, syntax: &str, action: Action) -> Item {
        Item::new(name, syntax, Some(action), What::Formula)
    }

    /// What is drawn in front of the name.
    pub fn picture(&self) -> Option<Picture> {
        self.mark.clone().or_else(|| (!self.icon.is_empty()).then(|| Picture::Named(self.icon.clone())))
    }

    /// What a row of a menu is called: what it says of itself, or the tooltip of a button for it.
    pub fn label(&self, keys: &Keys) -> String {
        self.said.clone().unwrap_or_else(|| self.tooltip(keys))
    }

    /// The tooltip of a button for the entry: its name, what is typed and the key, each when there is one.
    pub fn tooltip(&self, keys: &Keys) -> String {
        let mut tip = self.name.clone();
        if !self.syntax.is_empty() {
            tip = format!("{tip}: {}", self.syntax.trim_end());
        }
        let key = key_of(keys, self.action);
        if !key.is_empty() {
            tip = format!("{tip} ({key})");
        }
        tip
    }
}

/// The entry of a command of the toolbar.
pub fn of(cmd: Cmd) -> Item {
    let (name, syntax): (String, String) = match cmd {
        Cmd::Bold => (tr("menu-bold"), "**text**".into()),
        Cmd::Italic => (tr("menu-italic"), "*text*".into()),
        Cmd::Strike => (tr("menu-strike"), "~~text~~".into()),
        Cmd::Highlight => (tr("menu-highlight"), "==text==".into()),
        Cmd::Code => (tr("menu-inline-code"), "`code`".into()),
        Cmd::Heading(0) => (tr("menu-heading-normal"), String::new()),
        Cmd::Heading(n) => (tr_args("menu-heading-level", &[("level", &n.to_string())]), format!("{} ", "#".repeat(n.into()))),
        Cmd::Bullet => (tr("menu-bullet-list"), "- ".into()),
        Cmd::Numbered => (tr("menu-numbered-list"), "1. ".into()),
        Cmd::Task => (tr("menu-task-list"), "- [ ] ".into()),
        Cmd::Quote => (tr("menu-quote"), "> ".into()),
        Cmd::CodeBlock => (tr("menu-code-block"), "```".into()),
        Cmd::Rule => (tr("menu-rule"), "---".into()),
        Cmd::PageBreak => (tr("menu-page-break"), String::new()),
        Cmd::Align(Align::Left) => (tr("menu-align-left"), String::new()),
        Cmd::Align(Align::Center) => (tr("menu-align-center"), "<div align=\"center\">".into()),
        Cmd::Align(_) => (tr("menu-align-right"), "<div align=\"right\">".into()),
        Cmd::WikiLink => (tr("menu-note-link"), "[[".into()),
        Cmd::WebLink => (tr("menu-web-link"), "[text](url)".into()),
        Cmd::Embed => (tr("menu-file"), "[!".into()),
        Cmd::Table => (tr("menu-table"), "| --- |".into()),
        Cmd::Carousel => (tr("menu-carousel"), "> [!carousel]".into()),
        Cmd::Attendees => (tr("menu-attendees"), format!("> [!{}]", crate::callout::attendees::write_word())),
        Cmd::Callout(kind) => (kind.ui_label().to_string(), format!("> [!{}]", callout_word(kind))),
        Cmd::HighlightColour(Some(c)) => (crate::colour_tags::hex(c), String::new()),
        Cmd::FontColour(Some(c)) => (crate::colour_tags::hex(c), String::new()),
        Cmd::HighlightColour(None) => (tr("menu-no-highlight"), String::new()),
        Cmd::FontColour(None) => (tr("menu-default-colour"), String::new()),
        Cmd::Clear => (tr("menu-clear"), String::new()),
    };
    let (mark, said) = match cmd {
        Cmd::Callout(kind) => (Some(Picture::Callout(kind)), Some(format!("{}: {name}", tr("menu-callout")))),
        Cmd::HighlightColour(c) | Cmd::FontColour(c) => (c.map(Picture::Swatch), Some(name.clone())),
        Cmd::Heading(_) => (None, Some(name.clone())),
        _ => (None, None),
    };
    Item { mark, said, ..Item::new(name, syntax, action_of(cmd), What::Cmd(cmd)) }
}

/// The heading of the list of headings, of callouts and of the two colours.
pub fn headings() -> Item {
    Item::new(tr("menu-heading"), "# ", Some(Action::NoteHeading), What::Cmd(Cmd::Heading(1)))
}

pub fn callouts() -> Item {
    Item::new(tr("menu-callout"), "> [!", Some(Action::NoteCallout), What::Cmd(Cmd::Callout(Kind::Note)))
}

pub fn formula() -> Item {
    Item::new(tr("menu-formula"), "$$", Some(Action::NoteFormula), What::Formula)
}

pub fn template() -> Item {
    Item::new(tr("menu-template"), "", None, What::Template)
}

pub fn group() -> Item {
    Item::new(tr("menu-group"), "", Some(Action::NoteGroup), What::Group)
}

/// The first part of the link list: a note, a person, a web address (EDIT-330).
pub fn links() -> Vec<Item> {
    let note = Item { name: tr("menu-link-note"), what: What::LinkNote, ..of(Cmd::WikiLink) };
    let person = Item::new(tr("menu-link-person"), "[[p ", None, What::LinkPerson);
    vec![note, person, of(Cmd::WebLink)]
}

/// The second part of the link list: every link source in use, in the order the registry has them, with the prefix it has now.
pub fn sources() -> Vec<Item> {
    crate::link_prefix::entries()
        .into_iter()
        .map(|e| {
            let syntax = typed(e.prefix.as_deref());
            Item { icon: e.icon.to_string(), ..Item::new(e.name.clone(), syntax, None, What::Source(e.owner.clone())) }
        })
        .collect()
}

/// What is typed to open the list of a source with this prefix; nothing for one without.
fn typed(prefix: Option<&str>) -> String {
    prefix.map_or_else(String::new, |p| format!("[[{p} "))
}

/// The entries of the insert list in their order (EDIT-331); the callouts are a list of their own. Behind them stands what the
/// link sources in use can insert (EXT-445): the typed way to it is the prefix and then the key that switches to Download.
pub fn inserts() -> Vec<Item> {
    let mut list = vec![of(Cmd::Embed), of(Cmd::Carousel), of(Cmd::Attendees), group(), of(Cmd::Table), callouts(), of(Cmd::CodeBlock), formula(), of(Cmd::Rule), of(Cmd::PageBreak), template()];
    list.extend(crate::link_prefix::entries().into_iter().filter_map(|e| {
        let insert = e.insert?;
        let item = Item::new(insert.label, typed(e.prefix.as_deref()), Some(Action::LinkDownload), What::Insert(e.owner));
        Some(Item { icon: insert.icon, ..item })
    }));
    list
}

#[cfg(test)]
mod tests;
