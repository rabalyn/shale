//! Start Shale when the user logs in (CFG-090, #754): a setting of the window that adds or removes
//! the entry the system looks at at login. The system is the truth, not the settings file: the
//! checkbox reads the entry, so a user who removes it by hand (or a package that does) sees it off.
//!
//! - **Linux:** `~/.config/autostart/shale.desktop` (XDG Autostart, honoured by GNOME, KDE, Xfce and
//!   the others).
//! - **macOS:** a LaunchAgent, `~/Library/LaunchAgents/io.github.rabalyn.shale.plist` with `RunAtLoad`.
//! - **Windows:** the value `Shale` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//! - **Flatpak:** not offered (the portal `org.freedesktop.portal.Background` needs D-Bus; later).
//!
//! What is started is the program of this run (the AppImage file for an AppImage), without an
//! argument: the window opens the vault opened last as it does for a double click (VAULT-006).

use std::path::{Path, PathBuf};

/// Why the setting is not offered here; `None`: it is.
pub fn unavailable() -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    if Path::new("/.flatpak-info").exists() {
        return Some("Not available in Flatpak yet: add Shale to the start-up programs of your desktop instead.");
    }
    None
}

/// The program that a login starts: the AppImage file when Shale runs from one, else this program.
fn program() -> Result<PathBuf, String> {
    if let Some(appimage) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_absolute() && p.is_file()) {
        return Ok(appimage);
    }
    std::env::current_exe().map_err(|e| format!("the path of Shale is not known: {e}"))
}

/// Is Shale started at login?
pub fn is_enabled() -> bool {
    imp::is_enabled()
}

/// Turn the start at login on or off.
pub fn set(on: bool) -> Result<(), String> {
    if on {
        if let Some(why) = unavailable() {
            return Err(why.to_string());
        }
        imp::enable(&program()?)
    } else {
        imp::disable()
    }
}

#[cfg(unix)]
mod imp {
    use super::{Path, PathBuf};

    /// Where the entry is: a LaunchAgent on macOS, an XDG autostart file elsewhere.
    pub fn entry_path() -> Option<PathBuf> {
        if cfg!(target_os = "macos") {
            crate::userdirs::home_dir().map(|h| h.join("Library/LaunchAgents/io.github.rabalyn.shale.plist"))
        } else {
            crate::userdirs::config_dir().map(|c| c.join("autostart/shale.desktop"))
        }
    }

    /// A string as the `Exec` key of a desktop entry wants a program path: quoted, with `"`, `` ` ``, `$` and `\`
    /// escaped and `%` doubled.
    fn exec_quoted(path: &Path) -> String {
        let mut s = String::from("\"");
        for c in path.to_string_lossy().chars() {
            match c {
                '"' | '`' | '$' | '\\' => {
                    s.push('\\');
                    s.push(c);
                }
                '%' => s.push_str("%%"),
                c => s.push(c),
            }
        }
        s.push('"');
        s
    }

    fn xml_escaped(text: &str) -> String {
        text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }

