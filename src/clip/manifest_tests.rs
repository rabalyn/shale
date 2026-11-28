//! The native-messaging host manifests (CLIP-013 to CLIP-015), in a temporary home, for every system.

use super::host::{CHROMIUM_EXTENSION_ID, FIREFOX_EXTENSION_ID};
use super::manifest::{install, manifest_path, manifest_text, remove, sandbox, status, supported, Env, Os, Registry, Sandbox, Status, BROWSERS, HOST_NAME};
use std::collections::HashMap;
use std::io;
use test_dir::TestDir;

#[derive(Default)]
struct FakeRegistry(HashMap<String, String>);

impl Registry for FakeRegistry {
    fn get(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set(&mut self, key: &str, value: &str) -> io::Result<()> {
        self.0.insert(key.into(), value.into());
        Ok(())
    }
    fn delete(&mut self, key: &str) -> io::Result<()> {
        self.0.remove(key);
        Ok(())
    }
}

fn env(dir: &TestDir, os: Os) -> Env {
    Env { os, home: dir.join("home"), exe: dir.join("bin").join("shale"), windows_files: dir.join("appdata/native-messaging") }
}

fn browser(id: &str) -> &'static super::manifest::Browser {
    BROWSERS.iter().find(|b| b.id == id).unwrap()
}

// spec: CLIP-013
#[test]
fn clip_013_every_browser_gets_its_manifest_in_its_own_place_on_every_system() {
    let dir = TestDir::new("clip-manifest-places");
    let want: [(Os, [&str; 6]); 3] = [
        (
            Os::Linux,
            [
                "home/.mozilla/native-messaging-hosts",
                "home/.config/google-chrome/NativeMessagingHosts",
                "home/.config/chromium/NativeMessagingHosts",
                "home/.config/BraveSoftware/Brave-Browser/NativeMessagingHosts",
                "home/.config/microsoft-edge/NativeMessagingHosts",
                "home/.config/vivaldi/NativeMessagingHosts",
            ],
        ),
        (
            Os::Mac,
            [
                "home/Library/Application Support/Mozilla/NativeMessagingHosts",
                "home/Library/Application Support/Google/Chrome/NativeMessagingHosts",
                "home/Library/Application Support/Chromium/NativeMessagingHosts",
                "home/Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts",
                "home/Library/Application Support/Microsoft Edge/NativeMessagingHosts",
                "home/Library/Application Support/Vivaldi/NativeMessagingHosts",
            ],
        ),
        (Os::Windows, ["appdata/native-messaging/firefox", "appdata/native-messaging/chrome", "appdata/native-messaging/chromium", "appdata/native-messaging/brave", "appdata/native-messaging/edge", "appdata/native-messaging/vivaldi"]),
    ];
    for (os, places) in want {
        let env = env(&dir, os);
        for (b, place) in BROWSERS.iter().zip(places) {
            assert_eq!(manifest_path(&env, b), dir.join(place).join(format!("{HOST_NAME}.json")), "{os:?} {}", b.id);
        }
    }
}

// spec: CLIP-013
#[test]
fn clip_013_a_manifest_names_the_program_by_absolute_path_and_lists_only_the_fixed_extension() {
    let dir = TestDir::new("clip-manifest-content");
    for os in [Os::Linux, Os::Mac, Os::Windows] {
        let env = env(&dir, os);
        let mut registry = FakeRegistry::default();
        for b in &BROWSERS {
            if !supported(os, b) {
                continue;
            }
            install(&env, &mut registry, b).unwrap();
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(manifest_path(&env, b)).unwrap()).unwrap();
            let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
            assert_eq!(v["name"], HOST_NAME);
            assert_eq!(v["type"], "stdio");
            assert!(std::path::Path::new(v["path"].as_str().unwrap()).is_absolute(), "{}", v["path"]);
            assert_eq!(v["path"], env.exe.to_string_lossy().as_ref());
            if b.id == "firefox" {
                assert_eq!(v["allowed_extensions"], serde_json::json!([FIREFOX_EXTENSION_ID]), "{os:?}");
                assert!(!keys.contains(&"allowed_origins"));
            } else {
                assert_eq!(v["allowed_origins"], serde_json::json!([format!("chrome-extension://{CHROMIUM_EXTENSION_ID}/")]), "{os:?} {}", b.id);
                assert!(!keys.contains(&"allowed_extensions"));
            }
        }
    }
}

// spec: CLIP-013
#[test]
fn clip_013_on_windows_the_registry_names_the_manifest_and_vivaldi_is_left_to_chrome() {
    let dir = TestDir::new("clip-manifest-registry");
    let env = env(&dir, Os::Windows);
    let mut registry = FakeRegistry::default();
    assert!(!supported(Os::Windows, browser("vivaldi")) && supported(Os::Linux, browser("vivaldi")));
    assert!(install(&env, &mut registry, browser("vivaldi")).is_err());
    install(&env, &mut registry, browser("chrome")).unwrap();
    install(&env, &mut registry, browser("firefox")).unwrap();
    let mut keys: Vec<_> = registry.0.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            (format!("Software\\Google\\Chrome\\NativeMessagingHosts\\{HOST_NAME}"), manifest_path(&env, browser("chrome")).to_string_lossy().into_owned()),
            (format!("Software\\Mozilla\\NativeMessagingHosts\\{HOST_NAME}"), manifest_path(&env, browser("firefox")).to_string_lossy().into_owned()),
        ]
    );
}

