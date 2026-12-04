//! The registry of notification sources (EXT-044): each source is an entry under a key
//! `<addon-id>/<name>` with what the bus needs to know about it, and [`Source`] is the handle the
//! rest of the app passes around. The built-in six are registered by [`builtin`]; no `match` lists
//! them, so a source of an extension registers itself without editing an enum.
//!
//! The stored form of a [`Source`] (the list of recent notifications is a file) is the bare name for
//! a built-in source (`"tasks"`, as before the registry) and the whole key for any other.

use super::{feeds, Incoming, NotifyConfig, NotifySounds, Place, SourcePolicy, SourceSound, Target};
use crate::registry::{Error, Key, Live, Registry};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// What the bus knows about a source.
#[derive(Clone)]
pub struct NotifySource {
    /// the key, `<addon-id>/<name>`
    pub key: Key,
    /// The name shown to the person.
    pub label: &'static str,
    /// What a bundle of this source's items is called: "5 <plural> in <place>".
    pub plural: &'static str,
    /// The source's policy in the settings.
    pub policy: fn(&NotifyConfig) -> SourcePolicy,
    /// The source's sound in the settings; none: it has no sound (the timer, NOTIF-125).
    pub sound: Option<fn(&NotifySounds) -> &SourceSound>,
    /// What a click on a bundle of this source's items in a place opens.
    pub bundle_target: fn(&Place, &[Incoming]) -> Target,
}

/// What a source must be by itself and next to the others: a label and a plural, and a label that is not another's.
fn fits(others: &[(&Key, &NotifySource)], src: &NotifySource) -> Result<(), Error> {
    if src.label.is_empty() || src.plural.is_empty() {
        return Err(Error::Refused(format!("{} needs a label and a plural.", src.key)));
    }
    if let Some((k, _)) = others.iter().find(|(_, o)| o.label == src.label) {
        return Err(Error::Refused(format!("{} has the label of {k}.", src.key)));
    }
    Ok(())
}

/// Add a source to a registry; a key that is there or a label that is empty or there is refused.
pub fn register(reg: &mut Registry<NotifySource>, src: NotifySource) -> Result<(), Error> {
    fits(&reg.iter().collect::<Vec<_>>(), &src)?;
    let key = src.key.clone();
    reg.register(key, src)?;
    Ok(())
}

/// Register the source of an add-on while the app runs (EXT-091): the same checks against the sources that are registered
/// now. The [`Source`] it returns is the place the source has for good, even after [`unregister_live`].
pub fn register_live(src: NotifySource) -> Result<Source, Error> {
    let key = src.key.clone();
    let probe = src.clone();
    // (a source that comes back with the same labels is the entry it had: nothing leaks)
    sources().register(key, src, |active| fits(active, &probe), |a, b| (a.label, a.plural) == (b.label, b.plural)).map(|i| Source(i as u16))
}

/// Take the source of `key` out of the list (its add-on was switched off or removed, EXT-091). Its policy in the settings
/// (`notifications.extensions`) and the entries of the recent list that name it are kept (EXT-050, EXT-063).
pub fn unregister_live(key: &Key) -> bool {
    sources().unregister(key)
}

fn bundle_mail(_: &Place, items: &[Incoming]) -> Target {
    match items.first().map(|i| &i.target) {
        Some(Target::Mail { account, folder, .. } | Target::MailFolder { account, folder }) => Target::MailFolder { account: account.clone(), folder: folder.clone() },
        _ => Target::Tasks,
    }
}

fn bundle_chat(_: &Place, items: &[Incoming]) -> Target {
    match items.first().map(|i| &i.target) {
        Some(Target::Chat { account, room, .. }) => Target::Chat { account: account.clone(), room: room.clone(), event: None, thread: None },
        _ => Target::Tasks,
    }
}

