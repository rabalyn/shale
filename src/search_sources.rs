//! Which sources the search over everything looks at (NAV-050…NAV-056, #478): notes, mail, posts
//! and chat. The pieces both views of the search (the `Space f g` picker and the sidebar) share:
//!
//! - [`SearchSource`] and [`sources`]: the registry of the sources (EXT-044), each under a key
//!   `<addon-id>/<name>`, with its label, prefix letter and how it searches; [`register`] adds one
//!   and the built-in four are registered by [`builtin`]. No `match` lists the sources.
//! - [`Kind`] and [`Selection`]: a registered source and a non-empty set of them;
//! - [`Prefixes`]: the letters of `f:`, `m:`, `s:`, `c:` and `fm:` at the start of a query, parsed in
//!   the engine (`search_all::Query`) and set in Settings → Search ([`SearchConfig`]);
//! - [`Filter`]: the solo of the count buttons, which is not saved;
//! - [`SearchConfig`]: the letters and the default selection, which are (global settings);
//! - [`bar`]: the row of count buttons in the header of both views.

use crate::picker::Hit;
use crate::registry::{Error, Key, Live, Registry};
use crate::search_all::query::{Cache, QueryError};
use crate::search_all::{Query, Stores, CHAT, MAIL, NOTES, POSTS};
use eframe::egui::{self, RichText, Ui};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};

/// Slices that live for the whole run, one copy of each distinct value: what lets [`Selection`] and
/// [`Prefixes`] hold one entry per registered source, however many there are, and still be `Copy`
/// (EXT-050). The set of values is small: a selection or the letters change by a click or an edit in
/// the settings, never per frame, and an equal value is found again instead of being added.
struct Interner<T: 'static>(OnceLock<Mutex<HashSet<&'static [T]>>>);

impl<T: 'static + Copy + Eq + std::hash::Hash> Interner<T> {
    const fn new() -> Self {
        Interner(OnceLock::new())
    }

    fn get(&self, values: Vec<T>) -> &'static [T] {
        let mut set = self.0.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        match set.get(values.as_slice()) {
            Some(known) => known,
            None => {
                let leaked: &'static [T] = Box::leak(values.into_boxed_slice());
                set.insert(leaked);
                leaked
            }
        }
    }
}

static WORDS: Interner<u64> = Interner::new();
static LETTERS: Interner<char> = Interner::new();

/// When a source has a button: the stores a source reads are not always there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gate {
    Always,
    /// only while the mail store is open
    Mail,
    /// only with a chat account
    Chat,
}

