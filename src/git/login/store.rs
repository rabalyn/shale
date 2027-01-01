//! A refused login is taken out of the files of git's `store` credential helper (SEC-122), by Shale itself. Git's helper replaces such a file
//! through a lock file beside it, which needs the folder, and the sandbox of `git credential reject` rightly gives only the file: so on Linux and
//! macOS the helper would keep the login and offer it again at every sync. Shale works like that helper: the same lock file, and only the lines of
//! exactly this login go.

use super::{field, Login};
use crate::fsutil::Replaced;
use crate::git::scan;
use crate::sandbox::policies::git::credential_files;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The most a credential file may hold to be rewritten here.
const LIMIT: u64 = 1 << 20;
/// The characters that the shell which starts a helper reads in the file name of `--file`, so which file that is, is not known.
const SHELL: &str = "\"'\\$`*?[]{}()<>|&;#!";

/// Why a file was left alone: the login is in it, or that is not known.
enum Left {
    Still,
    Maybe,
}

/// Take the refused `login` out of the files of the `store` helpers of the person's own configuration. A sentence for the person when a file was
/// left alone that holds the login, or may hold it; it names files and never the login. `env` is the environment of the runs of git.
pub(super) fn forget(env: &dyn Fn(&str) -> Option<OsString>, login: &Login) -> Option<String> {
    let sentence = |there: &str, place: &str| format!("The refused login {there} in {place}: remove it there or sign in again with your credential helper.");
    let Some(files) = files(env) else {
        return Some(sentence("may still be", "a file of your `store` credential helper"));
    };
    let left: Vec<String> = files
        .iter()
        .filter_map(|file| {
            let there = match forget_in(file, login).err()? {
                Left::Still => "is still",
                Left::Maybe => "may still be",
            };
            tracing::warn!("the refused login was not taken out of {}", file.display());
            Some(sentence(there, &file.display().to_string()))
        })
        .collect();
    (!left.is_empty()).then(|| left.join(" "))
}

/// The files of the `store` helpers among the person's helpers; `None` when one of them is written in a way whose file is not known.
fn files(env: &dyn Fn(&str) -> Option<OsString>) -> Option<Vec<PathBuf>> {
    let mut files = vec![];
    for (_, value) in scan::credential_helpers(&scan::person_settings(env)) {
        let words: Vec<&str> = value.split_ascii_whitespace().collect();
        let named = match words.as_slice() {
            ["store"] => {
                files.extend(credential_files(env).into_iter().flatten());
                continue;
            }
            ["store", "--file", name] => *name,
            ["store", one] => one.strip_prefix("--file=")?,
            ["store", ..] => return None,
            _ => continue,
        };
        files.push(named_file(env, named)?);
    }
    files.sort();
    files.dedup();
    Some(files)
}

/// The file that `--file <name>` names: `~/` is the home. `None` for a name that is not one full path as it stands.
fn named_file(env: &dyn Fn(&str) -> Option<OsString>, name: &str) -> Option<PathBuf> {
    if name.chars().any(|c| SHELL.contains(c)) {
        return None;
    }
    match name.strip_prefix("~/") {
        Some(rest) => ["HOME", "USERPROFILE"].iter().find_map(|n| env(n)).map(PathBuf::from).filter(|h| h.is_absolute()).map(|h| h.join(rest)),
        None => Some(PathBuf::from(name)).filter(|p| p.is_absolute()),
    }
}

/// The lock of git's helper, `<file>.lock`, while this value lives; only a lock that was made here is removed.
struct Lock(PathBuf);

impl Lock {
    /// `None` when another holds it, or it cannot be made.
    fn take(file: &Path) -> Option<Lock> {
        let mut name = file.as_os_str().to_os_string();
        name.push(".lock");
        let lock = PathBuf::from(name);
        crate::fsutil::create_new_private(&lock, b"").ok()?;
        Some(Lock(lock))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.0) {
            tracing::warn!("the lock {} could not be removed: {e}", self.0.display());
        }
    }
}

#[cfg(unix)]
fn ours(file: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no arguments and cannot fail.
    file.uid() == unsafe { libc::geteuid() }
}

#[cfg(not(unix))]
fn ours(_: &std::fs::Metadata) -> bool {
    true
}

