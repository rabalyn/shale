//! Interface languages (LANG-001 to LANG-016, ADR-0071, #1216): the texts of the window are Fluent messages, one `.ftl`
//! file per language. `i18n/en.ftl` is the source of truth and the default, `i18n/de.ftl` is first-class; both are
//! embedded in the program ([`EMBEDDED`]), and the files of `<config>/shale/i18n/` are loaded at start as untrusted text
//! ([`load`], LANG-004 to LANG-007). The code asks for a text by its key: [`tr`], [`tr_args`], [`tr_count`]. A key that
//! the chosen language lacks falls back per key to its base language and then to English (LANG-008), so the person never
//! sees an empty text.
//!
//! **Access: one language per thread, set at the start of every frame.** The texts are needed deep in the UI code (the
//! palette, later every area), so passing a handle through every signature would touch hundreds of them. The chosen
//! language therefore lives in a `thread_local` ([`CURRENT`]): `FluentBundle` is single-threaded (its plural-rule cache is
//! a `RefCell`), so it belongs to the UI thread anyway, and a `thread_local` instead of a process-wide lock lets every test
//! thread of `cargo nextest` pick its own language without touching another test. A thread that never calls [`select`]
//! speaks English, which is what the tests of the other areas rely on. The app calls [`select`] with the `language`
//! setting at the start of each frame (it does nothing when the setting did not change), so a change applies at once
//! (LANG-010). [`I18n`] itself holds no global state: the tests of the fallback build their own.
//!
//! Dates and numbers are not Fluent's job (ADR-0071 §5): [`format`] composes them from messages of the language file.
//! Texts that are not Shale's own, such as those of an add-on, live in [`spaces`], each with its own files.

mod format;
mod load;
mod spaces;

#[cfg(test)]
mod hostile_tests;
#[cfg(test)]
mod space_tests;
#[cfg(test)]
mod tests;

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;

pub use format::{amount, decimal, moment};
pub use load::Failed;
#[cfg(test)]
pub use spaces::content as cut_content;
pub use spaces::{drop_space, english_of, set_space, tr_space, Unit, Value};

/// The setting value that means "the language of the system" (LANG-009).
pub const SYSTEM: &str = "system";
/// The tag of the language everything falls back to.
pub const ENGLISH: &str = "en";
/// The message that names a language file by itself (LANG-003).
const NAME_KEY: &str = "language-name";
/// A language is shown by at most this many characters of its `language-name`.
const MAX_NAME_CHARS: usize = 48;
/// A formatted text is cut at this many bytes: a hostile file cannot make a message of megabytes (LANG-006).
pub const MAX_I18N_TEXT_BYTES: usize = 16 << 10;

/// `i18n/en.ftl`, the source of truth. The path is relative to this file.
const EN_FTL: &str = include_str!("../../i18n/en.ftl");
/// The languages of the repository, embedded at build (LANG-003): the tag and the text of its file. A file added to
/// `i18n/` is added here too (`tests/i18n_keys.rs` checks that none is left out).
const EMBEDDED: &[(&str, &str)] = &[(ENGLISH, EN_FTL), ("de", include_str!("../../i18n/de.ftl"))];

type Bundle = FluentBundle<Rc<FluentResource>>;

/// A language that is loaded: its tag as the file is named (lower case), its own name and its messages.
struct Lang {
    tag: String,
    name: String,
    res: Rc<FluentResource>,
}

/// The loaded languages and the chain of the chosen one: [chosen, its base language, English] (LANG-008).
pub struct I18n {
    langs: BTreeMap<String, Lang>,
    /// the embedded English: the last of every chain, whatever a drop-in file named `en` says
    en: Rc<FluentResource>,
    failed: Vec<Failed>,
    /// what was chosen: [`SYSTEM`] or a tag
    setting: String,
    chain: Vec<Bundle>,
    /// the tags of the chosen language: itself, then its base language
    wanted: Vec<String>,
    /// counts the changes of the chain
    generation: u64,
    spaces: BTreeMap<String, spaces::Space>,
    /// the missing texts of spaces that were logged already
    logged: RefCell<BTreeSet<(String, String)>>,
}

thread_local! {
    /// The language of this thread (see the module doc).
    static CURRENT: RefCell<I18n> = RefCell::new(I18n::embedded());
}

