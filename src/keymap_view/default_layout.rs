//! The layout the keymap view starts with (KEY-066, KEY-068, rabalyn/shale#896, #899): read from the system
//! where that is reliable, else from the language of the system, else US. Reading it costs a few small files, a
//! registry value and some variables, once per run, and starts no program.
//!
//! * **Linux**: `XKB_DEFAULT_LAYOUT` (set for a Wayland compositor), the `LayoutList` of KDE's
//!   `~/.config/kxkbrc`, the first `xkb` input source of GNOME's dconf file (`~/.config/dconf/user`), the
//!   `XkbLayout` of `/etc/X11/xorg.conf.d/00-keyboard.conf`, the `XKBLAYOUT` of `/etc/default/keyboard` and
//!   the `KEYMAP` of `/etc/vconsole.conf`; the first one that names a layout of the view counts, the first of
//!   several layouts (`de,us`) is the one the session starts with.
//! * **Windows**: the first layout of `HKEY_CURRENT_USER\Keyboard Layout\Preload` (`00000407`).
//! * **macOS**: the current input source of `~/Library/Preferences/com.apple.HIToolbox.plist`.
//! * **The live layout** (KEY-071): the layout the user has switched to, asked of the session on Windows and
//!   macOS and read from GNOME's most recently used input sources; `Follower` asks again every second.
//! * **The language**: `LC_ALL`, `LC_MESSAGES`, `LANG`, such as `de_CH.UTF-8`.

use super::input_source;
use super::layouts::Layout;
use super::model::System;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// What the lookup reads: a variable, a text file, a binary file and a registry value, by name (the tests give
/// them from a table).
pub struct Probe<'a> {
    pub system: System,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub file: &'a dyn Fn(&str) -> Option<String>,
    /// A small binary file (a property list, a dconf database).
    pub bin: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// A string value of the registry of the current user: the key and the name of the value.
    pub registry: &'a dyn Fn(&str, &str) -> Option<String>,
    /// What the running session says the layout is right now (KEY-071): on Windows the keyboard layout id, on
    /// macOS the id of the input source; none where the session cannot be asked.
    pub live: &'a dyn Fn() -> Option<String>,
}