/// How a source is searched.
#[derive(Clone, Copy)]
pub enum Searches {
    /// the notes of the vault, with the whole query language
    Notes,
    /// a source of text with a few fields: the query goes to it as text when it has no other term
    /// than these `fields` (QUERY-006); `run` gives none while its store is closed
    Text { fields: &'static [(&'static str, &'static str)], run: fn(&Stores, &Query) -> Option<Vec<Hit>> },
    /// the items of an add-on (EXT-021), found in the index the host keeps for it: the query goes to it as plain text
    /// (an add-on has no field words), whether or not its helper runs
    Addon(&'static dyn AddonSearch),
}

/// Which notes of the vault belong to a layout-note add-on (EXT-282): what its search reads besides the index, as the search of notes does.
pub trait NoteFilter: Send + Sync {
    /// Whether no folder is known: nothing is searched then.
    fn is_empty(&self) -> bool;
    /// Whether the note `rel` with this `text` is a note of the add-on.
    fn admits(&self, rel: &std::path::Path, text: &str) -> bool;
}

/// What searches the index of one add-on (EXT-021, EXT-091). It runs on the worker of the search.
pub trait AddonSearch: Send + Sync {
    /// At most `limit` hits for `text`, best first; none while the index holds nothing for it.
    fn run(&self, text: &str, limit: usize) -> Vec<Hit>;

    /// [`AddonSearch::run`] when the caller says whether the person chose this source alone (its prefix, or the list narrowed to it): an add-on that asks a server
    /// for what is typed does so only then (FRG-202), since what a person looks for in their own notes is not for a server. The default does not use it.
    fn run_chosen(&self, text: &str, limit: usize, chosen: bool) -> Vec<Hit> {
        let _ = chosen;
        self.run(text, limit)
    }

    /// The notes of the add-on, when it is a layout-note add-on that sends no `changes` (EXT-282): the search also reads the notes that
    /// this admits, as the normal search of notes does. None for an add-on that has an index only.
    fn notes(&self) -> Option<std::sync::Arc<dyn NoteFilter>> {
        None
    }
}

/// How many times the hits of an add-on changed for a text that may have been searched already (its snapshot, or its server search that fills in below its local hits, FRG-202).
static LATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// An add-on's hits changed for a text that may have been searched already (its local snapshot was made again or taken away, or its server search answered late): the lists
/// are made again for the text they show (the state of the data they read moved, [`late_hits`]).
pub fn late_hits_arrived() {
    LATE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The number of times [`late_hits_arrived`] was called: part of the state a list of hits is made for.
pub fn late_hits() -> u64 {
    LATE.load(std::sync::atomic::Ordering::Relaxed)
}

/// How many drawn texts are remembered: more than the views one window draws in a frame.
const MAX_DRAWN: usize = 8;

/// What the views of the search over everything that were drawn say a source is asked for: see [`search_drawn`].
#[derive(Default)]
struct Drawn {
    /// the add-on source and the text that the last view drawn in this frame with one asks for
    current: Option<(Key, String)>,
    /// what was drawn since the window last took it
    seen: Vec<(Key, String)>,
    /// what was drawn before that
    known: Vec<(Key, String)>,
}

impl Drawn {
    /// A view draws `chosen`. Whether it is new: not drawn since the last take nor before it.
    fn note(&mut self, chosen: (Key, String)) -> bool {
        let new = !self.known.contains(&chosen) && !self.seen.contains(&chosen);
        if !self.seen.contains(&chosen) {
            // (nobody takes them while the add-on that does is off: the oldest goes, so the text that is drawn stays among them and wakes the window once only)
            if self.seen.len() >= MAX_DRAWN {
                self.seen.remove(0);
            }
            self.seen.push(chosen.clone());
        }
        self.current = Some(chosen);
        new
    }
}

fn drawn() -> std::sync::MutexGuard<'static, Drawn> {
    static DRAWN: Mutex<Drawn> = Mutex::new(Drawn { current: None, seen: Vec::new(), known: Vec::new() });
    DRAWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// A view of the search over everything (the picker, the sidebar's search) is drawn now; `chosen` is the one add-on source it lists alone and the text it gives that source
/// (`search_all::chosen_addon`), none when it lists something else or nothing. An add-on that asks a server for what is typed asks it for this and for nothing else: running a
/// search, for whatever list, never says what is asked (FRG-202). The last view drawn in a frame that has a `chosen` wins. A text that was not drawn the frame before wakes the
/// window once: the tick of this frame has run already.
pub fn search_drawn(chosen: Option<(Key, String)>) {
    let Some(chosen) = chosen else { return };
    if drawn().note(chosen) {
        crate::jobs::wake_window();
    }
}

/// What the views drawn since the last call chose, once (the window calls it in every frame of an add-on that is on): none means no view that lists one add-on source alone is open.
pub fn take_search_drawn() -> Option<(Key, String)> {
    let mut d = drawn();
    d.known = std::mem::take(&mut d.seen);
    d.current.take()
}

/// The prefix of a source that has none: no letter starts a query for it (an add-on's manifest names a letter or
/// does not, EXT-091).
pub const NO_PREFIX: char = ' ';

/// How the letter of a source's prefix is kept in the settings file.
#[derive(Clone, Copy)]
pub struct PrefixSetting {
    pub get: fn(&SearchConfig) -> &str,
    pub set: fn(&mut SearchConfig, String),
}

/// What a source of the search is: its place in the registry is its order in the lists.
#[derive(Clone)]
pub struct SearchSource {
    /// the key, `<addon-id>/<name>`
    pub key: Key,
    /// The name of the group of this source's hits (and of its button).
    pub group: &'static str,
    /// The word the settings file uses for it in `sources` (an add-on's source: its key).
    pub word: &'static str,
    /// The letter of its prefix when the person has set none; [`NO_PREFIX`]: it has none.
    pub prefix: char,
    /// the setting of the letter; none: the default letter is the one
    pub prefix_setting: Option<PrefixSetting>,
    pub gate: Gate,
    pub how: Searches,
}

/// What a source must be by itself: a name, a settings word, a letter (or none) as its prefix. The letter is made lower case.
fn normalized(src: SearchSource) -> Result<SearchSource, Error> {
    let prefix = src.prefix.to_lowercase().next().unwrap_or(src.prefix);
    if (prefix != NO_PREFIX && !prefix.is_alphabetic()) || src.group.is_empty() || src.word.is_empty() {
        return Err(Error::Refused(format!("{} needs a name, a settings word and a letter as its prefix.", src.key)));
    }
    Ok(SearchSource { prefix, ..src })
}

/// What a source must be next to the others: its prefix letter, name and settings word are not theirs (so `x:` can
/// never name two sources).
fn fits(others: &[(&Key, &SearchSource)], src: &SearchSource) -> Result<(), Error> {
    if src.prefix != NO_PREFIX {
        if let Some((k, _)) = others.iter().find(|(_, o)| o.prefix == src.prefix) {
            return Err(Error::Refused(format!("{} cannot use “{}” as its prefix: {k} has it.", src.key, src.prefix)));
        }
    }
    if let Some((k, _)) = others.iter().find(|(_, o)| o.group == src.group || o.word == src.word) {
        return Err(Error::Refused(format!("{} has the name or settings word of {k}.", src.key)));
    }
    Ok(())
}

/// Add a source to a registry (there is no limit on how many, EXT-050). Refused: a key or a settings word that is
/// there, a group name that is empty or there, a prefix that is no letter (and not [`NO_PREFIX`]), or one that another
/// source has.
pub fn register(reg: &mut Registry<SearchSource>, src: SearchSource) -> Result<(), Error> {
    let src = normalized(src)?;
    fits(&reg.iter().collect::<Vec<_>>(), &src)?;
    let key = src.key.clone();
    reg.register(key, src)?;
    Ok(())
}

/// Register a source of an add-on while the app runs (EXT-091): the same checks against the sources that are registered now.
/// The [`Kind`] it returns is the place the source has for good, even after [`unregister_live`].
pub fn register_live(src: SearchSource) -> Result<Kind, Error> {
    let src = normalized(src)?;
    let key = src.key.clone();
    let probe = src.clone();
    // (a source that comes back with the same names, letter and index is the entry it had: nothing leaks)
    sources().register(key, src, |active| fits(active, &probe), same_source).map(|i| Kind(i as u16))
}

fn same_source(a: &SearchSource, b: &SearchSource) -> bool {
    let same_how = match (a.how, b.how) {
        (Searches::Notes, Searches::Notes) => true,
        (Searches::Addon(x), Searches::Addon(y)) => std::ptr::addr_eq(x, y),
        _ => false,
    };
    same_how && (a.group, a.word, a.prefix, a.gate, a.prefix_setting.is_none()) == (b.group, b.word, b.prefix, b.gate, b.prefix_setting.is_none())
}

/// Take the source of `key` out of the lists (its add-on was switched off or removed, EXT-091). What was stored for it (the
/// word in the settings' `sources`) is kept, see [`SearchConfig::set_selection`].
pub fn unregister_live(key: &Key) -> bool {
    sources().unregister(key)
}

/// The registry with the sources built into Shale: notes, mail, posts and chat, in this order.
pub fn builtin() -> Registry<SearchSource> {
    let core = |name| Key::core(name).expect("a built-in key is valid");
    let mut reg = Registry::new();
    let all = [
        SearchSource { key: core("notes"), group: NOTES, word: "notes", prefix: 'f', prefix_setting: Some(PrefixSetting { get: |c| c.prefix_notes.as_str(), set: |c, l| c.prefix_notes = l }), gate: Gate::Always, how: Searches::Notes },
        SearchSource {
            key: core("mail"),
            group: MAIL,
            word: "mail",
            prefix: 'm',
            prefix_setting: Some(PrefixSetting { get: |c| c.prefix_mail.as_str(), set: |c, l| c.prefix_mail = l }),
            gate: Gate::Mail,
            how: Searches::Text { fields: &crate::mail::db::FIELDS, run: crate::search_all::mail_run },
        },
        SearchSource {
            key: core("posts"),
            group: POSTS,
            word: "posts",
            prefix: 's',
            prefix_setting: Some(PrefixSetting { get: |c| c.prefix_posts.as_str(), set: |c, l| c.prefix_posts = l }),
            gate: Gate::Always,
            how: Searches::Text { fields: &crate::social::post_index::FIELDS, run: crate::search_all::posts_run },
        },
        SearchSource {
            key: core("chat"),
            group: CHAT,
            word: "chat",
            prefix: 'c',
            prefix_setting: Some(PrefixSetting { get: |c| c.prefix_chat.as_str(), set: |c, l| c.prefix_chat = l }),
            gate: Gate::Chat,
            how: Searches::Text { fields: &crate::chat::archive::search::FIELDS, run: crate::search_all::chat_run },
        },
    ];
    for src in all {
        register(&mut reg, src).expect("the built-in sources do not clash");
    }
    reg
}

/// The registered sources: the built-in ones first, in the order they are listed and counted, then the ones of add-ons
/// that are registered while the app runs (EXT-091).
pub fn sources() -> &'static Live<SearchSource> {
    crate::registry::live::live_static!(SearchSource, builtin)
}

/// A registered source of the search.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Kind(u16);

impl std::fmt::Debug for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Kind({})", self.key())
    }
}

impl Kind {
    // the built-in sources, in the order `builtin` registers them (checked by a test)
    pub const NOTES: Kind = Kind(0);
    pub const MAIL: Kind = Kind(1);
    pub const POSTS: Kind = Kind(2);
    pub const CHAT: Kind = Kind(3);

    /// The sources that are registered, in the order they are listed and counted.
    pub fn all() -> impl Iterator<Item = Kind> + Clone {
        sources().active().into_iter().map(|i| Kind(i as u16))
    }

    /// The source of a key; none for a source that is not registered.
    /// Built for tests only: the app asks a source for its key, never the other way.
    #[cfg(test)]
    pub fn of_key(key: &Key) -> Option<Kind> {
        sources().position(key).map(|i| Kind(i as u16))
    }

    pub fn source(self) -> &'static SearchSource {
        sources().at(self.index()).map(|(_, s)| s).expect("a Kind is made from the registry, whose places stay")
    }

    pub fn key(self) -> &'static Key {
        &self.source().key
    }

    /// The name of the group of this source's hits (and of its button).
    pub fn group(self) -> &'static str {
        self.source().group
    }

    /// The word the settings file uses.
    fn id(self) -> &'static str {
        self.source().word
    }

    /// The source a group of hits belongs to (none for the groups of other lists).
    pub fn of_group(group: &str) -> Option<Kind> {
        Kind::all().find(|k| k.group() == group)
    }

    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// A set of sources, as a bit for each registered source. It is never empty when it is made with
/// [`Selection::from_ids`] or [`Selection::toggled`]. The words are interned (see [`Interner`]) and
/// have no trailing zero word, so equal sets are equal values, and a lookup is one shift.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Selection(&'static [u64]);

impl Selection {
    /// The set of these words; a trailing zero word is left off, so that equal sets are one value.
    fn of_words(mut words: Vec<u64>) -> Selection {
        while words.last() == Some(&0) {
            words.pop();
        }
        Selection(WORDS.get(words))
    }