/// A bundle of `res` for the language `tag`, none for a tag that is not a language tag. No function is registered (no
/// `NUMBER`, no `DATETIME`, nothing of ours), and isolating marks are off: egui's fonts may lack U+2068 (LANG-006).
fn bundle(tag: &str, res: &Rc<FluentResource>) -> Option<Bundle> {
    let mut b: Bundle = FluentBundle::new(vec![tag.parse().ok()?]);
    b.set_use_isolating(false);
    b.add_resource_overriding(Rc::clone(res));
    Some(b)
}

/// The text of message `key` in `b`, none when it has no such message, when it resolves with an error (a missing
/// argument, a cycle, too many placeables, an unknown function) or when it comes out empty. Cut at [`MAX_I18N_TEXT_BYTES`].
fn format_in(b: &Bundle, key: &str, args: Option<&FluentArgs>) -> Option<String> {
    let pattern = b.get_message(key)?.value()?;
    let mut errors = vec![];
    let text = b.format_pattern(pattern, args, &mut errors);
    if !errors.is_empty() || text.trim().is_empty() {
        return None;
    }
    let mut end = text.len().min(MAX_I18N_TEXT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Some(text[..end].to_string())
}

/// The language of the system as a tag (`de-AT`), `en` when it is not known. A test build never asks the system, so that
/// the tests do not depend on the language of the machine they run on.
fn system_locale() -> String {
    let found = if cfg!(test) { None } else { sys_locale::get_locale() };
    found.unwrap_or_else(|| ENGLISH.to_string())
}

/// The tags a chosen tag stands for: itself in the form of a file name, then its base language (`de-AT`, then `de`).
fn tags_of(wanted: &str) -> Vec<String> {
    let wanted = wanted.replace('_', "-").to_ascii_lowercase();
    let wanted = wanted.split(['.', '@']).next().unwrap_or_default();
    let mut tags = vec![wanted.to_string()];
    if let Some(base) = wanted.split('-').next().filter(|b| *b != wanted) {
        tags.push(base.to_string());
    }
    tags
}

impl I18n {
    /// The embedded languages, English chosen.
    pub fn embedded() -> I18n {
        let en = FluentResource::try_new(EN_FTL.to_string()).unwrap_or_else(|(partial, _)| partial);
        let mut i18n = I18n { langs: BTreeMap::new(), en: Rc::new(en), failed: vec![], setting: String::new(), chain: vec![], wanted: vec![], generation: 0, spaces: BTreeMap::new(), logged: RefCell::default() };
        for (tag, text) in EMBEDDED {
            if let Err(why) = i18n.add_file(tag, text.as_bytes()) {
                tracing::error!("i18n: the embedded language {tag} is refused: {why}");
            }
        }
        i18n.select(ENGLISH);
        i18n
    }

    /// Choose `setting` ([`SYSTEM`] or a tag). Returns whether the chain changed; the same setting again does nothing.
    pub fn select(&mut self, setting: &str) -> bool {
        if self.setting == setting && !self.chain.is_empty() {
            return false;
        }
        let wanted = if setting == SYSTEM { system_locale() } else { setting.to_string() };
        self.wanted = tags_of(&wanted);
        self.chain = self.chain_for(&self.wanted);
        for space in self.spaces.values_mut() {
            space.rechain(&self.langs, &self.wanted);
        }
        self.generation += 1;
        self.setting = setting.to_string();
        true
    }

    /// The bundles for the tags of the chosen language ([`tags_of`]): those that are loaded, then English.
    fn chain_for(&self, wanted: &[String]) -> Vec<Bundle> {
        let mut chain: Vec<Bundle> = wanted.iter().filter_map(|t| self.langs.get(t)).filter_map(|l| bundle(&l.tag, &l.res)).collect();
        chain.extend(bundle(ENGLISH, &self.en));
        chain
    }

    /// The text of `key`: the first language of the chain that has it (LANG-008). A key no language has returns the key
    /// itself; `tests/i18n_keys.rs` makes that a failing test instead of something a person sees (LANG-002).
    pub fn tr(&self, key: &str) -> String {
        self.text(key, None)
    }

    /// [`tr`](Self::tr) with text arguments, for `{ $name }` in the message.
    pub fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut list = FluentArgs::new();
        for (name, value) in args {
            list.set(*name, *value);
        }
        self.text(key, Some(&list))
    }

    /// A message that counts (LANG-012): `$count` is the number, so the message can choose by the plural categories of its
    /// language, and `$shown` is the same number written with the language's separator for thousands.
    pub fn tr_count(&self, key: &str, count: usize) -> String {
        let mut list = FluentArgs::new();
        list.set("count", count);
        list.set("shown", self.int(count));
        self.text(key, Some(&list))
    }

    fn text(&self, key: &str, args: Option<&FluentArgs>) -> String {
        self.chain.iter().find_map(|b| format_in(b, key, args)).unwrap_or_else(|| key.to_string())
    }

    /// The text of `key` in every loaded language (English first, then the others by tag), each text once: for a word that is
    /// matched in any language, such as the heading "Attendees" / "Teilnehmer" (LINK-043). A language without the key adds nothing.
    pub fn tr_all(&self, key: &str) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let bundles = bundle(ENGLISH, &self.en).into_iter().chain(self.langs.values().filter_map(|l| bundle(&l.tag, &l.res)));
        for b in bundles {
            if let Some(text) = format_in(&b, key, None) {
                if !out.contains(&text) {
                    out.push(text);
                }
            }
        }
        out
    }

    /// The languages to choose from, as (tag, name): English, Deutsch, then the others by tag (LANG-009).
    pub fn languages(&self) -> Vec<(String, String)> {
        let first = [ENGLISH, "de"].into_iter().filter_map(|t| self.langs.get(t));
        let others = self.langs.iter().filter(|(t, _)| ![ENGLISH, "de"].contains(&t.as_str())).map(|(_, l)| l);
        first.chain(others).map(|l| (l.tag.clone(), l.name.clone())).collect()
    }

    /// The tag of the language chosen (`de`, `pt-BR`): the tag itself, or for [`SYSTEM`] the language of the system, `en` when it is not known.
    pub fn tag(&self) -> String {
        if self.setting == SYSTEM || self.setting.is_empty() {
            system_locale()
        } else {
            self.setting.clone()
        }
    }

    /// The drop-in files that failed, with the reason (LANG-007).
    pub fn failed(&self) -> &[Failed] {
        &self.failed
    }
}

