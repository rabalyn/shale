//! The registry of the sidebar items of sources (EXT-047): Calendar, Mail, Feeds and Chat each are an
//! entry under a key `<addon-id>/<name>` that says what the source adds to the window, and
//! [`SidebarSource`] is the handle the rest of the app passes around (`sidebar::Item::Source`).
//!
//! An entry holds the icon, the names, whether the icon may sit in a right menubar and start hidden,
//! where it comes in the default ribbon, which main view a click opens ([`SidebarSource::view`]),
//! when that view is the one shown ([`SidebarSource::shows`]) and which pane of the host draws its
//! body in a right sidebar ([`Pane`]). Drawing stays in the core (ADR-0056: Shale draws all UI), so
//! an entry names a host-drawn family; it has no drawing code.
//!
//! What stays a closed set, on purpose: the core items of `sidebar::Item` (Files, Search, Tags, the
//! graph, the core panels, ...), the core variants of `RightPanel`, `app::View`, `Modal` and `keys::Scope`,
//! [`Pane`] (the families the host can draw) and the `keys::Action`s with their stored names. What a
//! source adds to those is a registry of its own: `view_sources` (the main view and the state of its
//! tab), `open_sources` (the open actions), `modal_sources` (the dialogs), `panel_sources` (the panels of
//! the right sidebar) and `keys::sources` (the key scopes), all EXT-047, EXT-065 to EXT-067.
//!
//! The stored form of an item (the `[sidebars]` tables of the settings file) is the bare name of a
//! built-in source (`"mail"`, as before the registry) and the whole key for any other.

use crate::app::View;
use crate::layout::Icon;
use crate::registry::{Error, Key, Registry};
use std::sync::OnceLock;

/// A family of panes the host draws for a source in a right sidebar (LAY-031, LAY-033, LAY-034, CHAT-109).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    Mail,
    Calendar,
    Feeds,
    Chat,
}

/// What the sidebar knows about a source.
#[derive(Clone)]
pub struct SidebarSourceDesc {
    /// the key, `<addon-id>/<name>`
    pub key: Key,
    pub icon: Icon,
    /// the name in the context menu of the icon (LAY-013)
    pub name: &'static str,
    /// the tooltip of the icon
    pub tip: &'static str,
    /// may the icon be in a right menubar too (LAY-020)
    pub movable: bool,
    /// is the icon hidden until the source asks for it (CHAT-109)
    pub hidden_by_default: bool,
    /// the id of the item the icon follows in the default ribbon; an unknown one: after the last ribbon item
    pub after: &'static str,
    /// the main view a click on the icon opens
    pub view: fn() -> View,
    /// is this view the one of the source
    pub shows: fn(&View) -> bool,
    /// the pane of the host that draws the body in a right sidebar; none for a source that has no pane (it is not movable)
    pub pane: Option<Pane>,
}

/// Add a source to a registry; a key that is there or a name that is empty or there is refused.
pub fn register(reg: &mut Registry<SidebarSourceDesc>, src: SidebarSourceDesc) -> Result<(), Error> {
    if src.name.is_empty() {
        return Err(Error::Refused(format!("{} needs a name.", src.key)));
    }
    if let Some((k, _)) = reg.iter().find(|(_, o)| o.name == src.name) {
        return Err(Error::Refused(format!("{} has the name of {k}.", src.key)));
    }
    let key = src.key.clone();
    reg.register(key, src)?;
    Ok(())
}