    /// The set of the sources at these positions.
    fn of_indexes(indexes: impl Iterator<Item = usize>) -> Selection {
        indexes.fold(Selection(&[]), |sel, i| sel.flipped(i, true))
    }

    /// This set with the bit of position `i` set (`on`) or cleared, whatever the set's width.
    fn flipped(self, i: usize, on: bool) -> Selection {
        let mut words = self.0.to_vec();
        if words.len() <= i / 64 {
            words.resize(i / 64 + 1, 0);
        }
        if on {
            words[i / 64] |= 1 << (i % 64);
        } else {
            words[i / 64] &= !(1 << (i % 64));
        }
        Selection::of_words(words)
    }

    fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    /// Every registered source.
    pub fn all() -> Selection {
        Selection::of_indexes(Kind::all().map(Kind::index))
    }

    pub fn only(kind: Kind) -> Selection {
        Selection::of_indexes(std::iter::once(kind.index()))
    }

    pub fn contains(self, kind: Kind) -> bool {
        self.0.get(kind.index() / 64).is_some_and(|w| w & (1 << (kind.index() % 64)) != 0)
    }

    fn with(self, kind: Kind) -> Selection {
        self.flipped(kind.index(), true)
    }

    /// The sources in the order of [`Kind::all`].
    pub fn kinds(self) -> impl Iterator<Item = Kind> {
        Kind::all().filter(move |k| self.contains(*k))
    }

    /// The selection with `kind` switched in or out; none when that would leave nothing (the
    /// last selected source cannot be switched off, NAV-053).
    pub fn toggled(self, kind: Kind) -> Option<Selection> {
        let toggled = self.flipped(kind.index(), !self.contains(kind));
        (!toggled.is_empty()).then_some(toggled)
    }

    /// [`Selection::toggled`], where the last selected source among `available` stays: a source
    /// without a button (mail while its store is closed, chat without an account) does not count,
    /// or the list could be left with sources that cannot be seen.
    pub fn toggled_among(self, kind: Kind, available: &[Kind]) -> Option<Selection> {
        self.toggled(kind).filter(|t| available.iter().any(|k| t.contains(*k)))
    }

    /// The selection a list of words of the settings file stands for; words that are not a source
    /// are left out, and a list with none is every source (NAV-054). A source of an add-on is in the selection
    /// unless the list names it with a minus (`-zammad/tickets`), so a source that was registered after the list was
    /// written is searched, and one the person switched off stays off (EXT-091).
    pub fn from_ids(ids: &[String]) -> Selection {
        let words: Vec<String> = ids.iter().map(|id| id.trim().to_lowercase()).collect();
        let wanted = |k: &Kind| if k.key().is_core() { words.iter().any(|w| w == k.id()) } else { !words.iter().any(|w| w.strip_prefix('-') == Some(k.id())) };
        let sel = Kind::all().filter(wanted).fold(Selection(&[]), Selection::with);
        if sel.is_empty() {
            Selection::all()
        } else {
            sel
        }
    }

    /// The words of the settings file: a built-in source by its word when it is selected, a source of an add-on by its word
    /// with a minus when it is not.
    fn ids(self) -> Vec<String> {
        Kind::all()
            .filter_map(|k| match (k.key().is_core(), self.contains(k)) {
                (true, true) => Some(k.id().to_string()),
                (false, false) => Some(format!("-{}", k.id())),
                _ => None,
            })
            .collect()
    }
}

/// The letters that start a query with the sources it is for: `f:` notes, `m:` mail, `s:` posts, `c:` chat
/// (NAV-050), one per registered source.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Prefixes {
    letters: &'static [char],
}

impl Default for Prefixes {
    fn default() -> Self {
        Prefixes::arranged(Kind::all().map(|k| (k, k.source().prefix)))
    }
}

/// A query cut into the sources its prefix names and the text to look for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Parsed<'a> {
    /// the sources of the prefix; none: the query has no prefix
    pub prefix: Option<Selection>,
    pub text: &'a str,
}

impl Prefixes {
    /// The prefixes of these letters, one per source in the order of [`Kind::all`].
    fn of(letters: Vec<char>) -> Prefixes {
        Prefixes { letters: LETTERS.get(letters) }
    }

    /// The prefixes of these letters, each at the place of its source (a space where no source is registered or it has no letter).
    fn arranged(letters: impl Iterator<Item = (Kind, char)>) -> Prefixes {
        let mut by_place: Vec<char> = Vec::new();
        for (kind, letter) in letters {
            if by_place.len() <= kind.index() {
                by_place.resize(kind.index() + 1, NO_PREFIX);
            }
            by_place[kind.index()] = letter;
        }
        Prefixes::of(by_place)
    }

    /// The letter of a source (a space for a source that was registered after these prefixes were made).
    pub fn letter(&self, kind: Kind) -> char {
        self.letters.get(kind.index()).copied().unwrap_or(' ')
    }

    /// These prefixes with another letter for one source (no check, see [`check_prefixes`]).
    #[cfg(test)]
    pub fn with_letter(self, kind: Kind, letter: char) -> Prefixes {
        let mut letters = self.letters.to_vec();
        letters.resize(letters.len().max(kind.index() + 1), ' ');
        letters[kind.index()] = letter;
        Prefixes::of(letters)
    }

    fn kind_of(&self, c: char) -> Option<Kind> {
        let c = c.to_lowercase().next().unwrap_or(c);
        if c == NO_PREFIX {
            return None;
        }
        Kind::all().find(|k| self.letter(*k) == c)
    }

    /// Cut a prefix off the start of `query` (NAV-050): the letters of the sources, each at most
    /// once, then a colon, and a space after the colon or not. A word before the colon that is
    /// made of anything else is no prefix: `from:ann` is text (a field of mail and posts).
    pub fn parse<'a>(&self, query: &'a str) -> Parsed<'a> {
        let none = Parsed { prefix: None, text: query };
        let Some((word, rest)) = query.trim_start().split_once(':') else { return none };
        let mut sel = Selection(&[]);
        for c in word.chars() {
            match self.kind_of(c) {
                Some(k) if !sel.contains(k) => sel = sel.with(k),
                _ => return none,
            }
        }
        if sel.is_empty() {
            return none;
        }
        Parsed { prefix: Some(sel), text: rest.trim_start() }
    }
}

/// The words that limit a term of a mail, post or chat search to a field (MAIL-012, SOC-031, CHAT-417).
fn field_words() -> impl Iterator<Item = &'static str> {
    Kind::all()
        .filter_map(|k| match k.source().how {
            Searches::Text { fields, .. } => Some(fields),
            Searches::Notes | Searches::Addon(_) => None,
        })
        .flat_map(|f| f.iter().map(|(w, _)| *w))
}