/// [`forget`] in the file at `path`, or in what a link there points at. Nothing is written when the login is not in it.
fn forget_in(path: &Path, login: &Login) -> Result<(), Left> {
    let unknown = |e: std::io::Error| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(Left::Maybe) };
    let file = match std::fs::canonicalize(path) {
        Ok(file) => crate::fsutil::plain_path(file),
        Err(e) => return unknown(e),
    };
    let found = match std::fs::metadata(&file) {
        Ok(found) => found,
        Err(e) => return unknown(e),
    };
    if !found.is_file() || found.len() > LIMIT {
        return Err(Left::Maybe);
    }
    let read = || crate::fsutil::read(&file).map(Zeroizing::new);
    // first without the lock: a file that does not hold the login needs no lock and no words
    match read() {
        Ok(text) if without(&text, login).map(Zeroizing::new).is_none() => return Ok(()),
        Ok(_) => {}
        Err(e) => return unknown(e),
    }
    if !ours(&found) {
        return Err(Left::Still);
    }
    let _lock = Lock::take(&file).ok_or(Left::Still)?;
    let read = match read() {
        Ok(read) => read,
        Err(e) => return unknown(e),
    };
    let Some(new) = without(&read, login).map(Zeroizing::new) else { return Ok(()) };
    match crate::fsutil::replace_if_unchanged_private(&file, Some(&read), &new) {
        Ok(Replaced::Done) => Ok(()),
        Ok(Replaced::Changed { kept }) => {
            tracing::warn!("{} was changed by another program meanwhile (kept beside it: {kept:?})", file.display());
            Err(Left::Maybe)
        }
        Ok(Replaced::Swapped { theirs }) => {
            tracing::warn!("{} was changed by another program meanwhile; its version is kept at {}", file.display(), theirs.display());
            Err(Left::Maybe)
        }
        Err(e) => {
            tracing::warn!("{} could not be written: {e}", file.display());
            Err(Left::Still)
        }
    }
}

/// `text` without the lines of exactly this `login`, every other byte as it was; `None` when there is no such line.
fn without(text: &[u8], login: &Login) -> Option<Vec<u8>> {
    let mut left = Vec::with_capacity(text.len());
    for line in text.split_inclusive(|b| *b == b'\n') {
        if !is_of(line, login) {
            left.extend_from_slice(line);
        }
    }
    (left.len() != text.len()).then_some(left)
}

