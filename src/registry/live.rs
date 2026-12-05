//! A registry that grows and shrinks while the app runs (EXT-091, EXT-043, EXT-050): the sources, notification
//! sources, caches and key actions that an add-on reports when it runs are registered on the UI thread and
//! unregistered when it is switched off or removed, without changing the entries Shale ships.
//!
//! A [`Live`] is a [`Registry`] made for a `static`: the handles the rest of the app passes around
//! (`search_sources::Kind`, `notify::Source`, `data_usage::CacheId`, `keys::SourceAction`) are positions and
//! are `Copy`, and they give out `&'static` entries. So an entry is never freed and never moves:
//!
//! * a registration takes the next **slot**, which is its position for good; the entry and its key leak, once;
//! * an unregistration only marks the slot **inactive**: the entry is not listed, not found by key and not counted,
//!   but a handle that was made while it was active (a stored selection, a held notification) still gives its entry;
//! * registering the key of an inactive slot again gives that slot back, so what was stored by position or by key
//!   reads as before (EXT-050), and the slot's leaked entry is used again when it is still the right one (the caller says
//!   so), so an add-on that is switched off and on or restarted leaks nothing more: what leaks is bounded by the number
//!   of distinct keys that were ever registered, plus one entry each time a key comes back with a changed entry.
//!
//! In a test the registries of the app are one set per thread ([`live_static`]), so tests that register run side by side.
//!
//! [`Live::generation`] counts the changes, so a cache of what the registry lists (the order of the key actions) can
//! tell when it is stale.

use super::{Error, Key, Registry};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock, RwLock};

/// The `Live` of a registry. In the app one for the whole run; in a test one for each thread (the tests of one process run as
/// threads, and one that registers an add-on's entry must not show in another's list of the built-in ones).
macro_rules! live_static {
    ($t:ty, $builtin:expr) => {{
        #[cfg(not(test))]
        {
            static LIVE: $crate::registry::Live<$t> = $crate::registry::Live::new($builtin);
            &LIVE
        }
        #[cfg(test)]
        {
            thread_local! {
                static LIVE: &'static $crate::registry::Live<$t> = Box::leak(Box::new($crate::registry::Live::new($builtin)));
            }
            LIVE.with(|live| *live)
        }
    }};
}
pub(crate) use live_static;

/// A text that lives for the whole run, one copy of each distinct text: the names of an add-on's entries are
/// `&'static str` like the built-in ones, and a source that is registered again does not leak its name again.
pub fn leak_str(text: &str) -> &'static str {
    static TEXTS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut set = TEXTS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    match set.get(text) {
        Some(known) => known,
        None => {
            let leaked: &'static str = Box::leak(text.to_string().into_boxed_str());
            set.insert(leaked);
            leaked
        }
    }
}

struct Slot<T: 'static> {
    key: &'static Key,
    value: &'static T,
    active: bool,
}

struct State<T: 'static> {
    slots: Vec<Slot<T>>,
    places: HashMap<Key, usize>,
    generation: u64,
}

/// A [`Registry`] that can be added to and taken from at run time; see the module.
pub struct Live<T: 'static> {
    state: OnceLock<RwLock<State<T>>>,
    builtin: fn() -> Registry<T>,
    /// how many entries were leaked by a registration (the built-ins not counted)
    #[cfg(test)]
    leaked: std::sync::atomic::AtomicUsize,
}