/// The prefixes the letters make (one per source, in the order of [`Kind::all`]), or why they
/// cannot be used (NAV-051): each is one letter, no two are the same, and no field word of mail,
/// posts or chat (`from`, `to`, `in`, …) can be spelled with them, because `fm:` is a prefix too
/// and must not be `from:` in disguise.
pub fn check_prefixes(letters: &[&str]) -> Result<Prefixes, String> {
    let kinds: Vec<Kind> = Kind::all().collect();
    if letters.len() != kinds.len() {
        return Err(format!("There are {} prefixes, not {}.", kinds.len(), letters.len()));
    }
    let mut chosen: Vec<(Kind, char)> = Vec::with_capacity(kinds.len());
    for (kind, s) in kinds.iter().zip(letters) {
        let source = kind.source();
        // a source with no letter and no setting (an add-on's that names none) has none whatever the list says
        if source.prefix == NO_PREFIX && source.prefix_setting.is_none() {
            chosen.push((*kind, NO_PREFIX));
            continue;
        }
        let mut it = s.trim().chars();
        match (it.next(), it.next()) {
            (Some(c), None) if c.is_alphabetic() => chosen.push((*kind, c.to_lowercase().next().unwrap_or(c))),
            _ => return Err(format!("The prefix for {} is one letter.", kind.id())),
        }
    }
    let p = Prefixes::arranged(chosen.into_iter());
    let lettered: Vec<Kind> = kinds.iter().copied().filter(|k| p.letter(*k) != NO_PREFIX).collect();
    for (i, a) in lettered.iter().enumerate() {
        if let Some(b) = lettered[i + 1..].iter().find(|b| p.letter(**b) == p.letter(*a)) {
            return Err(format!("“{}” is the prefix of {} and of {}.", p.letter(*a), a.id(), b.id()));
        }
    }
    let used: Vec<char> = lettered.iter().map(|k| p.letter(*k)).collect();
    for word in field_words() {
        let chars: Vec<char> = word.chars().collect();
        let spelled = chars.iter().all(|c| used.contains(c)) && chars.iter().enumerate().all(|(i, c)| !chars[..i].contains(c));
        if spelled {
            return Err(format!("“{word}:” is a field of the mail, post and chat search, and these letters would spell it."));
        }
    }
    Ok(p)
}

/// The settings of the search (CFG-067, a table `search` of the settings file).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct SearchConfig {
    /// The one letter of the prefix for notes (`f:`).
    pub prefix_notes: String,
    /// The one letter of the prefix for mail (`m:`).
    pub prefix_mail: String,
    /// The one letter of the prefix for posts (`s:`).
    pub prefix_posts: String,
    /// The one letter of the prefix for chat (`c:`); a file from before has the default.
    pub prefix_chat: String,
    /// The default selection: the sources a query without prefix looks in and lists, as words
    /// (`notes`, `mail`, `posts`, `chat`); empty or unknown reads as all.
    pub sources: Vec<String>,
    /// How a hit of a note is shown, as a word (`follow`, `raw`, `rendered`); an unknown word
    /// reads as `follow` (NAV-058, CFG-068).
    pub hit_display: String,
    /// The last choice of the Advanced switch of the filter form: the query as text instead of
    /// rows (QUERY-026). Set by the switch; a file from before has false.
    pub advanced: bool,
}

impl Default for SearchConfig {
    fn default() -> Self {
        SearchConfig { prefix_notes: "f".into(), prefix_mail: "m".into(), prefix_posts: "s".into(), prefix_chat: "c".into(), sources: Selection::all().ids(), hit_display: HitDisplay::Follow.id().into(), advanced: false }
    }
}

/// How the lines of notes that the search found are shown (NAV-058).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum HitDisplay {
    /// like the editor shows notes now ([`HitDisplay::rendered`])
    #[default]
    Follow,
    /// the markdown as it is written
    Raw,
    /// drawn as the editor draws a line away from its cursor
    Rendered,
}

impl HitDisplay {
    pub const ALL: [HitDisplay; 3] = [HitDisplay::Follow, HitDisplay::Raw, HitDisplay::Rendered];

    /// The word the settings file uses.
    pub fn id(self) -> &'static str {
        match self {
            HitDisplay::Follow => "follow",
            HitDisplay::Raw => "raw",
            HitDisplay::Rendered => "rendered",
        }
    }

    /// The name in Settings → Search.
    pub fn label(self) -> &'static str {
        match self {
            HitDisplay::Follow => "Follow the editor",
            HitDisplay::Raw => "Raw markdown",
            HitDisplay::Rendered => "Rendered",
        }
    }

    /// The setting for a word of the settings file (case ignored); an unknown one is the default.
    pub fn from_id(id: &str) -> HitDisplay {
        HitDisplay::ALL.into_iter().find(|d| d.id().eq_ignore_ascii_case(id.trim())).unwrap_or_default()
    }

    /// Is a line drawn rendered? `raw` and `rendered` say so; `follow` is the editor's: rendered
    /// when the Markdown preview is on (`live_preview`, EDIT-016) or the note in view is in the
    /// reading view (`reading`, Ctrl+E), raw otherwise (NAV-058).
    pub fn rendered(self, live_preview: bool, reading: bool) -> bool {
        match self {
            HitDisplay::Follow => live_preview || reading,
            HitDisplay::Raw => false,
            HitDisplay::Rendered => true,
        }
    }
}

impl SearchConfig {
    /// The prefixes; the default letters when the settings file holds letters that [`check_prefixes`] refuses.
    pub fn prefixes(&self) -> Prefixes {
        let letters = self.prefix_letters();
        check_prefixes(&letters.iter().map(String::as_str).collect::<Vec<_>>()).unwrap_or_default()
    }

    /// The letters as the settings file holds them, one per source in the order of [`Kind::all`]; a
    /// source with no setting has its default letter.
    pub fn prefix_letters(&self) -> Vec<String> {
        Kind::all().map(|k| k.source().prefix_setting.map_or_else(|| k.source().prefix.to_string(), |s| (s.get)(self).to_string())).collect()
    }

    /// Set the letters of [`SearchConfig::prefix_letters`].
    pub fn set_prefix_letters(&mut self, letters: &[String]) {
        for (kind, letter) in Kind::all().zip(letters) {
            if let Some(setting) = kind.source().prefix_setting {
                (setting.set)(self, letter.trim().to_string());
            }
        }
    }

    pub fn selection(&self) -> Selection {
        Selection::from_ids(&self.sources)
    }

    /// Takes `sel` as the default selection. The words of the list that name no registered source stay as they were (an
    /// add-on that is switched off keeps its place in the list, EXT-050, EXT-091).
    pub fn set_selection(&mut self, sel: Selection) {
        let known: Vec<&str> = Kind::all().map(Kind::id).collect();
        let kept: Vec<String> = self.sources.iter().filter(|w| !known.contains(&w.trim().to_lowercase().trim_start_matches('-'))).cloned().collect();
        self.sources = sel.ids();
        self.sources.extend(kept);
    }

    pub fn display(&self) -> HitDisplay {
        HitDisplay::from_id(&self.hit_display)
    }
}

/// What the count buttons did to the list of one view: a solo is the one source that is listed
/// (NAV-052). It is not saved; none is the default selection.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Filter {
    pub solo: Option<Kind>,
}

impl Filter {
    /// A click on the button of `kind`: it is soloed; again: back to the default selection.
    pub fn click(&mut self, kind: Kind) {
        self.solo = if self.solo == Some(kind) { None } else { Some(kind) };
    }

    /// Tab / Shift+Tab: solo the next / previous of `available` (the sources the view has), and
    /// after the last the default selection again.
    pub fn step(&mut self, forward: bool, available: &[Kind]) {
        let at = self.solo.and_then(|k| available.iter().position(|a| *a == k)).map_or(0, |i| i + 1);
        let n = available.len() + 1;
        let to = if forward { (at + 1) % n } else { (at + n - 1) % n };
        self.solo = to.checked_sub(1).map(|i| available[i]);
    }

    /// The sources listed when the query has no prefix.
    pub fn shown(self, default: Selection) -> Selection {
        self.solo.map_or(default, Selection::only)
    }
}

/// How many hits each source found (at most the view's limit each); the sources not listed are counted too.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Counts(Vec<u32>);

impl Counts {
    pub fn get(&self, kind: Kind) -> usize {
        self.0.get(kind.index()).copied().unwrap_or(0) as usize
    }

    pub fn set(&mut self, kind: Kind, n: usize) {
        if self.0.len() <= kind.index() {
            self.0.resize(kind.index() + 1, 0);
        }
        self.0[kind.index()] = u32::try_from(n).unwrap_or(u32::MAX);
    }

    /// The counts of the first sources, in order (tests).
    #[cfg(test)]
    pub fn of(counts: &[usize]) -> Counts {
        Counts(counts.iter().map(|n| *n as u32).collect())
    }