/// The text of `key` in this thread's language.
pub fn tr(key: &str) -> String {
    CURRENT.with_borrow(|i| i.tr(key))
}

/// [`I18n::tr_all`] of this thread: the text of `key` in every loaded language.
pub fn tr_all(key: &str) -> Vec<String> {
    CURRENT.with_borrow(|i| i.tr_all(key))
}

/// [`I18n::tr_args`] in this thread's language.
pub fn tr_args(key: &str, args: &[(&str, &str)]) -> String {
    CURRENT.with_borrow(|i| i.tr_args(key, args))
}

/// [`I18n::tr_count`] in this thread's language.
pub fn tr_count(key: &str, count: usize) -> String {
    CURRENT.with_borrow(|i| i.tr_count(key, count))
}

/// Choose this thread's language by the setting (see [`I18n::select`]); the app calls it every frame (LANG-010).
pub fn select(setting: &str) -> bool {
    CURRENT.with_borrow_mut(|i| i.select(setting))
}

/// A number that changes with each change of this thread's language: what was made from texts is made again (LANG-028).
pub fn language_generation() -> u64 {
    CURRENT.with_borrow(|i| i.generation)
}

/// [`I18n::tag`] of this thread: the language that the labels an add-on gives per language are picked for (EXT-238).
pub fn language_tag() -> String {
    CURRENT.with_borrow(I18n::tag)
}

/// [`I18n::languages`] of this thread.
pub fn languages() -> Vec<(String, String)> {
    CURRENT.with_borrow(I18n::languages)
}

/// [`I18n::failed`] of this thread.
pub fn failed() -> Vec<Failed> {
    CURRENT.with_borrow(|i| i.failed().to_vec())
}

/// Load the drop-in files of `dir` into this thread's languages, once at start (LANG-003). The language chosen before stays
/// chosen: the chain is built again.
pub fn load_drop_ins(dir: &Path) {
    CURRENT.with_borrow_mut(|i| {
        i.load_dir(dir);
        let setting = std::mem::take(&mut i.setting);
        i.select(&setting);
    });
}
