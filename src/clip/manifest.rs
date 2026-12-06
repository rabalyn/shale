//! The native-messaging host manifests of the web clipper (CLIP-013 to CLIP-015): for each browser the person
//! ticks, one small JSON file that tells the browser to start `shale` for the extension, and on Windows one registry
//! value that names the file. The manifests name the running Shale by its absolute path and the extension by its
//! fixed ID, nothing else. Removing deletes only what Shale wrote. Nothing here is the host itself (`host.rs`).

use super::host::{CHROMIUM_EXTENSION_ID, FIREFOX_EXTENSION_ID};
use serde_json::{json, Value};
use std::io;
use std::path::{Path, PathBuf};

/// The name of the host in the manifests and in the browsers' registry keys (lower case letters, digits, `_` and
/// `.`, as native messaging wants).
pub const HOST_NAME: &str = "app.shale.clipper";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    Mac,
    Windows,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

/// How a browser reads its manifest: Firefox lists add-on IDs, the Chromium family origins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Firefox,
    Chromium,
}

/// A browser the manifest can be installed for.
#[derive(Debug, PartialEq, Eq)]
pub struct Browser {
    pub id: &'static str,
    pub name: &'static str,
    pub family: Family,
    /// The folder of a Flatpak install of it, below `~/.var/app/` (CLIP-015).
    flatpak: &'static str,
    /// The folder of a Snap install of it, below `~/snap/` (CLIP-015).
    snap: &'static str,
}

pub const BROWSERS: [Browser; 6] = [
    Browser { id: "firefox", name: "Firefox", family: Family::Firefox, flatpak: "org.mozilla.firefox", snap: "firefox" },
    Browser { id: "chrome", name: "Google Chrome", family: Family::Chromium, flatpak: "com.google.Chrome", snap: "google-chrome" },
    Browser { id: "chromium", name: "Chromium", family: Family::Chromium, flatpak: "org.chromium.Chromium", snap: "chromium" },
    Browser { id: "brave", name: "Brave", family: Family::Chromium, flatpak: "com.brave.Browser", snap: "brave" },
    Browser { id: "edge", name: "Microsoft Edge", family: Family::Chromium, flatpak: "com.microsoft.Edge", snap: "microsoft-edge" },
    Browser { id: "vivaldi", name: "Vivaldi", family: Family::Chromium, flatpak: "com.vivaldi.Vivaldi", snap: "vivaldi" },
];

/// Where things are: the person's home, the program the manifests name, and the folder of the manifest files on
/// Windows (where the browser finds them through the registry). Tests give their own.
pub struct Env {
    pub os: Os,
    pub home: PathBuf,
    pub exe: PathBuf,
    pub windows_files: PathBuf,
}

impl Env {
    /// This computer, this program.
    pub fn current() -> Option<Env> {
        let home = crate::userdirs::home_dir()?;
        let exe = std::env::current_exe().ok()?;
        let windows_files = crate::userdirs::data_dir()?.join("shale").join("native-messaging");
        Some(Env { os: Os::current(), home, exe, windows_files })
    }
}

/// The registry, where Windows browsers look for the manifest (the value of a key per browser and host). A fake in
/// the tests, `reg.exe` on Windows, nothing elsewhere.
pub trait Registry {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&mut self, key: &str, value: &str) -> io::Result<()>;
    fn delete(&mut self, key: &str) -> io::Result<()>;
}

/// The registry of this system.
pub fn system_registry() -> Box<dyn Registry> {
    #[cfg(windows)]
    {
        Box::new(windows::Reg)
    }
    #[cfg(not(windows))]
    {
        Box::new(NoRegistry)
    }
}

/// Where there is no registry: nothing is stored and nothing is found.
#[cfg(not(windows))]
struct NoRegistry;

#[cfg(not(windows))]
impl Registry for NoRegistry {
    fn get(&self, _key: &str) -> Option<String> {
        None
    }
    fn set(&mut self, _key: &str, _value: &str) -> io::Result<()> {
        Ok(())
    }
    fn delete(&mut self, _key: &str) -> io::Result<()> {
        Ok(())
    }
}

/// Whether the manifest can be installed for `browser` on `os`: Vivaldi on Windows reads the entry of Chrome, so
/// the person ticks Chrome there.
pub fn supported(os: Os, browser: &Browser) -> bool {
    !(os == Os::Windows && browser.id == "vivaldi")
}