    /// "12 matches", "20+ matches": the hits of the sources that are listed, a plus when a source's were cut at `limit` (QUERY-024).
    pub fn matches_text(&self, listed: Selection, limit: usize) -> String {
        let (n, cut) = listed.kinds().fold((0, false), |(n, cut), k| (n + self.get(k), cut || self.get(k) >= limit));
        crate::search_form::matches_text(n, cut)
    }

    /// "Mail 20+": the count of a source whose hits were cut at `limit` has a plus.
    pub fn text(&self, kind: Kind, limit: usize) -> String {
        let n = self.get(kind);
        format!("{} {n}{}", kind.group(), if n >= limit { "+" } else { "" })
    }
}

/// What the row of buttons is drawn for.
pub struct Bar<'a> {
    /// the counts of the list; none while nothing is typed
    pub counts: Option<&'a Counts>,
    pub limit: usize,
    pub mail_open: bool,
    /// at least one chat account is set up: the Chat source has a button
    pub chat_open: bool,
    /// the sources the list shows now (the prefix, the solo or the default selection)
    pub listed: Selection,
    /// the query has a prefix: it decides, the buttons wait
    pub prefixed: bool,
    /// a query is on the worker: the list is the last valid one, a spinner says so (QUERY-018)
    pub searching: bool,
}

impl Bar<'_> {
    /// The sources that have a button: mail only while its store is open, chat only with a chat account.
    pub fn available(mail_open: bool, chat_open: bool) -> Vec<Kind> {
        Kind::all()
            .filter(|k| match k.source().gate {
                Gate::Always => true,
                Gate::Mail => mail_open,
                Gate::Chat => chat_open,
            })
            .collect()
    }
}

/// What the search says when its list is partial (QUERY-010).
pub const STOPPED_EARLY: &str = "Stopped early, narrow the query";

/// The layout of the text box of a search: the text as it is, with the bytes of what is wrong
/// with the query underlined (QUERY-008). The check comes from `cache`, so the text is parsed when
/// it changes and not in every frame (QUERY-013). `size`: the font of the box, or its text style.
pub fn error_layouter<'a>(cache: &'a mut Cache, prefixes: Prefixes, size: Option<f32>) -> impl FnMut(&Ui, &dyn egui::TextBuffer, f32) -> Arc<egui::Galley> + 'a {
    move |ui, buf, wrap_width| {
        let text = buf.as_str();
        let span = cache.get(text, prefixes).error().map(|e| e.span.clone()).filter(|r| r.start < r.end && text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
        let font_id = size.map_or_else(|| egui::TextStyle::Body.resolve(ui.style()), egui::FontId::proportional);
        let plain = egui::TextFormat { font_id: font_id.clone(), color: ui.visuals().text_color(), ..Default::default() };
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = wrap_width;
        match span {
            Some(r) => {
                let bad = egui::TextFormat { underline: egui::Stroke::new(1.5, crate::theme::palette().link_missing), ..plain.clone() };
                for (part, format) in [(&text[..r.start], plain.clone()), (&text[r.clone()], bad), (&text[r.end..], plain)] {
                    if !part.is_empty() {
                        job.append(part, 0.0, format);
                    }
                }
            }
            None => job.append(text, 0.0, plain),
        }
        ui.ctx().fonts_mut(|f| f.layout_job(job))
    }
}

/// What the search says under its box besides the list: why the query is refused (QUERY-008),
/// the sources it was not asked of (QUERY-006) and that it ended early (QUERY-010).
pub fn notices(ui: &mut Ui, error: Option<&QueryError>, skipped: &[String], stopped_early: bool) {
    if let Some(e) = error {
        crate::theme::problem(ui, e.reason.clone());
    }
    for s in skipped {
        crate::theme::hint(ui, s.clone());
    }
    if stopped_early {
        crate::theme::hint(ui, STOPPED_EARLY);
    }
}