/// The registry with the sources built into Shale (the order is the one of the constants of [`SidebarSource`]).
pub fn builtin() -> Registry<SidebarSourceDesc> {
    let core = |name| Key::core(name).expect("a built-in key is valid");
    let mut reg = Registry::new();
    let all = [
        SidebarSourceDesc {
            key: core("calendar"),
            icon: Icon::Calendar,
            name: "Calendar",
            tip: "Calendar",
            movable: true,
            hidden_by_default: false,
            after: "graph",
            view: || View::calendar(),
            shows: |v| *v == View::calendar(),
            pane: Some(Pane::Calendar),
        },
        SidebarSourceDesc {
            key: core("mail"),
            icon: Icon::Mail,
            name: "Mail",
            tip: "Mail (Ctrl+Shift+M)",
            movable: true,
            hidden_by_default: false,
            after: "calendar",
            view: || View::mail(),
            shows: |v| *v == View::mail(),
            pane: Some(Pane::Mail),
        },
        SidebarSourceDesc {
            key: core("social"),
            icon: Icon::Social,
            name: "Feeds",
            tip: "Feeds: read Mastodon and Bluesky and save posts to the vault",
            movable: true,
            hidden_by_default: false,
            after: "boards",
            view: || View::social(None),
            shows: |v| v.is_social(),
            pane: Some(Pane::Feeds),
        },
        SidebarSourceDesc {
            key: core("chat"),
            icon: Icon::Chat,
            name: "Chat",
            tip: "Chat: read your Matrix rooms",
            movable: true,
            hidden_by_default: true,
            after: "social",
            view: || View::chat(None),
            shows: |v| v.is_chat(),
            pane: Some(Pane::Chat),
        },
        SidebarSourceDesc {
            key: core("forge"),
            icon: Icon::Forge,
            name: "Forges",
            tip: "Forges: browse the issues, pull requests, commits and CI runs of your GitHub, Gitea, Forgejo and GitLab accounts",
            // (the view is a main panel tree and list; it has no pane for a right sidebar, FRG-302)
            movable: false,
            hidden_by_default: true,
            after: "chat",
            view: || View::forge(None),
            shows: |v| v.is_forge(),
            pane: None,
        },
    ];
    for src in all {
        register(&mut reg, src).expect("the built-in sources do not clash");
    }
    reg
}

/// The registered sources: the built-in ones.
pub fn sources() -> &'static Registry<SidebarSourceDesc> {
    static SOURCES: OnceLock<Registry<SidebarSourceDesc>> = OnceLock::new();
    SOURCES.get_or_init(builtin)
}

/// The text that is stored for a key: its name when it is built in, the whole key otherwise.
pub fn stored_id(key: &Key) -> &str {
    if key.is_core() {
        key.name()
    } else {
        key.as_str()
    }
}

/// A registered source with a sidebar item.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SidebarSource(u8);

impl std::fmt::Debug for SidebarSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SidebarSource({})", self.key())
    }
}

impl SidebarSource {
    // the built-in sources, in the order `builtin` registers them (checked by a test)
    #[cfg(test)]
    pub const CALENDAR: SidebarSource = SidebarSource(0);
    #[cfg(test)]
    pub const MAIL: SidebarSource = SidebarSource(1);
    /// the Mastodon and Bluesky feeds
    #[cfg(test)]
    pub const SOCIAL: SidebarSource = SidebarSource(2);
    /// the Matrix chat (CHAT-109)
    pub const CHAT: SidebarSource = SidebarSource(3);
    /// the forge accounts' issues, pull requests, commits and runs (FRG-132); there only while the forge add-on is in use in the vault (FRG-301)
    pub const FORGE: SidebarSource = SidebarSource(4);

    /// The source of a key.
    pub fn of_key(key: &Key) -> Option<SidebarSource> {
        sources().position(key).map(|i| SidebarSource(i as u8))
    }

    pub fn descriptor(self) -> &'static SidebarSourceDesc {
        sources().at(self.0 as usize).map(|(_, s)| s).expect("a SidebarSource is made from the registry, which only grows")
    }

    pub fn key(self) -> &'static Key {
        &self.descriptor().key
    }

    /// The main view a click on the icon opens.
    pub fn view(self) -> View {
        (self.descriptor().view)()
    }

    /// Is `view` the main view of this source.
    pub fn shows(self, view: Option<&View>) -> bool {
        view.is_some_and(|v| (self.descriptor().shows)(v))
    }

    /// The name stored in the settings: the bare name of a built-in source, the key of another.
    pub fn id(self) -> &'static str {
        stored_id(self.key())
    }

    /// The source a stored id names (a bare name is a built-in one).
    pub fn from_id(id: &str) -> Option<SidebarSource> {
        let key = if id.contains('/') { Key::parse(id).ok()? } else { Key::core(id).ok()? };
        SidebarSource::of_key(&key)
    }
}