/// The folder the browser reads manifests from (Windows: the folder of Shale's own files).
fn manifest_dir(env: &Env, browser: &Browser) -> PathBuf {
    let home = &env.home;
    match env.os {
        Os::Windows => env.windows_files.join(browser.id),
        Os::Linux => match browser.id {
            "firefox" => home.join(".mozilla/native-messaging-hosts"),
            "chrome" => home.join(".config/google-chrome/NativeMessagingHosts"),
            "chromium" => home.join(".config/chromium/NativeMessagingHosts"),
            "brave" => home.join(".config/BraveSoftware/Brave-Browser/NativeMessagingHosts"),
            "edge" => home.join(".config/microsoft-edge/NativeMessagingHosts"),
            _ => home.join(".config/vivaldi/NativeMessagingHosts"),
        },
        Os::Mac => {
            let support = home.join("Library/Application Support");
            match browser.id {
                "firefox" => support.join("Mozilla/NativeMessagingHosts"),
                "chrome" => support.join("Google/Chrome/NativeMessagingHosts"),
                "chromium" => support.join("Chromium/NativeMessagingHosts"),
                "brave" => support.join("BraveSoftware/Brave-Browser/NativeMessagingHosts"),
                "edge" => support.join("Microsoft Edge/NativeMessagingHosts"),
                _ => support.join("Vivaldi/NativeMessagingHosts"),
            }
        }
    }
}

/// The manifest file of `browser`.
pub fn manifest_path(env: &Env, browser: &Browser) -> PathBuf {
    manifest_dir(env, browser).join(format!("{HOST_NAME}.json"))
}

/// The registry key of `browser` below `HKEY_CURRENT_USER` (Windows only).
fn registry_key(browser: &Browser) -> String {
    let base = match browser.id {
        "firefox" => "Software\\Mozilla",
        "chrome" => "Software\\Google\\Chrome",
        "chromium" => "Software\\Chromium",
        "brave" => "Software\\BraveSoftware\\Brave-Browser",
        "edge" => "Software\\Microsoft\\Edge",
        _ => "Software\\Google\\Chrome",
    };
    format!("{base}\\NativeMessagingHosts\\{HOST_NAME}")
}

/// The text of the manifest for `browser`: the host's name, the program by absolute path, `stdio`, and the one
/// extension that may start it, by its fixed ID (CLIP-013, CLIP-002).
pub fn manifest_text(env: &Env, browser: &Browser) -> String {
    let mut manifest = json!({
        "name": HOST_NAME,
        "description": "Shale web clipper: hands saved web pages to Shale",
        "path": env.exe.to_string_lossy(),
        "type": "stdio",
    });
    match browser.family {
        Family::Firefox => manifest["allowed_extensions"] = json!([FIREFOX_EXTENSION_ID]),
        Family::Chromium => manifest["allowed_origins"] = json!([format!("chrome-extension://{CHROMIUM_EXTENSION_ID}/")]),
    }
    let mut text = serde_json::to_string_pretty(&manifest).unwrap_or_default();
    text.push('\n');
    text
}

/// What is on this computer for a browser (CLIP-014).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NotInstalled,
    /// The manifest is Shale's, names this program and the registry (Windows) names the manifest.
    Current,
    /// A manifest of Shale's, but for another program or extension, or the registry does not name it (a moved or
    /// updated Shale): installing again makes it current.
    Outdated,
    /// A file is there that Shale did not write; it is left alone.
    Foreign,
}

/// Whether the text is a manifest of this host, that is one that Shale wrote.
fn is_ours(text: &str) -> bool {
    serde_json::from_str::<Value>(text).is_ok_and(|v| v.get("name").and_then(Value::as_str) == Some(HOST_NAME))
}

pub fn status(env: &Env, registry: &dyn Registry, browser: &Browser) -> Status {
    let path = manifest_path(env, browser);
    let Ok(text) = crate::fsutil::read_to_string(&path) else { return Status::NotInstalled };
    if !is_ours(&text) {
        return Status::Foreign;
    }
    let named = env.os != Os::Windows || registry.get(&registry_key(browser)).is_some_and(|v| Path::new(&v) == path);
    if text == manifest_text(env, browser) && named {
        Status::Current
    } else {
        Status::Outdated
    }
}