// spec: CLIP-014
#[test]
fn clip_014_the_status_follows_install_a_moved_program_and_remove_and_remove_deletes_only_shales_own_files() {
    let dir = TestDir::new("clip-manifest-status");
    for os in [Os::Linux, Os::Windows] {
        let env = env(&dir, os);
        let mut registry = FakeRegistry::default();
        let (chrome, firefox) = (browser("chrome"), browser("firefox"));
        assert_eq!(status(&env, &registry, chrome), Status::NotInstalled);
        install(&env, &mut registry, chrome).unwrap();
        install(&env, &mut registry, firefox).unwrap();
        assert_eq!((status(&env, &registry, chrome), status(&env, &registry, firefox)), (Status::Current, Status::Current));
        // Shale was moved or updated: the manifests name another program
        let moved = Env { exe: dir.join("elsewhere/shale"), ..env_like(&env) };
        assert_eq!(status(&moved, &registry, chrome), Status::Outdated);
        install(&moved, &mut registry, chrome).unwrap();
        assert_eq!(status(&moved, &registry, chrome), Status::Current);
        assert!(std::fs::read_to_string(manifest_path(&env, chrome)).unwrap().contains("elsewhere"));
        // on Windows a manifest that the registry does not name is not current
        if os == Os::Windows {
            registry.0.clear();
            assert_eq!(status(&moved, &registry, chrome), Status::Outdated);
        }
        // remove: only the file of this browser goes
        remove(&moved, &mut registry, chrome).unwrap();
        assert_eq!(status(&moved, &registry, chrome), Status::NotInstalled);
        assert!(manifest_path(&env, firefox).is_file(), "the other browser's manifest stays");
        // a file of another program in the place is never touched, replaced or deleted
        let other = manifest_path(&env, browser("brave"));
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, r#"{"name":"other.host"}"#).unwrap();
        assert_eq!(status(&env, &registry, browser("brave")), Status::Foreign);
        assert!(install(&env, &mut registry, browser("brave")).is_err());
        remove(&env, &mut registry, browser("brave")).unwrap();
        assert_eq!(std::fs::read_to_string(&other).unwrap(), r#"{"name":"other.host"}"#);
        // removing what is not there is not an error
        remove(&env, &mut registry, browser("edge")).unwrap();
    }
}

fn env_like(e: &Env) -> Env {
    Env { os: e.os, home: e.home.clone(), exe: e.exe.clone(), windows_files: e.windows_files.clone() }
}

// spec: CLIP-013
#[test]
fn clip_013_the_text_of_a_manifest_is_the_same_each_time_and_ends_with_a_newline() {
    let dir = TestDir::new("clip-manifest-text");
    let env = env(&dir, Os::Linux);
    let text = manifest_text(&env, browser("chrome"));
    assert_eq!(text, manifest_text(&env, browser("chrome")));
    assert!(text.ends_with("}\n"));
}

// spec: CLIP-015
#[test]
fn clip_015_a_flatpak_or_snap_browser_is_found_by_its_profile_folder_and_says_what_is_possible() {
    let dir = TestDir::new("clip-manifest-sandbox");
    let env = env(&dir, Os::Linux);
    for b in &BROWSERS {
        assert_eq!(sandbox(&env, b), None);
    }
    std::fs::create_dir_all(env.home.join(".var/app/org.mozilla.firefox")).unwrap();
    std::fs::create_dir_all(env.home.join(".var/app/com.google.Chrome")).unwrap();
    std::fs::create_dir_all(env.home.join("snap/chromium")).unwrap();
    std::fs::create_dir_all(env.home.join("snap/firefox")).unwrap();
    assert_eq!(sandbox(&env, browser("firefox")), Some(Sandbox::Flatpak), "a Flatpak is looked for first");
    assert_eq!(sandbox(&env, browser("chrome")), Some(Sandbox::Flatpak));
    assert_eq!(sandbox(&env, browser("chromium")), Some(Sandbox::Snap));
    assert_eq!(sandbox(&env, browser("brave")), None);
    std::fs::remove_dir_all(env.home.join(".var/app/org.mozilla.firefox")).unwrap();
    assert_eq!(sandbox(&env, browser("firefox")), Some(Sandbox::SnapFirefox));
    assert!(Sandbox::Flatpak.words().contains("does not work") && Sandbox::SnapFirefox.words().contains("widget.use-xdg-desktop-portal.native-messaging") && Sandbox::Snap.words().contains("nothing is promised"));
    // only Linux has them
    assert_eq!(sandbox(&Env { os: Os::Mac, ..env_like(&env) }, browser("chromium")), None);
}