    /// The content of the entry that starts `exe`.
    pub fn entry_text(exe: &Path) -> String {
        if cfg!(target_os = "macos") {
            let program = xml_escaped(&exe.to_string_lossy());
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Label</key>\n\t<string>io.github.rabalyn.shale</string>\n\t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{program}</string>\n\t</array>\n\t<key>RunAtLoad</key>\n\t<true/>\n\t<key>ProcessType</key>\n\t<string>Interactive</string>\n</dict>\n</plist>\n"
            )
        } else {
            format!("[Desktop Entry]\nType=Application\nName=Shale\nComment=Notes\nExec={}\nIcon=shale\nTerminal=false\nX-GNOME-Autostart-enabled=true\n", exec_quoted(exe))
        }
    }

    pub fn is_enabled() -> bool {
        entry_path().is_some_and(|p| enabled_at(&p))
    }

    /// An entry that is there and is not switched off by a `Hidden=true` (what a desktop's own settings write).
    pub fn enabled_at(path: &Path) -> bool {
        crate::fsutil::read_to_string(path).is_ok_and(|t| !t.lines().any(|l| l.trim() == "Hidden=true"))
    }

    pub fn enable(exe: &Path) -> Result<(), String> {
        let path = entry_path().ok_or("the folder for the start-up entry is not known")?;
        enable_at(&path, exe)
    }

    pub fn enable_at(path: &Path, exe: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        crate::fsutil::write_atomic_follow(path, entry_text(exe).as_bytes()).map_err(|e| e.to_string())
    }

    pub fn disable() -> Result<(), String> {
        entry_path().map_or(Ok(()), |p| disable_at(&p))
    }

    pub fn disable_at(path: &Path) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        // spec: CFG-090
        #[test]
        fn cfg_090_the_entry_starts_the_program_and_is_quoted_for_its_format() {
            let text = entry_text(Path::new("/opt/My Apps/shale 100%/shale"));
            if cfg!(target_os = "macos") {
                assert!(text.contains("<string>/opt/My Apps/shale 100%/shale</string>") && text.contains("<key>RunAtLoad</key>\n\t<true/>"), "{text}");
                assert!(entry_text(Path::new("/a&b/<x>")).contains("/a&amp;b/&lt;x&gt;"));
            } else {
                assert!(text.starts_with("[Desktop Entry]\nType=Application\n") && text.contains("\nExec=\"/opt/My Apps/shale 100%%/shale\"\n"), "{text}");
                assert!(entry_text(Path::new("/a\"b$c`d\\e")).contains("Exec=\"/a\\\"b\\$c\\`d\\\\e\""));
            }
        }

        // spec: CFG-090
        #[test]
        fn cfg_090_the_entry_is_made_found_hidden_by_a_desktop_and_removed() {
            let d = test_dir::TestDir::new("autostart-entry");
            let path = d.join("autostart/shale.desktop");
            assert!(!enabled_at(&path));
            enable_at(&path, Path::new("/usr/bin/shale")).unwrap();
            assert!(enabled_at(&path));
            // the same again changes nothing
            enable_at(&path, Path::new("/usr/bin/shale")).unwrap();
            // a desktop's own switch writes Hidden=true into the entry
            std::fs::write(&path, "[Desktop Entry]\nHidden=true\n").unwrap();
            assert!(!enabled_at(&path));
            enable_at(&path, Path::new("/usr/bin/shale")).unwrap();
            assert!(enabled_at(&path), "turning it on again rewrites the entry");
            disable_at(&path).unwrap();
            assert!(!enabled_at(&path) && !path.exists());
            disable_at(&path).unwrap();
        }

        // spec: CFG-090
        #[test]
        fn cfg_090_the_setting_uses_the_folders_of_the_user_and_the_current_program() {
            // (the test folders of `userdirs`: never the real ones)
            assert!(!is_enabled());
            super::super::set(true).unwrap();
            assert!(is_enabled());
            let text = crate::fsutil::read_to_string(entry_path().unwrap()).unwrap();
            assert!(text.contains(&std::env::current_exe().unwrap().to_string_lossy().into_owned()), "{text}");
            super::super::set(false).unwrap();
            assert!(!is_enabled());
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::Path;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};

    pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Shale";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    pub fn is_enabled() -> bool {
        enabled_in(RUN_KEY)
    }

    pub fn enabled_in(key: &str) -> bool {
        let (key, name) = (wide(key), wide(NAME));
        let mut size = 0u32;
        // SAFETY: NUL-terminated names; with no buffer the call only reports the size
        unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) == ERROR_SUCCESS }
    }

    pub fn enable(exe: &Path) -> Result<(), String> {
        enable_in(RUN_KEY, exe)
    }

    /// The value is the quoted path of the program: a path with a space needs it.
    pub fn enable_in(key: &str, exe: &Path) -> Result<(), String> {
        let (key, name) = (wide(key), wide(NAME));
        let value = wide(&format!("\"{}\"", exe.display()));
        let bytes = u32::try_from(value.len() * 2).map_err(|_| "the path is too long".to_string())?;
        // SAFETY: NUL-terminated names; `value` holds `bytes` bytes
        let code = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), bytes) };
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("the start-up entry could not be written: {}", std::io::Error::from_raw_os_error(code as i32)))
        }
    }

    pub fn disable() -> Result<(), String> {
        disable_in(RUN_KEY)
    }

    pub fn disable_in(key: &str) -> Result<(), String> {
        let (key, name) = (wide(key), wide(NAME));
        // SAFETY: NUL-terminated names
        let code = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        if code == ERROR_SUCCESS || code == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("the start-up entry could not be removed: {}", std::io::Error::from_raw_os_error(code as i32)))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::System::Registry::RegDeleteKeyW;

        // spec: CFG-090
        #[test]
        fn cfg_090_the_run_value_is_made_found_and_removed_in_a_key_of_a_test() {
            let key = format!(r"Software\ShaleTest\autostart-{}", crate::instance::socket::name_hash(std::thread::current().name().unwrap_or("t")));
            let exe = Path::new(r"C:\Program Files\Shale\shale.exe");
            assert!(!enabled_in(&key));
            enable_in(&key, exe).unwrap();
            assert!(enabled_in(&key));
            disable_in(&key).unwrap();
            assert!(!enabled_in(&key));
            disable_in(&key).unwrap();
            let k = wide(&key);
            // SAFETY: a NUL-terminated name of the key this test made
            unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, k.as_ptr()) };
            assert!(RUN_KEY.ends_with("CurrentVersion\\Run"));
        }
    }
}

#[cfg(test)]
mod tests {
    // spec: CFG-090
    #[test]
    fn cfg_090_only_flatpak_has_no_start_at_login() {
        let none = super::unavailable().is_none();
        assert_eq!(none, !std::path::Path::new("/.flatpak-info").exists() || !cfg!(target_os = "linux"));
    }
}