/// Write the manifest (and on Windows name it in the registry), for `browser` only. A file that Shale did not write
/// is not replaced.
pub fn install(env: &Env, registry: &mut dyn Registry, browser: &Browser) -> io::Result<()> {
    if !supported(env.os, browser) {
        return Err(io::Error::other(format!("{} reads the entry of Chrome on Windows: tick Chrome", browser.name)));
    }
    if status(env, registry, browser) == Status::Foreign {
        return Err(io::Error::other(format!("{} has a file of another program in the place of the manifest; it is left as it is", browser.name)));
    }
    let path = manifest_path(env, browser);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::fsutil::write_atomic_follow(&path, manifest_text(env, browser).as_bytes())?;
    if env.os == Os::Windows {
        registry.set(&registry_key(browser), &path.to_string_lossy())?;
    }
    Ok(())
}

/// Delete what Shale wrote for `browser`: its manifest file when it is Shale's, and on Windows the registry value
/// when it names that file (CLIP-014).
pub fn remove(env: &Env, registry: &mut dyn Registry, browser: &Browser) -> io::Result<()> {
    let path = manifest_path(env, browser);
    if crate::fsutil::read_to_string(&path).is_ok_and(|t| is_ours(&t)) {
        std::fs::remove_file(&path)?;
    }
    if env.os == Os::Windows && supported(env.os, browser) {
        let key = registry_key(browser);
        if registry.get(&key).is_some_and(|v| Path::new(&v) == path) {
            registry.delete(&key)?;
        }
    }
    Ok(())
}

/// What the setting says next to a browser that comes in a package with its own walls (CLIP-015, CLIP-070).
#[derive(Debug, PartialEq, Eq)]
pub enum Sandbox {
    /// A Flatpak browser cannot reach a host outside its sandbox (Mozilla bug 1955255).
    Flatpak,
    /// Firefox as a Snap can, through the XDG WebExtensions portal, when its preference is on.
    SnapFirefox,
    /// Another Snap browser: not tested, nothing is promised.
    Snap,
}

impl Sandbox {
    pub fn words(&self) -> &'static str {
        match self {
            Sandbox::Flatpak => "A Flatpak browser cannot reach programs outside its sandbox, so the clipper does not work with it; the manifest is written but this is not claimed to work.",
            Sandbox::SnapFirefox => "Firefox as a Snap can reach Shale through the desktop portal: turn on widget.use-xdg-desktop-portal.native-messaging in about:config, then restart Firefox.",
            Sandbox::Snap => "A Snap browser is not tested with the clipper; nothing is promised for it.",
        }
    }
}

/// The package a browser of this home comes in, when it is a Flatpak or a Snap (Linux only).
pub fn sandbox(env: &Env, browser: &Browser) -> Option<Sandbox> {
    if env.os != Os::Linux {
        return None;
    }
    if env.home.join(".var/app").join(browser.flatpak).is_dir() {
        return Some(Sandbox::Flatpak);
    }
    if env.home.join("snap").join(browser.snap).is_dir() {
        return Some(if browser.family == Family::Firefox { Sandbox::SnapFirefox } else { Sandbox::Snap });
    }
    None
}

#[cfg(windows)]
mod windows {
    //! The registry of Windows through `reg.exe`: a value `(Default)` of a key below `HKEY_CURRENT_USER`.
    use super::Registry;
    use std::io;

    pub struct Reg;

    fn full(key: &str) -> String {
        format!("HKCU\\{key}")
    }

    impl Registry for Reg {
        fn get(&self, key: &str) -> Option<String> {
            let out = crate::program::unconfined("reg", crate::program::Why::SystemSetting).args(["query", &full(key), "/ve"]).output().ok()?;
            let text = String::from_utf8_lossy(&out.stdout);
            let line = text.lines().find(|l| l.contains("REG_SZ"))?;
            line.split("REG_SZ").nth(1).map(|v| v.trim().to_string())
        }

        fn set(&mut self, key: &str, value: &str) -> io::Result<()> {
            let status = crate::program::unconfined("reg", crate::program::Why::SystemSetting).args(["add", &full(key), "/ve", "/t", "REG_SZ", "/d", value, "/f"]).status()?;
            status.success().then_some(()).ok_or_else(|| io::Error::other("the registry could not be changed"))
        }

        fn delete(&mut self, key: &str) -> io::Result<()> {
            let status = crate::program::unconfined("reg", crate::program::Why::SystemSetting).args(["delete", &full(key), "/f"]).status()?;
            status.success().then_some(()).ok_or_else(|| io::Error::other("the registry could not be changed"))
        }
    }
}
