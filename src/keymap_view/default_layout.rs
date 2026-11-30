//! The layout the keymap view starts with (KEY-065, rabalyn/shale#896): read from the system where
//! that is reliable, else from the language of the system, else US. Reading it costs a few small files and
//! variables, once per run, and starts no program.
//!
//! * **Linux**: `XKB_DEFAULT_LAYOUT` (set for a Wayland compositor), the `XkbLayout` of
//!   `/etc/X11/xorg.conf.d/00-keyboard.conf`, the `XKBLAYOUT` of `/etc/default/keyboard` and the
//!   `KEYMAP` of `/etc/vconsole.conf`; the first one that names a layout of the view counts, the first of
//!   several layouts (`de,us`) is the one the session starts with. A desktop that keeps the layout in its
//!   own settings (KDE, GNOME) is not read.
//! * **Windows and macOS**: no read that is reliable and free of a call into the system (the input source
//!   is in a binary property list on macOS and in the active thread on Windows), so these go by the language.
//! * **The language**: `LC_ALL`, `LC_MESSAGES`, `LANG`, such as `de_CH.UTF-8`.

use super::layouts::Layout;
use super::model::System;
use std::sync::OnceLock;

/// What the lookup reads: a variable and a file, by name (the tests give them from a table).
pub struct Probe<'a> {
    pub system: System,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub file: &'a dyn Fn(&str) -> Option<String>,
}

/// The layout of an XKB name (`de`, `de_CH`, `fr(oss)`, `gb`, `se`, `us(intl)`, `es`, `de-latin1`).
pub fn from_xkb(name: &str) -> Option<Layout> {
    let name = name.trim().trim_matches('"').trim();
    let base = name.split(['(', ':']).next().unwrap_or(name);
    let variant = name.split_once('(').map(|(_, v)| v.trim_end_matches(')')).unwrap_or("");
    let lang = base.split(['_', '-']).next().unwrap_or(base).to_lowercase();
    Some(match lang.as_str() {
        "us" if variant.contains("intl") || variant.contains("altgr") => Layout::UsIntl,
        "us" => Layout::Us,
        "gb" | "uk" => Layout::Uk,
        "de" | "ch" => Layout::German,
        "fr" | "be" => Layout::French,
        "es" => Layout::Spanish,
        "it" => Layout::Italian,
        "se" | "fi" | "no" | "dk" | "nb" | "nn" | "sv" | "da" => Layout::Nordic,
        _ => return None,
    })
}

/// The layout of a language (`de_CH.UTF-8`, `en_GB`, `sv`): the one its keyboards mostly have.
pub fn from_locale(locale: &str) -> Option<Layout> {
    let locale = locale.split(['.', '@']).next().unwrap_or(locale);
    let (lang, region) = locale.split_once('_').unwrap_or((locale, ""));
    Some(match (lang.to_lowercase().as_str(), region.to_uppercase().as_str()) {
        ("en", "GB" | "IE" | "AU" | "NZ") => Layout::Uk,
        ("en", _) => Layout::Us,
        ("de", _) => Layout::German,
        ("fr", "CH") => Layout::German,
        ("fr", _) => Layout::French,
        ("es", "US" | "MX") => Layout::Us,
        ("es", _) => Layout::Spanish,
        ("it", _) => Layout::Italian,
        ("sv" | "fi" | "nb" | "nn" | "no" | "da", _) => Layout::Nordic,
        _ => return None,
    })
}

/// The first layout of a comma list of XKB layouts that the view has a table for.
fn first_of(list: &str) -> Option<Layout> {
    list.split(',').next().and_then(from_xkb)
}

/// The value of `key` in a file of `key = value` or `key=value` lines or `Option "key" "value"` lines.
fn value_in(text: &str, key: &str) -> Option<String> {
    text.lines().map(str::trim).filter(|l| !l.starts_with('#')).find_map(|l| {
        if let Some(rest) = l.strip_prefix("Option") {
            let mut words = rest.split('"').filter(|w| !w.trim().is_empty());
            return (words.next()? == key).then(|| words.next().unwrap_or("").to_string());
        }
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches(['"', '\'']).to_string())
    })
}

/// The layout the system has, where reading it is reliable (see the module).
pub fn from_system(p: &Probe) -> Option<Layout> {
    if p.system != System::Linux {
        return None;
    }
    if let Some(l) = (p.env)("XKB_DEFAULT_LAYOUT").and_then(|v| first_of(&v)) {
        return Some(l);
    }
    let x11 = (p.file)("/etc/X11/xorg.conf.d/00-keyboard.conf").and_then(|t| value_in(&t, "XkbLayout")).and_then(|v| first_of(&v));
    x11.or_else(|| (p.file)("/etc/default/keyboard").and_then(|t| value_in(&t, "XKBLAYOUT")).and_then(|v| first_of(&v))).or_else(|| (p.file)("/etc/vconsole.conf").and_then(|t| value_in(&t, "KEYMAP")).and_then(|v| from_xkb(&v)))
}

/// The layout of the language of the system.
pub fn from_language(p: &Probe) -> Option<Layout> {
    ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(|v| (p.env)(v).filter(|v| !v.is_empty() && v != "C" && v != "POSIX")).and_then(|v| from_locale(&v))
}

/// The default layout: the system's, else the language's, else US.
pub fn default_with(p: &Probe) -> Layout {
    from_system(p).or_else(|| from_language(p)).unwrap_or(Layout::Us)
}