impl<T: Send + Sync + 'static> Live<T> {
    /// A live registry that starts with what `builtin` registers (called once, when it is first used).
    pub const fn new(builtin: fn() -> Registry<T>) -> Live<T> {
        Live {
            state: OnceLock::new(),
            builtin,
            #[cfg(test)]
            leaked: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// How many entries registrations leaked (a test checks that a key that comes back leaks nothing).
    #[cfg(test)]
    pub fn leaked(&self) -> usize {
        self.leaked.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn lock(&self) -> &RwLock<State<T>> {
        self.state.get_or_init(|| {
            let mut slots = Vec::new();
            let mut places = HashMap::new();
            for (key, value) in (self.builtin)().into_entries() {
                places.insert(key.clone(), slots.len());
                slots.push(Slot { key: Box::leak(Box::new(key)), value: Box::leak(Box::new(value)), active: true });
            }
            RwLock::new(State { slots, places, generation: 0 })
        })
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, State<T>> {
        self.lock().read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, State<T>> {
        self.lock().write().unwrap_or_else(|e| e.into_inner())
    }

    /// How many slots there are, active or not: every position below it gives an entry ([`Live::at`]).
    /// Built for tests only.
    #[cfg(test)]
    pub fn slots(&self) -> usize {
        self.read().slots.len()
    }

    /// The entry of a position, active or not; none past the last slot.
    pub fn at(&self, index: usize) -> Option<(&'static Key, &'static T)> {
        self.read().slots.get(index).map(|s| (s.key, s.value))
    }

    /// Is the entry at this position registered now?
    /// Built for tests only.
    #[cfg(test)]
    pub fn is_active(&self, index: usize) -> bool {
        self.read().slots.get(index).is_some_and(|s| s.active)
    }

    /// The position of a registered entry (an unregistered one is not found).
    pub fn position(&self, key: &Key) -> Option<usize> {
        let state = self.read();
        state.places.get(key).copied().filter(|i| state.slots[*i].active)
    }

    /// The positions of the registered entries, in the order of the slots.
    pub fn active(&self) -> Vec<usize> {
        self.read().slots.iter().enumerate().filter(|(_, s)| s.active).map(|(i, _)| i).collect()
    }

    /// The registered entries in the order of the slots.
    pub fn iter(&self) -> std::vec::IntoIter<(&'static Key, &'static T)> {
        self.read().slots.iter().filter(|s| s.active).map(|s| (s.key, s.value)).collect::<Vec<_>>().into_iter()
    }

    /// How many entries are registered.
    /// Built for tests only.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.read().slots.iter().filter(|s| s.active).count()
    }

    /// How many times an entry was registered or unregistered.
    pub fn generation(&self) -> u64 {
        self.read().generation
    }

    fn leak(&self, value: T) -> &'static T {
        #[cfg(test)]
        self.leaked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Box::leak(Box::new(value))
    }

    /// The position `key` gets when it is registered now: the one it had when it was registered before, else the next.
    /// Built for tests only: the key actions of add-ons are registered by tests until a manifest declares them.
    #[cfg(test)]
    pub fn place_for(&self, key: &Key) -> usize {
        let state = self.read();
        state.places.get(key).copied().unwrap_or(state.slots.len())
    }

    /// Registers `value` under `key` after `check` accepted it (it sees the entries that are registered now, so a
    /// clash with them is its to refuse). A key that is registered is refused; the key of an unregistered entry
    /// gets its old position back, and keeps its old entry when `same(old, new)` says that is still the right one.
    /// Returns the position.
    pub fn register(&self, key: Key, value: T, check: impl FnOnce(&[(&'static Key, &'static T)]) -> Result<(), Error>, same: impl FnOnce(&T, &T) -> bool) -> Result<usize, Error> {
        let mut state = self.write();
        if let Some(i) = state.places.get(&key).copied().filter(|i| state.slots[*i].active) {
            return Err(Error::Duplicate(state.slots[i].key.clone()));
        }
        let active: Vec<(&'static Key, &'static T)> = state.slots.iter().filter(|s| s.active).map(|s| (s.key, s.value)).collect();
        check(&active)?;
        let index = match state.places.get(&key).copied() {
            Some(i) => {
                // the entry the slot has is used again when it is the one that is wanted, and nothing leaks
                if !same(state.slots[i].value, &value) {
                    state.slots[i].value = self.leak(value);
                }
                state.slots[i].active = true;
                i
            }
            None => {
                let at = state.slots.len();
                state.places.insert(key.clone(), at);
                let value = self.leak(value);
                state.slots.push(Slot { key: Box::leak(Box::new(key)), value, active: true });
                at
            }
        };
        state.generation += 1;
        Ok(index)
    }

    /// Takes the entry of `key` out of the lists; its position stays for the handles that hold it. False when it was
    /// not registered.
    pub fn unregister(&self, key: &Key) -> bool {
        let mut state = self.write();
        let Some(i) = state.places.get(key).copied().filter(|i| state.slots[*i].active) else { return false };
        state.slots[i].active = false;
        state.generation += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(a: &str, n: &str) -> Key {
        Key::new(a, n).unwrap()
    }

    fn two() -> Registry<&'static str> {
        let mut r = Registry::new();
        r.register(key("shale", "a"), "A").unwrap();
        r.register(key("shale", "b"), "B").unwrap();
        r
    }

    fn names(live: &Live<&'static str>) -> Vec<&'static str> {
        live.iter().map(|(_, v)| *v).collect()
    }

    // spec: EXT-091, EXT-050
    #[test]
    fn ext_091_an_entry_registers_and_unregisters_at_run_time_and_the_built_ins_keep_their_places() {
        let live: Live<&'static str> = Live::new(two);
        assert_eq!((live.len(), live.slots(), live.generation()), (2, 2, 0));
        assert_eq!(live.register(key("zammad", "x"), "X", |_| Ok(()), |_, _| false), Ok(2));
        assert_eq!(names(&live), ["A", "B", "X"]);
        assert_eq!(live.position(&key("zammad", "x")), Some(2));
        assert!(live.unregister(&key("zammad", "x")) && !live.unregister(&key("zammad", "x")));
        assert_eq!(names(&live), ["A", "B"]);
        assert_eq!((live.position(&key("zammad", "x")), live.is_active(2), live.len(), live.slots()), (None, false, 2, 3));
        assert_eq!(live.at(2).map(|(k, v)| (k.to_string(), *v)), Some(("zammad/x".to_string(), "X")), "a handle made earlier still gives its entry");
        assert_eq!(live.position(&key("shale", "b")), Some(1), "the built-ins are where they were");
        assert!(!live.unregister(&key("shale", "nope")));
        assert_eq!(live.generation(), 2, "a refused or empty change is none");
    }

    // spec: EXT-091, EXT-050
    #[test]
    fn ext_091_an_unregistered_key_gets_its_place_back_and_a_key_in_use_or_a_failed_check_changes_nothing() {
        let live: Live<&'static str> = Live::new(two);
        live.register(key("zammad", "x"), "X", |_| Ok(()), |_, _| false).unwrap();
        live.register(key("zammad", "y"), "Y", |_| Ok(()), |_, _| false).unwrap();
        live.unregister(&key("zammad", "x"));
        assert_eq!((live.place_for(&key("zammad", "x")), live.place_for(&key("zammad", "new"))), (2, 4));
        assert_eq!(live.register(key("zammad", "x"), "X2", |_| Ok(()), |_, _| false), Ok(2), "the slot it had");
        assert_eq!(names(&live), ["A", "B", "X2", "Y"]);
        assert_eq!(live.register(key("zammad", "y"), "Y2", |_| Ok(()), |_, _| false), Err(Error::Duplicate(key("zammad", "y"))));
        let seen = live.register(
            key("zammad", "z"),
            "Z",
            |active| {
                assert_eq!(active.len(), 4);
                Err(Error::Refused("no".into()))
            },
            |_, _| false,
        );
        assert_eq!(seen, Err(Error::Refused("no".into())));
        assert_eq!((live.len(), live.slots(), live.position(&key("zammad", "z"))), (4, 4, None));
        assert_eq!(live.active(), [0, 1, 2, 3]);
        assert!(live.at(9).is_none());
    }

    // spec: EXT-091
    #[test]
    fn ext_091_a_key_that_comes_back_leaks_nothing_when_its_entry_is_the_same() {
        let live: Live<&'static str> = Live::new(two);
        let same = |a: &&str, b: &&str| a == b;
        live.register(key("zammad", "x"), "X", |_| Ok(()), same).unwrap();
        assert_eq!(live.leaked(), 1);
        assert!(live.register(key("zammad", "x"), "X", |_| Ok(()), same).is_err(), "a key in use is refused and leaks nothing");
        for _ in 0..5 {
            assert!(live.unregister(&key("zammad", "x")));
            assert_eq!(live.register(key("zammad", "x"), "X", |_| Ok(()), same), Ok(2));
        }
        assert_eq!(live.leaked(), 1, "switched off and on again, five times: the entry of the slot is used again");
        live.unregister(&key("zammad", "x"));
        assert_eq!(live.register(key("zammad", "x"), "X changed", |_| Ok(()), same), Ok(2));
        assert_eq!(live.leaked(), 2, "an entry that changed is the one new entry");
        assert_eq!(live.at(2).map(|(_, v)| *v), Some("X changed"));
        live.register(key("zammad", "y"), "Y", |_| Ok(()), same).unwrap();
        assert_eq!(live.leaked(), 3, "one entry for each distinct key");
    }

    // spec: EXT-091
    #[test]
    fn ext_091_the_registries_of_a_test_are_its_own() {
        let live: Live<&'static str> = Live::new(two);
        live.register(key("zammad", "x"), "X", |_| Ok(()), |_, _| false).unwrap();
        let other = std::thread::spawn(|| crate::search_sources::Kind::all().count()).join().unwrap();
        assert_eq!(other, 4, "another thread sees the built-ins only");
    }

    // spec: EXT-091
    #[test]
    fn ext_091_a_text_is_kept_once() {
        let a = leak_str("Tickets of zammad");
        let b = leak_str(&format!("Tickets of {}", "zammad"));
        assert!(std::ptr::eq(a, b));
    }
}