/// The row of count buttons (NAV-052, NAV-053): "Notes 12 · Mail 20+ · Posts 4", the listed ones
/// lit and the others grey, counted all the same. A click solos a source (again: back), Shift+click
/// switches it in or out of the default selection of `cfg`. True when `cfg` changed (save it).
pub fn bar(ui: &mut Ui, bar: &Bar, filter: &mut Filter, cfg: &mut SearchConfig) -> bool {
    let mut changed = false;
    let default = cfg.selection();
    ui.horizontal_wrapped(|ui| {
        let available = Bar::available(bar.mail_open, bar.chat_open);
        for &kind in &available {
            let label = bar.counts.map_or_else(|| kind.group().to_string(), |c| c.text(kind, bar.limit));
            let on = bar.listed.contains(kind);
            let text = RichText::new(label).size(12.0).color(if on { crate::theme::palette().text_strong } else { crate::theme::palette().muted });
            let mut tip = format!("Click: list only {}, again: back. Shift+click: switch {} in or out of the default selection.", kind.group(), kind.group());
            if default.toggled_among(kind, &available).is_none() {
                tip.push_str(" The last selected source cannot be switched off.");
            }
            if bar.prefixed {
                tip = "The prefix in the query chooses the sources.".into();
            }
            let resp = ui.add_enabled(!bar.prefixed, egui::Button::new(text).selected(on)).on_hover_text(tip);
            if resp.clicked() {
                if ui.input(|i| i.modifiers.shift) {
                    if let Some(sel) = default.toggled_among(kind, &available) {
                        cfg.set_selection(sel);
                        changed = true;
                    }
                } else {
                    filter.click(kind);
                }
            }
        }
        if bar.searching {
            ui.add(crate::spinner::Spinner::new().size(12.0)).on_hover_text("Searching…");
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pfx(letters: &str) -> Prefixes {
        Kind::all().zip(letters.chars()).fold(Prefixes::default(), |p, (k, c)| p.with_letter(k, c))
    }

    fn p() -> Prefixes {
        Prefixes::default()
    }

    // spec: QUERY-008, QUERY-013
    #[test]
    fn the_text_box_underlines_the_error_of_the_query_and_parses_once_per_text() {
        let ctx = egui::Context::default();
        let mut cache = Cache::default();
        let sections = |text: &str, cache: &mut Cache| {
            let mut out = Vec::new();
            let mut run = ctx.run_ui(egui::RawInput::default(), |ui| {
                let mut layout = error_layouter(cache, p(), Some(14.0));
                let galley = layout(ui, &text.to_string(), 300.0);
                out = galley.job.sections.iter().map(|s| (s.byte_range.start.0..s.byte_range.end.0, s.format.underline.width > 0.0)).collect::<Vec<_>>();
            });
            run.textures_delta.clear();
            out
        };
        assert_eq!(sections("a AND", &mut cache), [(0..2, false), (2..5, true)], "the operator that has no term after it");
        assert_eq!(sections("a AND", &mut cache).len(), 2);
        assert_eq!(cache.parses, 1, "the same text is not parsed again");
        assert_eq!(sections("a AND b", &mut cache), [(0..7, false)], "a valid query is not underlined");
        assert_eq!(sections("x (y", &mut cache), [(0..2, false), (2..3, true), (3..4, false)], "the paren that is not closed");
        assert_eq!(cache.parses, 3);
        assert_eq!(sections("", &mut cache).iter().filter(|s| s.1).count(), 0);
    }

    // spec: QUERY-006, QUERY-008, QUERY-010
    #[test]
    fn the_notices_say_why_the_query_is_refused_what_was_skipped_and_that_the_search_stopped() {
        let ctx = egui::Context::default();
        let texts = |error: Option<&QueryError>, skipped: &[String], stopped: bool| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| notices(ui, error, skipped, stopped));
            out.textures_delta.clear();
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(texts(None, &[], false).is_empty(), "nothing to say");
        let error = QueryError { span: 0..1, reason: "this ( is not closed".into() };
        assert_eq!(texts(Some(&error), &["Mail: not searched for `status:`".into()], true), ["this ( is not closed", "Mail: not searched for `status:`", STOPPED_EARLY]);
    }

    // spec: NAV-050
    #[test]
    fn a_prefix_at_the_start_names_the_sources_with_or_without_a_space() {
        let sel = |text: &str| p().parse(text).prefix.map(|s| s.kinds().collect::<Vec<_>>());
        assert_eq!(sel("f:banana"), Some(vec![Kind::NOTES]));
        assert_eq!(sel("m:banana"), Some(vec![Kind::MAIL]));
        assert_eq!(sel("s:banana"), Some(vec![Kind::POSTS]));
        assert_eq!(sel("f: banana"), Some(vec![Kind::NOTES]));
        assert_eq!(sel("  m:  banana"), Some(vec![Kind::MAIL]), "blanks before it do not count");
        assert_eq!(sel("fm:banana"), Some(vec![Kind::NOTES, Kind::MAIL]), "letters combine");
        assert_eq!(sel("sf: x"), Some(vec![Kind::NOTES, Kind::POSTS]), "in any order");
        assert_eq!(sel("F:banana"), Some(vec![Kind::NOTES]), "case is ignored");
        assert_eq!(p().parse("f: ban ana").text, "ban ana");
        assert_eq!(p().parse("m:").text, "", "a prefix alone is an empty query");
        // not a prefix: text
        assert_eq!(sel("banana"), None);
        assert_eq!(sel("a f:banana"), None, "only at the start");
        assert_eq!(sel("ff:banana"), None, "a letter once");
        assert_eq!(sel("x:banana"), None, "no source has x");
        assert_eq!(sel("fx:banana"), None, "one stranger and it is text");
        assert_eq!(sel(":banana"), None);
        assert_eq!(sel("from:ann"), None, "a field of mail and posts goes to them");
        assert_eq!(sel("subject:x"), None);
        assert_eq!(p().parse("from:ann").text, "from:ann");
        assert_eq!(sel("f :banana"), None, "no space before the colon");
    }

    // spec: NAV-050, CFG-067, NAV-051
    #[test]
    fn the_letters_are_the_configured_ones() {
        let q = pfx("neph");
        assert_eq!(q.parse("n:x").prefix, Some(Selection::only(Kind::NOTES)));
        assert_eq!(q.parse("ep:x").prefix.map(|s| s.kinds().collect::<Vec<_>>()), Some(vec![Kind::MAIL, Kind::POSTS]));
        assert_eq!(q.parse("f:x").prefix, None, "the old letters are text now");
        let mut c = SearchConfig { prefix_notes: "n".into(), prefix_mail: "E".into(), prefix_posts: "p".into(), prefix_chat: "h".into(), ..Default::default() };
        assert_eq!(c.prefixes(), pfx("neph"), "read as lower case");
        c.prefix_posts = "n".into();
        assert_eq!(c.prefixes(), Prefixes::default(), "letters that are refused: the defaults");
    }

    // spec: NAV-051
    #[test]
    fn letters_that_clash_or_spell_a_field_are_refused() {
        assert_eq!(check_prefixes(&["f", "m", "s", "c"]), Ok(Prefixes::default()));
        assert!(check_prefixes(&["f", "f", "s", "c"]).unwrap_err().contains("prefix of notes and of mail"));
        assert!(check_prefixes(&["f", "m", "m", "c"]).is_err());
        assert!(check_prefixes(&["", "m", "s", "c"]).is_err(), "one letter, not none");
        assert!(check_prefixes(&["fm", "m", "s", "c"]).is_err(), "one letter, not two");
        assert!(check_prefixes(&["1", "m", "s", "c"]).is_err(), "a letter");
        // letters combine (fm:), so two of them can spell a field: i and n make in:, t and o make to:
        assert!(check_prefixes(&["i", "n", "s", "c"]).unwrap_err().contains("“in:”"), "{:?}", check_prefixes(&["i", "n", "s", "c"]));
        assert!(check_prefixes(&["t", "o", "s", "c"]).unwrap_err().contains("“to:”"));
        assert!(check_prefixes(&["f", "r", "o", "c"]).is_ok(), "from: needs four letters, and there are three");
        assert!(check_prefixes(&["n", "i", "z", "c"]).is_err(), "the order does not matter");
        assert_eq!(check_prefixes(&["c", "e", "z", "q"]), Ok(pfx("cezq")), "cc has a letter twice: no clash");
        assert!(check_prefixes(&["x", "t", "e", "c"]).is_ok(), "text has t twice: no clash");
    }

    // spec: NAV-052
    #[test]
    fn a_solo_is_a_click_that_comes_back_and_moves_on() {
        let mut f = Filter::default();
        let all = Selection::all();
        assert_eq!(f.shown(all), all);
        f.click(Kind::MAIL);
        assert_eq!(f.shown(all).kinds().collect::<Vec<_>>(), [Kind::MAIL]);
        f.click(Kind::POSTS);
        assert_eq!(f.solo, Some(Kind::POSTS), "another one while soloed: solo that");
        f.click(Kind::POSTS);
        assert_eq!(f.solo, None, "again: back");
        let default = Selection::only(Kind::NOTES).with(Kind::POSTS);
        assert_eq!(f.shown(default), default, "back is the default selection, not all");
    }

    // spec: NAV-053
    #[test]
    fn the_default_selection_cannot_become_empty() {
        let all = Selection::all();
        let three = all.toggled(Kind::MAIL).unwrap();
        assert_eq!(three.kinds().collect::<Vec<_>>(), [Kind::NOTES, Kind::POSTS, Kind::CHAT]);
        assert_eq!(three.toggled(Kind::MAIL), Some(all), "and in again");
        let one = three.toggled(Kind::NOTES).unwrap().toggled(Kind::POSTS).unwrap();
        assert_eq!(one.kinds().collect::<Vec<_>>(), [Kind::CHAT]);
        assert_eq!(one.toggled(Kind::CHAT), None, "the last one stays");
        assert_eq!(one.toggled(Kind::NOTES).map(|s| s.kinds().count()), Some(2));
    }

    // spec: NAV-055
    #[test]
    fn tab_steps_through_the_sources_and_back_to_the_default() {
        let mut f = Filter::default();
        let a = Bar::available(true, true);
        let mut seen = vec![];
        for _ in 0..5 {
            f.step(true, &a);
            seen.push(f.solo);
        }
        assert_eq!(seen, [Some(Kind::NOTES), Some(Kind::MAIL), Some(Kind::POSTS), Some(Kind::CHAT), None], "Notes, Mail, Posts, Chat, then the default again");
        seen.clear();
        for _ in 0..5 {
            f.step(false, &a);
            seen.push(f.solo);
        }
        assert_eq!(seen, [Some(Kind::CHAT), Some(Kind::POSTS), Some(Kind::MAIL), Some(Kind::NOTES), None], "the same backwards");
        // no chat account: no chat stop
        assert_eq!(Bar::available(true, false), [Kind::NOTES, Kind::MAIL, Kind::POSTS]);
        // no mail store: no mail stop
        let a = Bar::available(false, false);
        assert_eq!(a, [Kind::NOTES, Kind::POSTS]);
        f.step(true, &a);
        f.step(true, &a);
        assert_eq!(f.solo, Some(Kind::POSTS));
        f.solo = Some(Kind::MAIL);
        f.step(true, &a);
        assert_eq!(f.solo, Some(Kind::NOTES), "a solo on a source the view has not: as none");
    }

    // spec: NAV-054, CFG-067
    #[test]
    fn the_selection_is_words_in_the_settings_and_an_empty_or_unknown_list_is_all() {
        let mut c = SearchConfig::default();
        assert_eq!(c.selection(), Selection::all());
        c.set_selection(Selection::only(Kind::MAIL).with(Kind::POSTS));
        assert_eq!(c.sources, ["mail", "posts"]);
        assert_eq!(c.selection().kinds().collect::<Vec<_>>(), [Kind::MAIL, Kind::POSTS]);
        for bad in [vec![], vec!["nope".to_string()], vec![String::new()]] {
            c.sources = bad;
            assert_eq!(c.selection(), Selection::all());
        }
        c.sources = vec!["Posts".into(), "x".into()];
        assert_eq!(c.selection(), Selection::only(Kind::POSTS), "unknown words are left out");
    }

    #[test]
    fn counts_have_a_plus_at_the_limit() {
        let c = Counts::of(&[12, 20, 0, 3]);
        assert_eq!((c.text(Kind::NOTES, 20), c.text(Kind::MAIL, 20), c.text(Kind::POSTS, 20), c.text(Kind::CHAT, 20)), ("Notes 12".to_string(), "Mail 20+".to_string(), "Posts 0".to_string(), "Chat 3".to_string()));
        assert_eq!(c.text(Kind::MAIL, 200), "Mail 20");
    }

    // spec: CHAT-417, NAV-053
    #[test]
    fn chat_417_the_chat_prefix_button_and_selection_word() {
        assert_eq!(p().parse("c:release").prefix, Some(Selection::only(Kind::CHAT)));
        assert_eq!(p().parse("fc: release").prefix.map(|s| s.kinds().collect::<Vec<_>>()), Some(vec![Kind::NOTES, Kind::CHAT]), "letters combine");
        assert_eq!(p().parse("cc:x").prefix, None, "a letter once: text");
        assert_eq!(Kind::of_group("Chat"), Some(Kind::CHAT));
        // the setting: a word in the list, a letter of its own
        let mut c = SearchConfig::default();
        assert_eq!((c.prefix_chat.as_str(), c.sources.last().map(String::as_str)), ("c", Some("chat")));
        c.set_selection(Selection::only(Kind::CHAT));
        assert_eq!(c.sources, ["chat"]);
        c.prefix_chat = "m".into();
        assert_eq!(c.prefixes(), Prefixes::default(), "clashing with mail: the defaults");
        // `from` and `in` are fields of chat too: letters that spell them are refused
        assert!(check_prefixes(&["f", "r", "o", "m"]).unwrap_err().contains("“from:”"));
        assert!(check_prefixes(&["a", "b", "i", "n"]).unwrap_err().contains("“in:”"));
        // a source without a button does not count as the last one that stays
        let only_hidden = Selection::only(Kind::CHAT).with(Kind::NOTES);
        assert_eq!(only_hidden.toggled_among(Kind::NOTES, &Bar::available(true, false)), None, "chat has no button: notes is the last");
        assert_eq!(only_hidden.toggled_among(Kind::NOTES, &Bar::available(true, true)), Some(Selection::only(Kind::CHAT)));
        // the button is there only with a chat account
        assert!(!Bar::available(true, false).contains(&Kind::CHAT) && Bar::available(false, true).contains(&Kind::CHAT));
    }

    // spec: EXT-044
    #[test]
    fn ext_044_the_four_sources_are_registered_from_inside_the_binary_under_core_keys() {
        let keys: Vec<String> = sources().iter().map(|(k, _)| k.to_string()).collect();
        assert_eq!(keys, ["shale/notes", "shale/mail", "shale/posts", "shale/chat"]);
        assert_eq!([Kind::NOTES, Kind::MAIL, Kind::POSTS, Kind::CHAT].map(|k| k.group()), [NOTES, MAIL, POSTS, CHAT]);
        assert_eq!(sources().position(&Key::core("posts").unwrap()), Some(Kind::POSTS.index()));
        assert_eq!(sources().position(&Key::new("other", "posts").unwrap()), None);
        assert_eq!(format!("{:?}", Kind::CHAT), "Kind(shale/chat)");
        assert!(matches!(Kind::NOTES.source().how, Searches::Notes) && matches!(Kind::MAIL.source().how, Searches::Text { .. }));
        assert_eq!(Kind::all().map(|k| k.source().prefix).collect::<String>(), "fmsc");
    }

    /// A source of an add-on as the app registers one: its settings word is its key (`SearchSource::word`).
    fn extra(addon: &str, name: &'static str, group: &'static str, prefix: char) -> SearchSource {
        SearchSource { key: Key::new(addon, name).unwrap(), group, word: Box::leak(format!("{addon}/{name}").into_boxed_str()), prefix, prefix_setting: None, gate: Gate::Always, how: Searches::Text { fields: &[], run: |_, _| None } }
    }

    // spec: EXT-044
    #[test]
    fn ext_044_a_source_registers_without_a_core_enum_and_a_clashing_prefix_is_refused() {
        let mut reg = builtin();
        assert_eq!(register(&mut reg, extra("zammad", "tickets", "Tickets", 'T')), Ok(()));
        assert_eq!(reg.len(), 5);
        assert_eq!(reg.iter().last().map(|(k, s)| (k.to_string(), s.prefix)), Some(("zammad/tickets".to_string(), 't')), "last in the order, letter in lower case");
        let clash = register(&mut reg, extra("other", "other", "Other", 'm')).unwrap_err().to_string();
        assert!(clash.contains("other/other") && clash.contains("“m”") && clash.contains("shale/mail"), "{clash}");
        let name = register(&mut reg, extra("zammad", "more", "Tickets", 'u'));
        assert!(matches!(name, Err(Error::Refused(_))), "the name is taken: {name:?}");
        assert_eq!(register(&mut reg, extra("zammad", "tickets", "More", 'u')), Err(Error::Refused("zammad/tickets has the name or settings word of zammad/tickets.".into())));
        assert!(register(&mut reg, extra("x", "gg", "G", '1')).is_err(), "a prefix is a letter");
        assert!(register(&mut reg, extra("x", "hh", "", 'h')).is_err(), "a group has a name");
        assert_eq!(reg.len(), 5, "nothing refused was added");
    }

    // spec: EXT-043, EXT-050
    #[test]
    fn ext_050_the_search_registry_grows_past_eight_sources() {
        let mut reg = builtin();
        for i in 4..100 {
            let name: &'static str = Box::leak(format!("n{i}").into_boxed_str());
            let letter = char::from_u32('\u{4e00}' as u32 + i as u32).unwrap();
            assert_eq!(register(&mut reg, extra("x", name, name, letter)), Ok(()), "source {i}");
        }
        assert_eq!(reg.len(), 100);
        assert_eq!(reg.position(&Key::new("x", "n99").unwrap()), Some(99), "a lookup by key finds the last one");
        let same = register(&mut builtin(), SearchSource { word: "mailx", ..extra("shale", "mail", "Mail again", 'q') });
        assert_eq!(same, Err(Error::Duplicate(Key::core("mail").unwrap())));
    }

    // spec: EXT-050
    #[test]
    fn ext_050_a_selection_a_set_of_letters_and_the_counts_have_a_place_for_a_source_past_the_64th() {
        let far = Kind(70);
        let sel = Selection::only(far);
        assert!(sel.contains(far) && !sel.contains(Kind::NOTES) && !sel.contains(Kind(69)) && !sel.contains(Kind(71)));
        assert_eq!(sel, Selection::only(far), "an equal set is an equal value");
        let both = sel.with(Kind::MAIL);
        assert!(both.contains(far) && both.contains(Kind::MAIL));
        let back = both.toggled(Kind::MAIL).unwrap();
        assert_eq!(back, sel, "switching a source off again leaves the set it was, whatever its words");
        assert_eq!(sel.toggled(far), None, "the last source of a set cannot be switched off");
        assert!(!Selection::all().contains(far), "the set of every registered source has only the registered ones");
        let letters = Prefixes::default().with_letter(far, 'z');
        assert_eq!(letters.letter(far), 'z');
        assert_eq!(letters.letter(Kind::MAIL), 'm', "the others keep theirs");
        assert_eq!(Prefixes::default().letter(far), ' ', "a source that was registered later has no letter yet");
        let mut counts = Counts::default();
        counts.set(far, 7);
        assert_eq!((counts.get(far), counts.get(Kind::NOTES), counts.get(Kind(200))), (7, 0, 0));
    }

    // spec: EXT-091, EXT-044, EXT-050
    #[test]
    fn ext_091_a_source_registers_and_unregisters_while_the_app_runs_and_the_built_ins_keep_their_places() {
        let before: Vec<Kind> = Kind::all().collect();
        assert_eq!(before, [Kind::NOTES, Kind::MAIL, Kind::POSTS, Kind::CHAT]);
        let key = Key::new("liveone", "one").unwrap();
        let kind = register_live(extra("liveone", "one", "Live one", 'Q')).unwrap();
        assert_eq!((kind.key(), kind.group()), (&key, "Live one"));
        assert_eq!(Kind::all().collect::<Vec<_>>(), [Kind::NOTES, Kind::MAIL, Kind::POSTS, Kind::CHAT, kind], "the built-ins keep their places, the new one is last");
        assert_eq!(Kind::of_group("Live one"), Some(kind));
        assert_eq!(Prefixes::default().letter(kind), 'q');
        assert_eq!(Prefixes::default().parse("q: tickets").prefix, Some(Selection::only(kind)));
        assert!(Selection::all().contains(kind));
        let clash = register_live(extra("liveother", "x", "Live other", 'q')).unwrap_err().to_string();
        assert!(clash.contains("liveother/x") && clash.contains("liveone/one"), "{clash}");
        assert_eq!(register_live(extra("liveone", "one", "Again", 'u')), Err(Error::Duplicate(key.clone())), "a key that is registered is refused");
        // switched off: it is not listed, found or counted, and the built-ins did not move
        assert!(unregister_live(&key) && !unregister_live(&key));
        assert_eq!(Kind::all().collect::<Vec<_>>(), before);
        assert_eq!((Prefixes::default().letter(kind), Prefixes::default().parse("q: tickets").prefix), (' ', None));
        assert!(!Selection::all().contains(kind) && Kind::of_group("Live one").is_none());
        assert_eq!(kind.group(), "Live one", "a handle made earlier still gives its source");
        assert_eq!(register_live(extra("liveone", "one", "Live one", 'q')), Ok(kind), "switched on again: the place it had");
        assert!(unregister_live(&key));
    }

    // spec: EXT-091, EXT-050, NAV-054
    #[test]
    fn ext_091_the_selection_of_an_add_on_is_kept_when_it_is_switched_off_and_a_new_one_is_searched_by_default() {
        let key = Key::new("livetwo", "two").unwrap();
        let mut c = SearchConfig::default();
        assert_eq!(c.sources, ["notes", "mail", "posts", "chat"]);
        let kind = register_live(extra("livetwo", "two", "Live two", 'w')).unwrap();
        assert!(c.selection().contains(kind), "a source that was registered after the list was written is searched");
        assert_eq!(Selection::all().ids(), ["notes", "mail", "posts", "chat"], "a selected add-on is not named");
        // the person switches it off in the buttons: the list names it with a minus
        c.set_selection(c.selection().toggled(kind).unwrap());
        assert_eq!(c.sources, ["notes", "mail", "posts", "chat", "-livetwo/two"]);
        assert!(!c.selection().contains(kind));
        // the add-on is switched off, and the person changes the selection: the word stays
        assert!(unregister_live(&key));
        assert_eq!(c.selection().kinds().collect::<Vec<_>>(), [Kind::NOTES, Kind::MAIL, Kind::POSTS, Kind::CHAT]);
        c.set_selection(Selection::only(Kind::MAIL));
        assert_eq!(c.sources, ["mail", "-livetwo/two"], "what names no registered source is written back as it was");
        // switched on again: it is still off in the selection
        assert_eq!(register_live(extra("livetwo", "two", "Live two", 'w')), Ok(kind));
        assert!(!c.selection().contains(kind) && c.selection().contains(Kind::MAIL));
        c.sources = vec!["notes".into(), "livetwo/two".into()];
        assert!(c.selection().contains(kind) && c.selection().contains(Kind::NOTES) && !c.selection().contains(Kind::MAIL));
        assert!(unregister_live(&key));
    }

    // spec: EXT-091, EXT-021
    #[test]
    fn ext_091_a_source_with_no_prefix_letter_has_none_and_two_of_them_do_not_clash() {
        let (a, b) = (Key::new("livethree", "three").unwrap(), Key::new("livefour", "four").unwrap());
        let ka = register_live(extra("livethree", "three", "Live three", NO_PREFIX)).unwrap();
        let kb = register_live(extra("livefour", "four", "Live four", NO_PREFIX)).unwrap();
        assert_eq!(Prefixes::default().letter(ka), NO_PREFIX);
        let cfg = SearchConfig::default();
        assert_eq!(cfg.prefix_letters().iter().filter(|l| l.trim().is_empty()).count(), 2);
        assert_eq!(cfg.prefixes(), Prefixes::default(), "the letters of the settings are accepted: a source with none has none");
        let letters: Vec<&str> = ["f", "m", "s", "c", "x", "y"].to_vec();
        let p = check_prefixes(&letters).unwrap();
        assert_eq!((p.letter(ka), p.letter(kb), p.letter(Kind::CHAT)), (NO_PREFIX, NO_PREFIX, 'c'), "whatever the list says for a source with none");
        assert_eq!(p.parse(" : x").prefix, None);
        assert_eq!(p.parse("fc: x").prefix.map(|s| s.kinds().collect::<Vec<_>>()), Some(vec![Kind::NOTES, Kind::CHAT]));
        assert!(unregister_live(&a) && unregister_live(&b));
    }

    // spec: EXT-021
    #[test]
    fn ext_021_the_items_of_an_add_on_are_a_source_that_searches_its_index_as_text() {
        struct Fake;
        impl AddonSearch for Fake {
            fn run(&self, text: &str, limit: usize) -> Vec<Hit> {
                (0..limit.min(2)).map(|i| Hit::new("Live five", format!("{text} {i}"), String::new(), crate::app::Action::Toast(String::new()))).collect()
            }
        }
        static FAKE: Fake = Fake;
        let key = Key::new("livefive", "five").unwrap();
        let mut src = extra("livefive", "five", "Live five", 'v');
        src.how = Searches::Addon(&FAKE);
        let kind = register_live(src).unwrap();
        let Searches::Addon(addon) = kind.source().how else { panic!("an add-on's source searches its index") };
        let titles: Vec<String> = addon.run("printer", 10).into_iter().map(|h| h.title).collect();
        assert_eq!(titles, ["printer 0", "printer 1"]);
        assert_eq!(addon.run_chosen("printer", 10, true).len(), 2, "a source that does not care whether it was chosen is run as before");
        assert!(field_words().all(|w| w != "printer"), "an add-on has no field words");
        assert!(unregister_live(&key));
    }

    // spec: EXT-318, FRG-202
    #[test]
    fn frg_202_hits_that_come_late_move_the_state_a_list_is_made_for() {
        let before = late_hits();
        late_hits_arrived();
        late_hits_arrived();
        assert!(late_hits() >= before + 2, "the picker and the sidebar search put it in the state their lists are made for (`search_all::Ctx::stamp`)");
    }

    // spec: FRG-202
    #[test]
    fn frg_202_a_drawn_text_is_new_once_also_after_many_texts_that_nobody_took() {
        let mut d = Drawn::default();
        let ask = |n: usize| (Key::new("other", "items").unwrap(), format!("words {n}"));
        for n in 0..MAX_DRAWN * 3 {
            assert!(d.note(ask(n)), "a text that was not drawn before wakes the window");
            assert!((0..5).all(|_| !d.note(ask(n))), "the frames after it do not: {n}");
        }
        assert_eq!((d.seen.len(), d.current.clone()), (MAX_DRAWN, Some(ask(MAX_DRAWN * 3 - 1))));
    }
}