/// The default layout of this machine, read once.
pub fn default_layout() -> Layout {
    // the tests do not depend on the machine they run on
    if cfg!(test) {
        return Layout::Us;
    }
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    *LAYOUT.get_or_init(|| {
        let env = |k: &str| std::env::var(k).ok();
        // a small file only: the files are a few lines
        let file = |path: &str| std::fs::read_to_string(path).ok().filter(|t| t.len() < 16 * 1024);
        default_with(&Probe { system: System::running(), env: &env, file: &file })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn probe(system: System, env: &[(&str, &str)], files: &[(&str, &str)]) -> Layout {
        let env: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let files: HashMap<String, String> = files.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        default_with(&Probe { system, env: &|k| env.get(k).cloned(), file: &|k| files.get(k).cloned() })
    }

    // spec: KEY-065
    #[test]
    fn key_065_the_default_layout_is_the_systems_then_the_languages_then_us() {
        // nothing at all: US
        assert_eq!(probe(System::Linux, &[], &[]), Layout::Us);
        // the language alone
        assert_eq!(probe(System::Linux, &[("LANG", "de_DE.UTF-8")], &[]), Layout::German);
        assert_eq!(probe(System::Linux, &[("LANG", "en_GB.UTF-8")], &[]), Layout::Uk);
        assert_eq!(probe(System::Linux, &[("LANG", "C")], &[]), Layout::Us);
        assert_eq!(probe(System::Linux, &[("LC_ALL", "fr_FR.UTF-8"), ("LANG", "de_DE.UTF-8")], &[]), Layout::French, "LC_ALL is read before LANG");
        // the system's layout wins over the language: a German with a US keyboard
        let xorg = "Section \"InputClass\"\n  Identifier \"system-keyboard\"\n  Option \"XkbLayout\" \"us,de\"\nEndSection\n";
        assert_eq!(probe(System::Linux, &[("LANG", "de_DE.UTF-8")], &[("/etc/X11/xorg.conf.d/00-keyboard.conf", xorg)]), Layout::Us);
        let xorg_fr = "Option \"XkbLayout\" \"fr\"\n";
        assert_eq!(probe(System::Linux, &[("LANG", "de_DE.UTF-8")], &[("/etc/X11/xorg.conf.d/00-keyboard.conf", xorg_fr)]), Layout::French);
        // the order: the variable of a compositor, then X11, then /etc/default/keyboard, then the console
        assert_eq!(probe(System::Linux, &[("XKB_DEFAULT_LAYOUT", "es")], &[("/etc/X11/xorg.conf.d/00-keyboard.conf", xorg_fr)]), Layout::Spanish);
        assert_eq!(probe(System::Linux, &[], &[("/etc/default/keyboard", "XKBMODEL=\"pc105\"\nXKBLAYOUT=\"it\"\n")]), Layout::Italian);
        assert_eq!(probe(System::Linux, &[], &[("/etc/vconsole.conf", "KEYMAP=de-latin1\nFONT=eurlatgr\n")]), Layout::German);
        assert_eq!(probe(System::Linux, &[], &[("/etc/vconsole.conf", "KEYMAP=us\n")]), Layout::Us);
        // a layout the view has no table for is skipped, the language goes on
        assert_eq!(probe(System::Linux, &[("LANG", "sv_SE.UTF-8")], &[("/etc/default/keyboard", "XKBLAYOUT=\"ru\"\n")]), Layout::Nordic);
        // Windows and macOS read nothing from the system: only the language
        let xorg_de = "Option \"XkbLayout\" \"de\"\n";
        assert_eq!(probe(System::Windows, &[("LANG", "fr_FR")], &[("/etc/X11/xorg.conf.d/00-keyboard.conf", xorg_de)]), Layout::French);
        assert_eq!(probe(System::MacOs, &[], &[]), Layout::Us);
    }

    // spec: KEY-065
    #[test]
    fn key_065_the_names_of_xkb_and_of_languages_are_the_layouts_of_the_view() {
        for (xkb, l) in [
            ("us", Layout::Us),
            ("us(intl)", Layout::UsIntl),
            ("gb", Layout::Uk),
            ("de", Layout::German),
            ("ch", Layout::German),
            ("de_CH", Layout::German),
            ("fr", Layout::French),
            ("be", Layout::French),
            ("es", Layout::Spanish),
            ("it", Layout::Italian),
            ("se", Layout::Nordic),
            ("fi", Layout::Nordic),
            ("no", Layout::Nordic),
            ("dk", Layout::Nordic),
        ] {
            assert_eq!(from_xkb(xkb), Some(l), "{xkb}");
        }
        assert_eq!(from_xkb("ru"), None);
        for (loc, l) in [
            ("en_US.UTF-8", Layout::Us),
            ("en_GB", Layout::Uk),
            ("de_AT.UTF-8", Layout::German),
            ("fr_CH", Layout::German),
            ("es_ES", Layout::Spanish),
            ("it_IT", Layout::Italian),
            ("nb_NO", Layout::Nordic),
            ("da_DK", Layout::Nordic),
            ("fi_FI", Layout::Nordic),
        ] {
            assert_eq!(from_locale(loc), Some(l), "{loc}");
        }
        assert_eq!(from_locale("ja_JP"), None);
    }
}