/// The layout of an XKB name (`de`, `de_CH`, `fr(oss)`, `gb`, `se`, `us(intl)`, `es`, `de-latin1`).
pub fn from_xkb(name: &str) -> Option<Layout> {
    let name = name.trim().trim_matches('"').trim();
    let base = name.split(['(', ':', '+']).next().unwrap_or(name);
    // `us(intl)` of XKB and `us+intl` of GNOME
    let variant = name.split_once(['(', '+']).map(|(_, v)| v.trim_end_matches(')')).unwrap_or("");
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

/// A file below the user's configuration folder (`$XDG_CONFIG_HOME`, else `~/.config`).
fn config_file(p: &Probe, rel: &[&str]) -> Option<String> {
    let base = (p.env)("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| (p.env)("HOME").filter(|v| !v.is_empty()).map(|h| PathBuf::from(h).join(".config")))?;
    Some(rel.iter().fold(base, |path, part| path.join(part)).to_string_lossy().into_owned())
}

/// The layout of the variable of a compositor, else of KDE's `LayoutList`: the sources that come before GNOME's.
fn linux_front(p: &Probe) -> Option<Layout> {
    if let Some(l) = (p.env)("XKB_DEFAULT_LAYOUT").and_then(|v| first_of(&v)) {
        return Some(l);
    }
    config_file(p, &["kxkbrc"]).and_then(|f| (p.file)(&f)).and_then(|t| value_in(&t, "LayoutList")).and_then(|v| first_of(&v))
}

/// The first `xkb` input source of GNOME's dconf database (KEY-072): with `live` the one the user switched to last.
fn gnome_layout(p: &Probe, live: bool) -> Option<Layout> {
    config_file(p, &["dconf", "user"]).and_then(|f| (p.bin)(&f)).and_then(|b| input_source::gnome_source(&b, live)).and_then(|v| from_xkb(&v))
}

/// The layout of a Linux session (see the module).
fn from_linux(p: &Probe) -> Option<Layout> {
    // the compositor's variable and KDE's settings come before GNOME's
    let front = linux_front(p);
    let gnome = || gnome_layout(p, false);
    let x11 = || (p.file)("/etc/X11/xorg.conf.d/00-keyboard.conf").and_then(|t| value_in(&t, "XkbLayout")).and_then(|v| first_of(&v));
    let debian = || (p.file)("/etc/default/keyboard").and_then(|t| value_in(&t, "XKBLAYOUT")).and_then(|v| first_of(&v));
    let console = || (p.file)("/etc/vconsole.conf").and_then(|t| value_in(&t, "KEYMAP")).and_then(|v| from_xkb(&v));
    front.or_else(gnome).or_else(x11).or_else(debian).or_else(console)
}

/// The layout the system has, where reading it is reliable (see the module).
pub fn from_system(p: &Probe) -> Option<Layout> {
    match p.system {
        System::Linux => from_linux(p),
        System::Windows => (p.registry)(r"Keyboard Layout\Preload", "1").and_then(|v| input_source::from_klid(&v)),
        System::MacOs => {
            let home = (p.env)("HOME").filter(|v| !v.is_empty())?;
            let plist = [home.as_str(), "Library", "Preferences", "com.apple.HIToolbox.plist"].iter().collect::<PathBuf>();
            (p.bin)(&plist.to_string_lossy()).and_then(|b| input_source::mac_input_source(&b)).and_then(|v| input_source::from_mac(&v))
        }
    }
}

/// The layout the user has switched to, where the session can tell (KEY-071): Windows and macOS ask it, GNOME keeps
/// it in its most recently used input sources (not when the compositor's variable or KDE's settings name a layout,
/// as in `from_linux`: a stale dconf file of another desktop is not a reason to change layout).
pub fn live_with(p: &Probe) -> Option<Layout> {
    match p.system {
        System::Linux => linux_front(p).is_none().then(|| gnome_layout(p, true)).flatten(),
        System::Windows => (p.live)().and_then(|v| input_source::from_klid(&v)),
        System::MacOs => (p.live)().and_then(|v| input_source::from_mac(&v)),
    }
}

/// The layout of the language of the system.
pub fn from_language(p: &Probe) -> Option<Layout> {
    ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(|v| (p.env)(v).filter(|v| !v.is_empty() && v != "C" && v != "POSIX")).and_then(|v| from_locale(&v))
}

/// The default layout: the system's, else the language's, else US.
pub fn default_with(p: &Probe) -> Layout {
    from_system(p).or_else(|| from_language(p)).unwrap_or(Layout::Us)
}

/// A string value of `HKEY_CURRENT_USER`.
#[cfg(windows)]
fn registry_value(key: &str, name: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (key, name) = (wide(key), wide(name));
    let mut buf = [0u16; 64];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: NUL-terminated names; `buf` is `size` bytes
    let code = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size) };
    if code != ERROR_SUCCESS {
        return None;
    }
    let units = (size as usize / 2).min(buf.len());
    String::from_utf16(&buf[..units]).ok().map(|s| s.trim_end_matches('\0').to_string())
}

/// No registry: Linux and macOS.
#[cfg(not(windows))]
fn registry_value(_key: &str, _name: &str) -> Option<String> {
    None
}

/// Runs `f` with a probe of this machine.
fn on_machine<R>(f: impl FnOnce(&Probe) -> R) -> R {
    let env = |k: &str| std::env::var(k).ok();
    // a small file only: the text files are a few lines, a dconf database or a property list some KB
    let file = |path: &str| crate::fsutil::read_small_to_string(path, 16 * 1024);
    let bin = |path: &str| crate::fsutil::read_small(path, 1024 * 1024);
    f(&Probe { system: System::running(), env: &env, file: &file, bin: &bin, registry: &registry_value, live: &super::live_source::live_source })
}

/// The default layout of this machine, read once.
pub fn default_layout() -> Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    *LAYOUT.get_or_init(|| on_machine(default_with))
}

/// How often the live layout is asked.
const FOLLOW_EVERY: Duration = Duration::from_secs(1);

/// The default layout while the program runs (KEY-071): the layout the user has switched to if the session can say
/// it, else the one of `default_layout` (read once at the start). Asked once a second, not every frame.
pub struct Follower {
    base: Layout,
    asked: Option<Instant>,
    current: Layout,
}

impl Follower {
    pub fn new(base: Layout) -> Self {
        Follower { base, asked: None, current: base }
    }