/// The registry with the sources built into Shale, in the order of the Settings tab.
pub fn builtin() -> Registry<NotifySource> {
    let core = |name| Key::core(name).expect("a built-in key is valid");
    let mut reg = Registry::new();
    let all = [
        NotifySource { key: core("tasks"), label: "Tasks due", plural: "tasks due", policy: |c| c.tasks, sound: Some(|s| &s.tasks), bundle_target: |_, _| Target::Tasks },
        NotifySource { key: core("calendar"), label: "Calendar reminders", plural: "reminders", policy: |c| c.calendar, sound: Some(|s| &s.calendar), bundle_target: |_, _| Target::Calendar },
        NotifySource { key: core("feeds"), label: "Feeds", plural: "new posts", policy: |c| c.feeds, sound: Some(|s| &s.feeds), bundle_target: |_, items| feeds::bundle_target(&items[0].target) },
        NotifySource { key: core("mail"), label: "New mail", plural: "new mails", policy: |c| c.mail, sound: Some(|s| &s.mail), bundle_target: bundle_mail },
        NotifySource { key: core("chat"), label: "Chat messages", plural: "new messages", policy: |c| c.chat, sound: Some(|s| &s.chat), bundle_target: bundle_chat },
        NotifySource { key: core("timer"), label: "Focus timer", plural: "phase ends", policy: |c| c.timer, sound: None, bundle_target: |_, _| Target::Timer },
    ];
    for src in all {
        register(&mut reg, src).expect("the built-in sources do not clash");
    }
    reg
}

/// The registered sources: the built-in ones first, in the order of the Settings tab, then the ones of add-ons that are
/// registered while the app runs (EXT-091).
pub fn sources() -> &'static Live<NotifySource> {
    crate::registry::live::live_static!(NotifySource, builtin)
}

/// A registered source of notifications.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Source(u16);

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Source({})", self.key())
    }
}

impl Source {
    // the built-in sources, in the order `builtin` registers them (checked by a test)
    pub const TASKS: Source = Source(0);
    pub const CALENDAR: Source = Source(1);
    pub const FEEDS: Source = Source(2);
    pub const MAIL: Source = Source(3);
    /// a new message of a Matrix room (CHAT-176)
    pub const CHAT: Source = Source(4);
    /// the end of a phase of the focus timer (FOCUS-016)
    pub const TIMER: Source = Source(5);

    /// Every registered source, in the order of the Settings tab.
    pub fn all() -> impl Iterator<Item = Source> + Clone {
        sources().active().into_iter().map(|i| Source(i as u16))
    }

    /// The source of a key; none for a source that is not registered (an add-on that is not running or not installed).
    pub fn of_key(key: &Key) -> Option<Source> {
        sources().position(key).map(|i| Source(i as u16))
    }

    pub fn descriptor(self) -> &'static NotifySource {
        sources().at(self.0 as usize).map(|(_, s)| s).expect("a Source is made from the registry, whose places stay")
    }

    pub fn key(self) -> &'static Key {
        &self.descriptor().key
    }

    /// The name shown to the person.
    pub fn label(self) -> &'static str {
        self.descriptor().label
    }

    /// What a bundle of this source's items is called: "5 <plural> in <place>".
    pub(super) fn plural(self) -> &'static str {
        self.descriptor().plural
    }

    /// What a click on a bundle of this source's items in `place` opens.
    pub(super) fn bundle_target(self, place: &Place, items: &[Incoming]) -> Target {
        (self.descriptor().bundle_target)(place, items)
    }

    /// The source's policy in the settings.
    pub fn policy(self, cfg: &NotifyConfig) -> SourcePolicy {
        let d = self.descriptor();
        if d.key.is_core() {
            (d.policy)(cfg)
        } else {
            // a source of an extension has no field of `NotifyConfig`: its entry of `extensions` (EXT-063)
            cfg.extension_policy(&d.key)
        }
    }

    /// The sound setting of the source; the timer has none (NOTIF-125).
    pub fn sound(self, sounds: &NotifySounds) -> Option<&SourceSound> {
        self.descriptor().sound.map(|f| f(sounds))
    }

    /// The text that is stored: the name of a built-in source, the key of another.
    fn stored(self) -> &'static str {
        let key = self.key();
        if key.is_core() {
            key.name()
        } else {
            key.as_str()
        }
    }

    /// The source a stored text names (a bare name is a built-in one).
    fn from_stored(text: &str) -> Option<Source> {
        let key = if text.contains('/') { Key::parse(text).ok()? } else { Key::core(text).ok()? };
        Source::of_key(&key)
    }
}

impl Serialize for Source {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.stored())
    }
}

impl<'de> Deserialize<'de> for Source {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Source, D::Error> {
        let text = String::deserialize(d)?;
        Source::from_stored(&text).ok_or_else(|| serde::de::Error::custom(format!("unknown notification source `{text}`")))
    }
}