/// Whether the line `scheme://user:password@host[:port][/path]` is of `login`, as git's own `credential_match` with the password says it: the
/// parts are percent-encoded, and the path counts only when the login has one.
fn is_of(line: &[u8], login: &Login) -> bool {
    let decoded = |text: &str| Zeroizing::new(crate::media::percent_decode(text));
    let Ok(line) = std::str::from_utf8(line) else { return false };
    let Some((scheme, rest)) = line.trim_end_matches(['\n', '\r']).split_once("://") else { return false };
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let Some((user, host)) = authority.split_once('@') else { return false };
    let Some((user, password)) = user.split_once(':') else { return false };
    field(&login.said, "protocol") == Some(scheme)
        && field(&login.said, "host") == Some(decoded(host).as_str())
        && *decoded(user) == login.username
        && *decoded(password) == login.password.expose()
        && field(&login.said, "path").is_none_or(|wanted| decoded(path.trim_start_matches('/')).trim_end_matches('/') == wanted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::Secret;

    fn login(host: &str, path: Option<&str>, user: &str, password: &str) -> Login {
        let path = path.map(|p| format!("path={p}\n")).unwrap_or_default();
        let said = format!("protocol=https\nhost={host}\n{path}username={user}\npassword={password}\n");
        Login { username: user.to_string(), password: Secret::new(password), said: Zeroizing::new(said.into_bytes()), own: false }
    }

    // spec: SEC-122
    #[test]
    fn sec_122_only_the_lines_of_exactly_the_refused_login_are_left_out() {
        let ada = login("a.example:8443", None, "ada", "p@ss");
        let out = |text: &str| without(text.as_bytes(), &ada).map(|left| String::from_utf8(left).unwrap());
        let other = [
            "https://bob:p%40ss@a.example:8443\n",
            "https://ada:other@a.example:8443\n",
            "https://ada:p%40ss@a.example:9443\n",
            "https://ada:p%40ss@a.example\n",
            "http://ada:p%40ss@a.example:8443\n",
            "https://ada@a.example:8443\n",
            "# https://ada:p%40ss@a.example:8443\n",
            "no address\r\n",
            "\n",
        ];
        for line in other {
            assert_eq!(out(line), None, "{line}");
        }
        let kept = other.concat();
        let mine = "https://ada:p%40ss@a.example:8443\n";
        assert_eq!(out(&format!("{mine}{kept}{mine}")), Some(kept.clone()), "two equal lines");
        assert_eq!(out(&format!("{kept}https://ada:p%40ss@a.example%3a8443/some/repo.git\r\n")), Some(kept.clone()), "a login without a path takes any, CRLF too");
        assert_eq!(out("x\r\nhttps://ada:p%40ss@a.example:8443"), Some("x\r\n".to_string()), "no line break at the end");
        assert_eq!(out("https://ada:p%40ss@a.example:8443\nx"), Some("x".to_string()));
    }

    // spec: SEC-122
    #[test]
    fn sec_122_a_login_with_a_path_takes_only_the_lines_of_that_path() {
        let ada = login("a.example", Some("team/notes.git"), "ada", "pw");
        for other in ["https://ada:pw@a.example\n", "https://ada:pw@a.example/team/other.git\n"] {
            assert_eq!(without(other.as_bytes(), &ada), None, "{other}");
        }
        for mine in ["https://ada:pw@a.example/team/notes.git\n", "https://ada:pw@a.example/team%2fnotes.git/\n"] {
            assert_eq!(without(mine.as_bytes(), &ada), Some(vec![]), "{mine}");
        }
    }

    /// A home folder of a test: the credential files of `store` are below it, and so is the person's configuration.
    struct Home(test_dir::TestDir);

    impl Home {
        fn new(tag: &str) -> Home {
            let home = test_dir::TestDir::new(tag);
            std::fs::create_dir_all(home.join("xdg").join("git")).unwrap();
            Home(home)
        }

        fn own(&self) -> PathBuf {
            self.0.join(".git-credentials")
        }

        fn xdg(&self) -> PathBuf {
            self.0.join("xdg").join("git").join("credentials")
        }

        /// [`forget`] for a person whose only helper is written as `helper`.
        fn forget(&self, helper: &str, login: &Login) -> Option<String> {
            let config = self.0.join("config");
            std::fs::write(&config, format!("[credential]\n\thelper = {helper}\n")).unwrap();
            forget(
                &|name| match name {
                    "HOME" => Some(self.0.as_os_str().to_os_string()),
                    "XDG_CONFIG_HOME" => Some(self.0.join("xdg").into_os_string()),
                    "GIT_CONFIG_GLOBAL" => Some(config.clone().into_os_string()),
                    "GIT_CONFIG_NOSYSTEM" => Some("1".into()),
                    _ => None,
                },
                login,
            )
        }
    }

    const TEXT: &str = "https://bob:pw@a.example\nhttps://ada:old@a.example\n# odd line\r\nhttps://ada:new@a.example";
    const WITHOUT: &str = "https://bob:pw@a.example\n# odd line\r\nhttps://ada:new@a.example";

    fn ada() -> Login {
        login("a.example", None, "ada", "old")
    }

    fn text_of(file: &Path) -> String {
        std::fs::read_to_string(file).unwrap()
    }

    fn lock_of(file: &Path) -> PathBuf {
        let mut name = file.as_os_str().to_os_string();
        name.push(".lock");
        PathBuf::from(name)
    }

    // spec: SEC-122
    #[test]
    fn sec_122_the_files_of_the_store_helper_lose_the_refused_login_and_nothing_else() {
        let home = Home::new("login-store");
        for file in [home.own(), home.xdg()] {
            std::fs::write(&file, TEXT).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
            }
        }
        assert_eq!(home.forget("cache", &ada()), None);
        assert_eq!(text_of(&home.own()), TEXT, "another helper's login is not in a file of `store`");
        assert_eq!(home.forget("store", &ada()), None);
        for file in [home.own(), home.xdg()] {
            assert_eq!(text_of(&file), WITHOUT);
            assert!(!lock_of(&file).exists(), "no lock is left");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
            }
        }
        // a file that is not there is not made
        std::fs::remove_file(home.xdg()).unwrap();
        assert_eq!(home.forget("store", &ada()), None);
        assert!(!home.xdg().exists() && !lock_of(&home.xdg()).exists());
    }

    // spec: SEC-122
    #[test]
    fn sec_122_the_file_of_a_store_helper_with_a_name_is_the_one_that_is_cleaned() {
        let home = Home::new("login-store-file");
        let named = home.0.join("named");
        // a shell reads a backslash, so the name is written the way git takes it on every system
        let full = named.to_string_lossy().replace('\\', "/");
        for helper in [format!("store --file {full}"), format!("store --file={full}"), "store --file ~/named".to_string()] {
            std::fs::write(&named, TEXT).unwrap();
            std::fs::write(home.own(), TEXT).unwrap();
            assert_eq!(home.forget(&helper, &ada()), None, "{helper}");
            assert_eq!(text_of(&named), WITHOUT, "{helper}");
            assert_eq!(text_of(&home.own()), TEXT, "the default file is not this helper's: {helper}");
        }
    }

    // spec: SEC-122
    #[test]
    fn sec_122_a_store_helper_written_in_an_unclear_way_leaves_everything_alone() {
        let home = Home::new("login-store-unclear");
        std::fs::write(home.own(), TEXT).unwrap();
        for helper in ["store --file=relative", "store --file \\\"~/.git-credentials\\\"", "store --file $HOME/.git-credentials", "store --file ~/.git-credentials --more", "store --timeout=1"] {
            let said = home.forget(helper, &ada()).expect(helper);
            assert!(said.contains("may still be") && !said.contains("old") && !said.contains("ada"), "{said}");
            assert_eq!(text_of(&home.own()), TEXT, "{helper}");
        }
    }

    // spec: SEC-122
    #[test]
    fn sec_122_a_lock_that_another_holds_leaves_the_file_and_the_lock() {
        let home = Home::new("login-store-lock");
        std::fs::write(home.own(), TEXT).unwrap();
        std::fs::write(lock_of(&home.own()), "theirs").unwrap();
        let said = home.forget("store", &ada()).unwrap();
        assert!(said.contains(".git-credentials") && said.contains("is still in"), "{said}");
        assert_eq!((text_of(&home.own()), text_of(&lock_of(&home.own()))), (TEXT.to_string(), "theirs".to_string()));
        // a file that does not hold the login needs no lock, so nothing is said about it
        std::fs::write(home.own(), WITHOUT).unwrap();
        assert_eq!(home.forget("store", &ada()), None);
    }

    // spec: SEC-122
    #[test]
    fn sec_122_a_failed_write_is_said_and_leaves_no_lock() {
        use shale_fsio::fault::{self, Fault, Step};
        let home = Home::new("login-store-fault");
        std::fs::write(home.own(), TEXT).unwrap();
        let armed = fault::arm(Step::Exchange, 0, Fault::Error);
        let said = home.forget("store", &ada()).unwrap();
        drop(armed);
        assert!(said.contains("is still in") && !said.contains("ada:") && !said.contains(":old@"), "{said}");
        assert_eq!(text_of(&home.own()), TEXT);
        assert!(!lock_of(&home.own()).exists());
    }

    // spec: SEC-122
    #[test]
    fn sec_122_what_is_no_plain_file_of_a_sane_size_is_left_alone() {
        let home = Home::new("login-store-odd");
        std::fs::create_dir_all(home.own()).unwrap();
        std::fs::write(home.xdg(), TEXT.repeat(20_000)).unwrap();
        let said = home.forget("store", &ada()).unwrap();
        assert_eq!(said.matches("may still be").count(), 2, "{said}");
        assert_eq!(text_of(&home.xdg()), TEXT.repeat(20_000));
    }

    // spec: SEC-122
    #[cfg(unix)]
    #[test]
    fn sec_122_a_link_at_the_place_of_the_credential_file_stays_a_link() {
        let home = Home::new("login-store-link");
        let file = home.0.join("kept-elsewhere");
        std::fs::write(&file, TEXT).unwrap();
        std::os::unix::fs::symlink(&file, home.own()).unwrap();
        assert_eq!(home.forget("store", &ada()), None);
        assert!(std::fs::symlink_metadata(home.own()).unwrap().file_type().is_symlink());
        assert_eq!(text_of(&file), WITHOUT);
        assert!(!lock_of(&file).exists() && !lock_of(&home.own()).exists());
    }
}