    /// The layout at `now`, asking `read` (the live layout) when the last question is a second old.
    pub fn poll_with(&mut self, now: Instant, read: &dyn Fn() -> Option<Layout>) -> Layout {
        if self.asked.is_none_or(|at| now.saturating_duration_since(at) >= FOLLOW_EVERY) {
            self.asked = Some(now);
            self.current = read().unwrap_or(self.base);
        }
        self.current
    }

    /// The layout at `now`, asking this machine.
    pub fn poll(&mut self, now: Instant) -> Layout {
        self.poll_with(now, &|| on_machine(live_with))
    }
}

#[cfg(test)]
mod tests {
    use super::super::input_source::testdata;
    use super::*;
    use std::collections::HashMap;

    const SOURCES: &str = "/org/gnome/desktop/input-sources/sources";
    const MRU: &str = "/org/gnome/desktop/input-sources/mru-sources";

    /// A fake machine: variables, text files, binary files and registry values by name.
    #[derive(Default)]
    struct Fake {
        env: Vec<(&'static str, &'static str)>,
        files: Vec<(String, &'static str)>,
        bins: Vec<(String, Vec<u8>)>,
        registry: Vec<(&'static str, &'static str, &'static str)>,
        live: Option<&'static str>,
    }

    impl Fake {
        fn probe_with<R>(&self, system: System, f: impl FnOnce(&Probe) -> R) -> R {
            let env: HashMap<String, String> = self.env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            let files: HashMap<String, String> = self.files.iter().map(|(k, v)| (k.clone(), v.to_string())).collect();
            let bins: HashMap<String, Vec<u8>> = self.bins.iter().cloned().collect();
            let registry = |key: &str, name: &str| self.registry.iter().find(|(k, n, _)| *k == key && *n == name).map(|(_, _, v)| v.to_string());
            let live = || self.live.map(str::to_string);
            f(&Probe { system, env: &|k| env.get(k).cloned(), file: &|k| files.get(k).cloned(), bin: &|k| bins.get(k).cloned(), registry: &registry, live: &live })
        }

        fn layout(&self, system: System) -> Layout {
            self.probe_with(system, default_with)
        }

        fn live_layout(&self, system: System) -> Option<Layout> {
            self.probe_with(system, live_with)
        }
    }

    fn probe(system: System, env: &[(&'static str, &'static str)], files: &[(&str, &'static str)]) -> Layout {
        Fake { env: env.to_vec(), files: files.iter().map(|(k, v)| (k.to_string(), *v)).collect(), ..Fake::default() }.layout(system)
    }

    /// The path of a file below `~/.config` of `/home/u`, as the lookup builds it.
    fn config(parts: &[&str]) -> String {
        parts.iter().fold(std::path::Path::new("/home/u").join(".config"), |p, part| p.join(part)).to_string_lossy().into_owned()
    }

    // spec: KEY-066
    #[test]
    fn key_066_the_default_layout_is_the_systems_then_the_languages_then_us() {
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

    // spec: KEY-066
    #[test]
    fn key_066_the_names_of_xkb_and_of_languages_are_the_layouts_of_the_view() {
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

    // spec: KEY-068
    #[test]
    fn key_068_windows_reads_the_first_preloaded_keyboard_layout_and_falls_back_to_the_language() {
        let preload = r"Keyboard Layout\Preload";
        let de = Fake { registry: vec![(preload, "1", "00000407"), (preload, "2", "00000409")], env: vec![("LANG", "fr_FR")], ..Fake::default() };
        assert_eq!(de.layout(System::Windows), Layout::German, "the registry wins over the language, the first layout counts");
        let intl = Fake { registry: vec![(preload, "1", "00020409")], ..Fake::default() };
        assert_eq!(intl.layout(System::Windows), Layout::UsIntl);
        // no value, or a layout the view has no table for: the language
        let none = Fake { env: vec![("LANG", "es_ES.UTF-8")], ..Fake::default() };
        assert_eq!(none.layout(System::Windows), Layout::Spanish);
        let russian = Fake { registry: vec![(preload, "1", "00000419")], env: vec![("LANG", "it_IT")], ..Fake::default() };
        assert_eq!(russian.layout(System::Windows), Layout::Italian);
        // the registry is not read on the other systems
        assert_eq!(de.layout(System::Linux), Layout::French);
    }

    // spec: KEY-068
    #[test]
    fn key_068_macos_reads_the_current_input_source_of_the_hitoolbox_plist() {
        let plist = ["/Users/u", "Library", "Preferences", "com.apple.HIToolbox.plist"].iter().collect::<std::path::PathBuf>().to_string_lossy().into_owned();
        let xml = |name: &str| format!("<plist><dict><key>AppleCurrentKeyboardLayoutInputSourceID</key><string>com.apple.keylayout.{name}</string></dict></plist>").into_bytes();
        let mac = |bytes: Vec<u8>| Fake { env: vec![("HOME", "/Users/u"), ("LANG", "fr_FR.UTF-8")], bins: vec![(plist.clone(), bytes)], ..Fake::default() }.layout(System::MacOs);
        assert_eq!(mac(xml("German")), Layout::German, "the plist wins over the language");
        assert_eq!(mac(xml("USInternational-PC")), Layout::UsIntl);
        assert_eq!(mac(xml("Russian")), Layout::French, "no table for it: the language");
        assert_eq!(mac(b"not a plist".to_vec()), Layout::French);
        // no home folder, no file: the language
        assert_eq!(Fake { env: vec![("LANG", "it_IT")], ..Fake::default() }.layout(System::MacOs), Layout::Italian);
        assert_eq!(Fake { env: vec![("HOME", "/Users/u"), ("LANG", "it_IT")], ..Fake::default() }.layout(System::MacOs), Layout::Italian);
    }

    // spec: KEY-068
    #[test]
    fn key_068_kde_and_gnome_sessions_are_read_from_their_own_settings_before_the_system_files() {
        let xorg = "Option \"XkbLayout\" \"fr\"\n";
        let system = ("/etc/X11/xorg.conf.d/00-keyboard.conf".to_string(), xorg);
        // KDE: the first of the LayoutList of kxkbrc
        let kde = Fake { env: vec![("HOME", "/home/u")], files: vec![(config(&["kxkbrc"]), "[Layout]\nLayoutList=ch,us\nUse=true\n"), system.clone()], ..Fake::default() };
        assert_eq!(kde.layout(System::Linux), Layout::German);
        // XDG_CONFIG_HOME moves the folder
        let moved = Fake { env: vec![("HOME", "/home/u"), ("XDG_CONFIG_HOME", "/home/u/.cfg")], files: vec![(config(&["kxkbrc"]), "LayoutList=es\n"), system.clone()], ..Fake::default() };
        assert_eq!(moved.layout(System::Linux), Layout::French, "a kxkbrc in the wrong folder is not read");
        let moved = Fake { env: vec![("XDG_CONFIG_HOME", "/home/u/.cfg")], files: vec![(std::path::Path::new("/home/u/.cfg").join("kxkbrc").to_string_lossy().into_owned(), "LayoutList=es\n")], ..Fake::default() };
        assert_eq!(moved.layout(System::Linux), Layout::Spanish);
        // GNOME: the first xkb input source of the dconf file, a variant after a plus sign
        let dconf = testdata::dconf(&[(SOURCES, &[("xkb", "us+intl")])]);
        let gnome = Fake { env: vec![("HOME", "/home/u")], bins: vec![(config(&["dconf", "user"]), dconf)], files: vec![system.clone()], ..Fake::default() };
        assert_eq!(gnome.layout(System::Linux), Layout::UsIntl);
        // the variable of a compositor is read before both, and a desktop with no layout of the view goes on to the files
        let both = Fake { env: vec![("HOME", "/home/u"), ("XKB_DEFAULT_LAYOUT", "it")], files: vec![(config(&["kxkbrc"]), "LayoutList=de\n")], ..Fake::default() };
        assert_eq!(both.layout(System::Linux), Layout::Italian);
        let russian = Fake { env: vec![("HOME", "/home/u")], files: vec![(config(&["kxkbrc"]), "LayoutList=ru\n"), system], ..Fake::default() };
        assert_eq!(russian.layout(System::Linux), Layout::French);
        // no HOME: no desktop file is looked for
        assert_eq!(Fake { files: vec![(config(&["kxkbrc"]), "LayoutList=de\n")], ..Fake::default() }.layout(System::Linux), Layout::Us);
        // the plus sign of GNOME is a variant of the layout
        assert_eq!(from_xkb("de+nodeadkeys"), Some(Layout::German));
        assert_eq!(from_xkb("us+altgr-intl"), Some(Layout::UsIntl));
        assert_eq!(from_xkb("us+dvorak"), Some(Layout::Us));
    }

    // spec: KEY-071
    #[test]
    fn key_071_windows_and_macos_ask_the_session_and_the_registry_or_plist_is_only_the_start() {
        let preload = r"Keyboard Layout\Preload";
        let win = Fake { registry: vec![(preload, "1", "00000407")], live: Some("0000040C"), ..Fake::default() };
        assert_eq!(win.layout(System::Windows), Layout::German, "the configured layout does not look at the session");
        assert_eq!(win.live_layout(System::Windows), Some(Layout::French), "the layout switched to wins");
        assert_eq!(Fake { live: Some("00020409"), ..Fake::default() }.live_layout(System::Windows), Some(Layout::UsIntl));
        assert_eq!(Fake { live: Some("00000419"), ..Fake::default() }.live_layout(System::Windows), None, "Russian has no table");
        assert_eq!(Fake::default().live_layout(System::Windows), None);
        let mac = Fake { live: Some("com.apple.keylayout.Italian"), ..Fake::default() };
        assert_eq!(mac.live_layout(System::MacOs), Some(Layout::Italian));
        assert_eq!(Fake { live: Some("com.apple.keylayout.Russian"), ..Fake::default() }.live_layout(System::MacOs), None);
        // the answer of one system is not read on another
        assert_eq!(win.live_layout(System::Linux), None);
        assert_eq!(mac.live_layout(System::Linux), None);
    }

    // spec: KEY-072
    #[test]
    fn key_072_gnome_follows_its_most_recently_used_source_unless_another_desktop_names_a_layout() {
        let dconf = testdata::dconf(&[(SOURCES, &[("xkb", "de"), ("xkb", "us")]), (MRU, &[("xkb", "us"), ("xkb", "de")])]);
        let gnome = Fake { env: vec![("HOME", "/home/u")], bins: vec![(config(&["dconf", "user"]), dconf)], ..Fake::default() };
        assert_eq!(gnome.layout(System::Linux), Layout::German, "the default is the configured source");
        assert_eq!(gnome.live_layout(System::Linux), Some(Layout::Us), "the live layout is the one used last");
        // the variable of a compositor or KDE's list names a layout: the dconf file of another desktop is not read
        let var = Fake { env: vec![("HOME", "/home/u"), ("XKB_DEFAULT_LAYOUT", "fr")], bins: gnome.bins.clone(), ..Fake::default() };
        assert_eq!(var.live_layout(System::Linux), None);
        let kde = Fake { env: vec![("HOME", "/home/u")], files: vec![(config(&["kxkbrc"]), "LayoutList=it\n")], bins: gnome.bins.clone(), ..Fake::default() };
        assert_eq!(kde.live_layout(System::Linux), None);
        assert_eq!(kde.layout(System::Linux), Layout::Italian);
        // no file, no home, a source with no layout of the view
        assert_eq!(Fake::default().live_layout(System::Linux), None);
        let russian = Fake { env: vec![("HOME", "/home/u")], bins: vec![(config(&["dconf", "user"]), testdata::dconf(&[(MRU, &[("xkb", "ru")])]))], ..Fake::default() };
        assert_eq!(russian.live_layout(System::Linux), None);
    }

    // spec: KEY-071
    #[test]
    fn key_071_the_follower_asks_once_a_second_and_falls_back_to_the_start_layout() {
        use std::cell::Cell;
        let t0 = Instant::now();
        let asked = Cell::new(0);
        let answer = Cell::new(Some(Layout::French));
        let read = || {
            asked.set(asked.get() + 1);
            answer.get()
        };
        let mut f = Follower::new(Layout::German);
        assert_eq!(f.poll_with(t0, &read), Layout::French, "the first poll asks at once");
        answer.set(Some(Layout::Italian));
        assert_eq!(f.poll_with(t0 + Duration::from_millis(900), &read), Layout::French, "within the second: the last answer");
        assert_eq!(asked.get(), 1);
        assert_eq!(f.poll_with(t0 + Duration::from_millis(1000), &read), Layout::Italian, "a second later: asked again");
        answer.set(None);
        assert_eq!(f.poll_with(t0 + Duration::from_secs(5), &read), Layout::German, "no answer: the layout the program started with");
        assert_eq!(asked.get(), 3);
        // a clock that goes back keeps the last answer rather than panicking
        assert_eq!(f.poll_with(t0, &read), Layout::German);
    }
}
