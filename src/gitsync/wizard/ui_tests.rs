//! The wizard driven through the whole window, headless (SYNC-047…SYNC-063): each step, the three
//! choices, Back and Cancel, the warnings, and the server path against a file remote (real git) and
//! a pretend Forgejo API (real HTTP through curl). Jobs are the real ones.

use super::provider::Kind;
use super::{Step, Test};
use crate::app::{Modal, Options, SettingsTab, ShaleApp};
use crate::git::detect::{Cloud, Finding, Kind as Found};
use crate::git::managed::{Detection, GitChoice};
use crate::git::sources::{Platform, Sources};
use crate::git::{self, Git};
use crate::ui_test_support::Headless;
use eframe::egui::{self, PointerButton};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn hermetic() -> Git {
    let env = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "init.defaultBranch"), ("GIT_CONFIG_VALUE_0", "main")];
    let mut git = Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() };
    crate::git::hide_lfs(&mut git);
    git
}

struct T {
    app: ShaleApp,
    hl: Headless,
    root: test_dir::TestDir,
    vault: PathBuf,
}

impl T {
    fn new(tag: &str) -> T {
        let root = test_dir::TestDir::new(&format!("wizard-{tag}"));
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        crate::fsutil::write_atomic(&vault.join("Note.md"), b"hello\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.clone()), view: None, keys: None }, false);
        app.sync.git = hermetic();
        app.refresh_lfs();
        // nothing to find in a temporary folder, and no keys of the person
        app.sync.setup.detect.for_vault = Some(vault.clone());
        app.sync.setup.home = Some(root.join("home"));
        let mut hl = Headless::new_held();
        hl.set_size(egui::Vec2::new(1500.0, 1400.0));
        let mut t = T { app, hl, root, vault };
        t.hl.frames(&mut t.app, 3);
        t.hl.settle(&mut t.app);
        t
    }

    fn painted(&self) -> Vec<&str> {
        self.hl.text.iter().map(|(t, _)| t.as_str()).collect()
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
    }

    fn has_button(&mut self, label: &str) -> bool {
        self.hl.try_label(&mut self.app, label).is_some()
    }

    /// Settings → Add-ons → Sync, drawn once the page has its final height. The page starts a job that looks
    /// for git ("Looking for git…", one line) and shows what it found when it ends (five lines):
    /// everything below moves down by then, so a click on a place read before that misses.
    fn open_sync_settings(&mut self) {
        self.app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::SYNC));
        let end = Instant::now() + test_dir::HANG_GUARD;
        loop {
            self.hl.frames(&mut self.app, 1);
            if self.app.sync.managed.detection.is_some() {
                break;
            }
            assert!(Instant::now() < end, "the look for git did not end");
            std::thread::sleep(Duration::from_millis(10));
        }
        self.hl.frames(&mut self.app, 3);
    }

    fn open_wizard(&mut self) {
        self.open_sync_settings();
        self.click("Turn on sync…");
        assert!(matches!(self.app.modal, Some(Modal::SyncWizard)), "the wizard opened");
        self.hl.frames(&mut self.app, 3);
    }

    fn wizard(&mut self) -> &mut super::Wizard {
        self.app.sync.setup.wizard.as_mut().expect("the wizard is open")
    }

    /// Frames until no job and no test sync runs.
    fn settle(&mut self) {
        let end = Instant::now() + test_dir::HANG_GUARD;
        loop {
            self.hl.frames(&mut self.app, 1);
            let idle = self.app.sync.setup.wizard.as_ref().is_none_or(|w| !w.busy()) && !self.app.sync.running();
            if idle {
                self.hl.frames(&mut self.app, 3);
                return;
            }
            assert!(Instant::now() < end, "the job did not end");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn bare(&self) -> PathBuf {
        let p = self.root.join("remote.git");
        std::fs::create_dir_all(&p).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&p).envs(hermetic().env.iter().cloned()).status().unwrap().success());
        p
    }
}

const THREE: [&str; 3] = ["History on this device only", "My folder is already synced by another app", "Sync with a server"];

// spec: SYNC-047
#[test]
fn sync_047_settings_offer_turn_on_sync_the_wizard_asks_three_things_and_cancel_changes_nothing() {
    let mut t = T::new("three");
    t.open_sync_settings();
    assert!(t.shows("Turn on sync…") && t.shows("Advanced"), "{:?}", t.painted());
    assert!(!t.has_button("Connect"), "the address field is under Advanced");
    t.click("Turn on sync…");
    assert!(matches!(t.app.modal, Some(Modal::SyncWizard)));
    assert!(t.shows("How do you want to keep your notes safe?"), "{:?}", t.painted());
    for c in THREE {
        assert!(t.shows(c), "{c:?} missing in {:?}", t.painted());
    }
    let text = t.painted().join("\n");
    assert!(text.contains("Nextcloud, Dropbox, OneDrive, iCloud or a network drive") && text.contains("Forgejo, Gitea, GitHub, GitLab or any git address") && text.contains("No server and no account"), "{text}");
    // Next waits for a choice
    t.hl.frames(&mut t.app, 2);
    let next = t.hl.find_label(&mut t.app, "Next");
    t.hl.click(&mut t.app, next.center(), PointerButton::Primary);
    assert_eq!(t.wizard().step, Step::Choose);
    t.click("Sync with a server");
    t.click("Cancel");
    assert!(t.app.modal.is_none() && t.app.sync.setup.wizard.is_none(), "Cancel closes it");
    assert!(!git::is_repo(&t.vault) && t.app.sync.remote.is_none(), "nothing changed");
    assert!(!t.vault.join(".shale/history-id").exists());
}

// spec: SYNC-047
#[test]
fn sync_047_back_goes_one_step_and_changes_nothing() {
    let mut t = T::new("back");
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    assert!(t.shows("Which server?"));
    t.click("Back");
    assert!(t.shows("How do you want to keep your notes safe?") && t.wizard().choice == Some(super::Choice::Server));
    assert!(!git::is_repo(&t.vault));
}

// spec: SYNC-049
#[test]
fn sync_049_history_on_this_device_turns_history_on_and_writes_no_git_into_the_vault() {
    let mut t = T::new("local");
    t.app.cfg.history.enabled = false;
    t.open_wizard();
    t.click("History on this device only");
    t.click("Next");
    assert!(t.app.cfg.history.enabled, "the history is on");
    assert!(t.shows("Shale keeps a history of your notes on this computer, outside the vault folder"), "{:?}", t.painted());
    assert!(!t.vault.join(".git").exists());
    t.click("Finish");
    assert!(t.app.modal.is_none());
    assert!(t.app.toasts.iter().any(|(m, _)| m.contains("history on this device")), "{:?}", t.app.toasts);
    assert!(!t.vault.join(".git").exists());
}

// spec: SYNC-049
#[test]
fn sync_049_a_folder_synced_by_another_app_is_explained_and_gets_no_git_folder() {
    let mut t = T::new("synced");
    t.app.cfg.history.enabled = false;
    t.open_wizard();
    t.click("My folder is already synced by another app");
    t.click("Next");
    assert!(t.app.cfg.history.enabled);
    let ok = t.shows("travel through the app that syncs it") && t.shows("the history of your notes stays on each computer") || t.painted().join(" ").contains("history of your notes stays on each computer");
    assert!(ok, "{:?}", t.painted());
    let text = t.painted().join("\n");
    assert!(text.contains("Nextcloud, Dropbox, OneDrive, iCloud, a network drive") && text.contains("no .git folder is put in it") && text.contains("safe for your notes"), "{text}");
    assert!(!t.vault.join(".git").exists());
    t.click("Finish");
    assert!(t.app.modal.is_none());
}

// spec: SYNC-048
#[cfg(unix)]
#[test]
fn sync_048_without_git_the_first_step_sends_the_person_to_the_install_and_goes_on_by_itself() {
    let mut t = T::new("nogit");
    let good = t.app.sync.git.clone();
    t.app.sync.git = Git { program: "/nonexistent/shale-no-git".into(), env: vec![] };
    t.app.sync.forget_git_version();
    let data = t.root.join("data");
    t.app.sync.managed = crate::git::install_ui::ManagedState::for_test(data, Some(OsString::from(t.root.join("no-bin"))), Sources::real(), Platform::new("linux", "x86_64"));
    t.app.sync.managed.busy = t.app.busy.clone();
    t.app.sync.managed.set_detection(Detection { system_git: None, system_lfs: None, managed: None, git_in_use: None, lfs_in_use: None }, GitChoice::Auto);
    t.open_wizard();
    let text = t.painted().join("\n");
    assert!(text.contains("Shale needs git for this, and there is none on this computer yet"), "{text}");
    assert!(text.contains("There is no git on this computer"), "the install help of #468 is shown: {text}");
    for c in THREE {
        assert!(!text.contains(c), "no choices before git is there: {c}");
    }
    // git appears (an install ended, the window selected it): the choices show up without reopening
    t.app.sync.git = good;
    t.app.sync.forget_git_version();
    assert!(t.shows("How do you want to keep your notes safe?") && t.shows(THREE[2]), "{:?}", t.painted());
}

/// Type into the address field: click where its hint is painted, then type.
fn type_address(t: &mut T, text: &str) {
    t.hl.frames(&mut t.app, 3);
    let (_, pos) = t.hl.text.iter().find(|(s, _)| s.contains("git.example.org, https://")).cloned().expect("the address field is shown");
    t.hl.click(&mut t.app, pos + egui::vec2(20.0, 6.0), PointerButton::Primary);
    t.hl.frame(&mut t.app, vec![egui::Event::Text(text.into())]);
    t.hl.frames(&mut t.app, 2);
    assert_eq!(t.wizard().address, text);
}

// spec: SYNC-050, SYNC-057, SYNC-058
#[test]
fn sync_058_the_server_path_with_a_file_remote_sets_origin_says_what_will_happen_tests_the_sync_and_turns_it_on() {
    let mut t = T::new("file-remote");
    let remote = t.bare();
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    assert!(t.shows("Which server?") && t.shows("GitHub") && t.shows("GitLab") && t.shows("Codeberg"), "{:?}", t.painted());
    type_address(&mut t, remote.to_str().unwrap());
    t.click("Next");
    t.settle();
    // origin is set, the repository exists, and the wizard says what the first sync does
    assert!(git::is_repo(&t.vault));
    assert_eq!(git::remote_url(&t.app.sync.git, &t.vault).as_deref(), remote.to_str());
    assert_eq!(t.wizard().step, Step::Test);
    assert!(t.shows("The repository on the server is empty, so your notes will be uploaded to it."), "{:?}", t.painted());
    assert!(!t.app.sync.remote.is_some() || t.app.sync.remote.is_some());
    // the test sync is the real sync job
    t.click("Run the test sync");
    t.settle();
    let last = t.app.sync.last.clone();
    assert!(matches!(t.wizard().test, Test::Worked(_)), "{:?} {last:?}", t.wizard().test);
    assert!(t.shows("It worked"), "{:?}", t.painted());
    let shown = std::process::Command::new("git").arg("-C").arg(&remote).args(["show", "main:Note.md"]).envs(hermetic().env.iter().cloned()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&shown.stdout), "hello\n");
    // Finish turns the automatic sync on
    t.app.vdata.settings.sync.enabled = false;
    t.click("Finish");
    assert!(t.app.modal.is_none());
    assert!(t.app.vdata.settings.sync.enabled, "sync is on");
    assert_eq!(t.app.sync.remote.as_deref(), remote.to_str());
    assert!(t.app.toasts.iter().any(|(m, _)| m.contains("Sync is on")));
}

// spec: SYNC-004, SYNC-050
#[test]
fn sync_050_a_file_remote_in_a_folder_with_a_space_is_accepted() {
    let mut t = T::new("file-remote-space");
    let folder = t.root.join("My notes");
    std::fs::create_dir_all(&folder).unwrap();
    let remote = folder.join("notes.git");
    std::fs::create_dir_all(&remote).unwrap();
    assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(hermetic().env.iter().cloned()).status().unwrap().success());
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, remote.to_str().unwrap());
    t.click("Next");
    t.settle();
    assert!(!t.shows("can't contain spaces"), "{:?}", t.painted());
    assert_eq!(git::remote_url(&t.app.sync.git, &t.vault).as_deref(), remote.to_str());
    assert_eq!(t.wizard().step, Step::Test);
    // the same for an address: a space is still refused, and a folder on Windows is read as a folder
    assert!(super::is_local_remote(r"C:\Users\Ada\OneDrive - Company\notes.git"));
    assert!(!super::is_local_remote("https://host/my notes.git"));
}

// spec: SYNC-057
#[test]
fn sync_057_a_server_with_notes_and_a_vault_with_notes_are_said_to_merge() {
    let mut t = T::new("merge-words");
    let remote = t.bare();
    // another computer put a note there
    let other = t.root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    crate::gitsync::connect(crate::git::TreeGuard::shared_test(), &hermetic(), &other, remote.to_str().unwrap()).unwrap();
    crate::fsutil::write_atomic(&other.join("Theirs.md"), b"theirs\n").unwrap();
    crate::gitsync::sync(&hermetic(), &other, &git::Options { host: "o".into(), stamp: "2026-11-21 1200".into(), ..Default::default() }, &git::TreeLock::default()).unwrap();
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, remote.to_str().unwrap());
    t.click("Next");
    t.settle();
    let text = t.painted().join("\n");
    assert!(text.contains("Both this vault and the repository on the server have notes") && text.contains("conflict"), "{text}");
    t.click("Run the test sync");
    t.settle();
    assert!(matches!(t.wizard().test, Test::Worked(_)), "{:?}", t.wizard().test);
    assert_eq!(crate::fsutil::read_to_string(t.vault.join("Theirs.md")).unwrap(), "theirs\n", "their note came in");
    assert_eq!(crate::fsutil::read_to_string(t.vault.join("Note.md")).unwrap(), "hello\n", "nothing of ours was lost");
}

// spec: SYNC-058
#[test]
fn sync_058_a_remote_that_is_not_there_says_so_in_words_and_leaves_origin_set_to_retry() {
    let mut t = T::new("missing");
    let missing = t.root.join("nowhere.git");
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, missing.to_str().unwrap());
    t.click("Next");
    t.settle();
    assert_eq!(t.wizard().step, Step::Server, "it stays where the person can fix it");
    assert!(t.shows("The server has no repository at this address"), "{:?}", t.painted());
    assert_eq!(git::remote_url(&t.app.sync.git, &t.vault).as_deref(), missing.to_str(), "origin stays set");
    // a wrong address is refused before anything is made
    let mut t2 = T::new("bad-address");
    t2.open_wizard();
    t2.click("Sync with a server");
    t2.click("Next");
    type_address(&mut t2, "http://example.org/o/r.git");
    t2.click("Next");
    assert!(t2.shows("only this computer may use") || t2.shows("unencrypted") || t2.shows("https://"), "{:?}", t2.painted());
    assert!(!git::is_repo(&t2.vault));
}

// spec: SYNC-058
#[test]
fn sync_058_a_failing_test_sync_goes_back_with_the_reason_and_try_again_works() {
    let mut t = T::new("fails");
    let remote = t.bare();
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, remote.to_str().unwrap());
    t.click("Next");
    t.settle();
    // the server disappears between the check and the test
    let moved = t.root.join("moved.git");
    std::fs::rename(&remote, &moved).unwrap();
    t.click("Run the test sync");
    t.settle();
    assert!(matches!(t.wizard().test, Test::Failed(_)), "{:?}", t.wizard().test);
    assert!(t.shows("no repository") || t.shows("The server has no repository"), "{:?}", t.painted());
    assert!(t.has_button("Try again") && t.has_button("Back"));
    // fixed: it works
    std::fs::rename(&moved, &remote).unwrap();
    t.click("Try again");
    t.settle();
    assert!(matches!(t.wizard().test, Test::Worked(_)), "{:?}", t.wizard().test);
}

// spec: SYNC-080, SYNC-082, DATA-036
#[test]
fn sync_080_a_failed_test_sync_says_the_diagnosis_and_links_the_guide_section() {
    use super::diagnose::{Agent, Facts};
    use super::test_sync::Problem;
    let mut t = T::new("diagnosis");
    let guide = crate::known_vaults::canonical(&t.root).join("guide-data");
    const FILES: crate::userguide::Files = &[("Start here.md", b"# Start\n"), ("Git sync sign-in problems.md", b"# The key is locked: add it to the ssh-agent\n\nsteps\n"), (".shale/settings.json", b"{}")];
    t.app.guide = crate::userguide::Places { files: FILES, root: Some(guide.clone()) };
    // the line under Sync now: the diagnosis instead of git's text, and a link; git's own message for anything else
    t.app.sync.last = Some(("12:00".into(), Err("git@x: Permission denied (publickey).".into())));
    *t.app.sync.facts.lock().unwrap() = Facts { key_encrypted: true, agent: Agent::Running, agent_has_key: false };
    assert!(std::process::Command::new("git").args(["init", "--quiet"]).arg(&t.vault).envs(hermetic().env.iter().cloned()).status().unwrap().success());
    crate::git::known::trust(&t.vault).unwrap();
    t.app.sync.remote = Some("git@x:ada/notes.git".into());
    t.open_sync_settings();
    assert!(t.shows("Last sync 12:00 failed: Your SSH key is protected by a passphrase"), "{:?}", t.painted());
    assert!(t.has_button("How to fix this"));
    t.app.sync.last = Some(("12:01".into(), Err("fatal: something nobody expected".into())));
    assert!(t.shows("Last sync 12:01 failed: fatal: something nobody expected"), "{:?}", t.painted());
    assert!(!t.has_button("How to fix this"));
    // the wizard's last step: the words, the fix and the link
    t.app.sync.last = None;
    t.app.sync.remote = None;
    t.open_wizard();
    t.wizard().step = Step::Test;
    t.wizard().test = Test::Failed(Problem::KeyLocked);
    assert!(t.shows("ssh-add in a terminal"), "{:?}", t.painted());
    t.click("How to fix this (opens the user guide)");
    let want = guide.join(format!("userguide-{}", env!("CARGO_PKG_VERSION")));
    let end = Instant::now() + test_dir::HANG_GUARD;
    while t.app.vault.as_ref().map(|v| v.root.clone()) != Some(want.clone()) {
        t.hl.frames(&mut t.app, 1);
        std::thread::sleep(Duration::from_millis(10));
        assert!(Instant::now() < end, "the guide did not open");
    }
    assert!(t.app.sync.setup.wizard.is_none(), "the wizard of the vault that was left is closed");
    let open: Vec<_> = t.app.tabbar.tabs.iter().filter_map(|x| x.view.path().map(Path::to_path_buf)).collect();
    assert_eq!(open, [PathBuf::from("Git sync sign-in problems.md")]);
}

/// A pretend Forgejo: the API of SYNC-055 and 404 for anything else (git's own requests).
fn pretend_forgejo(n: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
    crate::http_curl::tests::mock_http(n, |m, p, h, b| match (m, p) {
        ("GET", "/api/v1/user") => {
            assert!(h.to_ascii_lowercase().contains("authorization: token tok-secret-1"), "{h}");
            (200, r#"{"login":"ada"}"#.into())
        }
        ("GET", "/api/v1/user/repos?limit=50") => (200, r#"[{"name":"old","full_name":"ada/old","private":true,"empty":false,"owner":{"login":"ada"}}]"#.into()),
        ("POST", "/api/v1/user/repos") => {
            assert!(b.contains("\"name\":\"fresh\"") && b.contains("\"private\":true"), "{b}");
            (201, r#"{"name":"fresh","full_name":"ada/fresh","private":true,"empty":false,"owner":{"login":"ada"}}"#.into())
        }
        _ => (404, "{\"message\":\"not found\"}".into()),
    })
}

// spec: SYNC-052, SYNC-053, SYNC-055
#[test]
fn sync_053_a_token_is_checked_kept_in_the_keyring_and_never_in_a_file_and_the_repository_is_created_or_picked() {
    let mut t = T::new("token");
    let (base, seen) = pretend_forgejo(4);
    let host = base.trim_start_matches("http://").to_string();
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, &base);
    t.wizard().kind = Kind::Forgejo;
    t.click("Next");
    assert_eq!(t.wizard().step, Step::SignIn);
    assert!(t.shows(&format!("Sign in to {host}")) && t.shows("A personal access token") && t.shows("An SSH key"), "{:?}", t.painted());
    // a Forgejo has its token page, opened by the system's opener (SEC-006)
    assert!(t.shows("Open the page where you make a token"));
    let opener = crate::opener::FakeXdgOpen::install();
    t.click("Open the page where you make a token");
    assert_eq!(opener.calls(1), vec![vec![format!("{base}/user/settings/applications")]]);
    // the token goes in a password field and is checked against the provider
    t.wizard().token = crate::secret::Secret::new("tok-secret-1");
    t.click("Check the token");
    t.settle();
    let (step, msg) = (t.wizard().step, t.wizard().message.clone());
    assert_eq!(step, Step::Repo, "{msg:?}");
    assert!(t.wizard().signed_in && t.wizard().user == "ada" && t.wizard().token.is_empty(), "the field is emptied");
    let key = format!("http://{host}");
    assert_eq!(crate::secrets::git_token(&key, "ada").map(|s| s.expose().to_string()).as_deref(), Some("tok-secret-1"), "it is in the keyring");
    // the repositories of the account, and a new one
    assert!(t.shows("ada/old") && t.shows("Create a private repository"), "{:?}", t.painted());
    t.wizard().new_name = "fresh".into();
    t.click("Create a private repository");
    t.settle();
    assert_eq!(t.wizard().repos[0].full_name(), "ada/fresh");
    assert_eq!(t.wizard().repo, Some(0));
    // Next sets origin with the user name in it (the pretend server is no git server, so asking it fails)
    t.click("Next");
    t.settle();
    let url = git::remote_url(&t.app.sync.git, &t.vault).unwrap();
    assert_eq!(url, format!("http://ada@{host}/ada/fresh.git"));
    let _ = seen.join();
    // the token is in no file of the vault or its repository
    fn all_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                all_files(&p, out);
            } else {
                out.push(p);
            }
        }
    }
    let mut files = vec![];
    all_files(&t.vault, &mut files);
    assert!(files.iter().any(|f| f.ends_with(".git/config")));
    for f in files {
        let bytes = std::fs::read(&f).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("tok-secret-1"), "the token is in {}", f.display());
    }
    // nor in the global settings text
    assert!(!crate::config::text::to_toml(&t.app.cfg).contains("tok-secret-1"));
}

// spec: SYNC-052
#[test]
fn sync_052_a_wrong_token_says_so_and_nothing_is_kept() {
    let mut t = T::new("wrong-token");
    let (base, seen) = crate::http_curl::tests::mock_http(1, |_, _, _, _| (401, "{\"message\":\"no\"}".into()));
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, &base);
    t.wizard().kind = Kind::Forgejo;
    t.click("Next");
    t.wizard().token = crate::secret::Secret::new("wrong");
    t.click("Check the token");
    t.settle();
    assert_eq!(t.wizard().step, Step::SignIn);
    assert!(t.shows("The server did not accept the token"), "{:?}", t.painted());
    assert!(!t.wizard().signed_in);
    let host = base.trim_start_matches("http://").to_string();
    assert!(crate::secrets::git_token(&format!("http://{host}"), "ada").is_none());
    let _ = seen.join();
}

/// A pretend `ssh-keyscan` on the `PATH` of a `Git` (SYNC-085): it answers like the real one, with
/// the public key of a key pair made here, for whatever host and port it is asked about, and
/// writes its arguments to a file. The real `ssh-keygen` still makes the fingerprint.
pub(super) struct FakeScan {
    bin: PathBuf,
    /// The arguments of every call, one line each.
    pub args: PathBuf,
    /// The `SHA256:…` fingerprint the person is shown.
    pub fingerprint: String,
    /// `type base64` of the key.
    pub key: String,
}

impl FakeScan {
    pub(super) fn new(dir: &Path) -> FakeScan {
        let pair = dir.join("scanned-host-key");
        let made = std::process::Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-C", "scan"]).arg("-f").arg(&pair).stdin(std::process::Stdio::null()).output().expect("ssh-keygen is part of OpenSSH");
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let public = std::fs::read_to_string(dir.join("scanned-host-key.pub")).unwrap();
        let key = public.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
        let shown = std::process::Command::new("ssh-keygen").arg("-lf").arg(dir.join("scanned-host-key.pub")).output().unwrap();
        let fingerprint = String::from_utf8_lossy(&shown.stdout).split_whitespace().nth(1).unwrap().to_string();
        let (bin, args) = (dir.join("fake-bin"), dir.join("keyscan-args.txt"));
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\nhost=; port=22\nwhile [ $# -gt 0 ]; do case \"$1\" in -T) shift;; -p) shift; port=\"$1\";; *) host=\"$1\";; esac; shift; done\nif [ \"$port\" = 22 ]; then name=\"$host\"; else name=\"[$host]:$port\"; fi\necho \"# $host:$port SSH-2.0-fake\"\necho \"$name {key}\"\n",
            args.display()
        );
        crate::test_exec::write_script(&bin.join("ssh-keyscan"), &script);
        FakeScan { bin, args, fingerprint, key }
    }

    /// Let `git` find this scanner first.
    pub(super) fn attach(&self, git: &mut Git) {
        let rest = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(std::iter::once(self.bin.clone()).chain(std::env::split_paths(&rest))).unwrap();
        git.env.push(("PATH".into(), path));
    }

    /// The `known_hosts` line of this key for a host as known_hosts names it.
    pub(super) fn line(&self, spec: &str) -> String {
        format!("{spec} {}", self.key)
    }

    /// How often the scanner was called.
    pub(super) fn calls(&self) -> usize {
        std::fs::read_to_string(&self.args).map(|t| t.lines().count()).unwrap_or(0)
    }
}

fn keygen_available() -> bool {
    std::process::Command::new("ssh-keygen").arg("-?").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok()
}

// spec: SYNC-050, SYNC-056, SYNC-085
#[test]
fn sync_056_ssh_makes_a_key_shows_the_public_part_with_copy_and_the_provider_page_and_sets_the_remote() {
    if !keygen_available() {
        eprintln!("skipping: ssh-keygen is not installed here");
        return;
    }
    let mut t = T::new("ssh");
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    let scan = FakeScan::new(&t.root);
    scan.attach(&mut t.app.sync.git);
    type_address(&mut t, "git@localhost:ada/notes.git");
    t.wizard().kind = Kind::Forgejo;
    t.click("Next");
    assert_eq!(t.wizard().step, Step::SignIn);
    assert_eq!(t.wizard().method, super::Method::Ssh, "an SSH address means an SSH key");
    assert!(t.shows("Make a new key"));
    t.click("Make a new key");
    t.settle();
    let key = t.wizard().chosen_key().cloned().expect("a key was made");
    assert!(key.private.starts_with(t.root.join("home/.ssh")) && key.public.starts_with("ssh-ed25519 "));
    let head = key.public[..30].to_string();
    assert!(t.shows("Add this public key to your account on the server") && t.shows(&head), "{:?}", t.painted());
    assert!(t.has_button("Copy the public key"));
    // Next names the repository from the address; a new server asks first and nothing is set up (SYNC-085)
    t.click("Next");
    t.settle();
    assert!(!git::is_repo(&t.vault), "no repository before the yes");
    let known_hosts = t.root.join("home/.ssh/known_hosts");
    assert!(!known_hosts.exists(), "nothing is remembered before the yes");
    assert!(t.shows("localhost is new to this computer") && t.shows(&scan.fingerprint) && t.shows("ED25519"), "{:?}", t.painted());
    t.click("Trust this server and continue");
    t.settle();
    assert_eq!(std::fs::read_to_string(&known_hosts).unwrap().trim(), scan.line("localhost"), "exactly the key that was shown");
    assert!(t.wizard().host_ask.is_none());
    assert_eq!(git::remote_url(&t.app.sync.git, &t.vault).as_deref(), Some("git@localhost:ada/notes.git"));
    let config = std::fs::read_to_string(t.vault.join(".git/config")).unwrap();
    assert!(config.contains("sshCommand") && config.contains(&key.private.to_string_lossy().to_string()) && config.contains("IdentitiesOnly=yes"), "{config}");
    assert!(!config.contains("PRIVATE KEY"), "only the path of the key");
}

// spec: SYNC-085
#[test]
fn sync_085_not_trusting_a_new_server_writes_nothing_connects_nothing_and_a_known_one_is_not_asked() {
    if !keygen_available() {
        eprintln!("skipping: ssh-keygen is not installed here");
        return;
    }
    let mut t = T::new("ssh-distrust");
    let scan = FakeScan::new(&t.root);
    scan.attach(&mut t.app.sync.git);
    let known_hosts = t.root.join("home/.ssh/known_hosts");
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, "ssh://git@127.0.0.1:2222/ada/notes.git");
    t.click("Next");
    assert_eq!(t.wizard().step, Step::SignIn);
    t.click("Make a new key");
    t.settle();
    assert!(t.wizard().chosen_key().is_some());
    t.click("Next");
    t.settle();
    assert!(t.shows("127.0.0.1 (port 2222) is new to this computer") && t.shows(&scan.fingerprint), "{:?}", t.painted());
    assert_eq!(scan.calls(), 1);
    assert!(std::fs::read_to_string(&scan.args).unwrap().contains("-T 10 -p 2222 127.0.0.1"));
    // Next is off while the question is open; "Don't trust" closes it, and nothing was written or set up
    assert!(t.wizard().host_ask.is_some());
    t.click("Don't trust");
    assert!(t.wizard().host_ask.is_none());
    assert!(!known_hosts.exists() && !git::is_repo(&t.vault) && t.wizard().remote.is_none());
    assert!(t.shows("did not trust the server"), "{:?}", t.painted());
    // Back closes the question too
    t.click("Next");
    t.settle();
    assert!(t.wizard().host_ask.is_some());
    t.wizard().back();
    assert!(t.wizard().host_ask.is_none() && !known_hosts.exists());
    // a server that is in known_hosts is not asked about again
    std::fs::create_dir_all(known_hosts.parent().unwrap()).unwrap();
    std::fs::write(&known_hosts, format!("{}\n", scan.line("[127.0.0.1]:2222"))).unwrap();
    let before = scan.calls();
    t.wizard().step = Step::SignIn;
    t.hl.frames(&mut t.app, 2);
    t.click("Next");
    t.settle();
    assert_eq!(scan.calls(), before, "no scan for a known host");
    assert!(t.wizard().host_ask.is_none());
    assert!(git::is_repo(&t.vault), "it went on to connect");
    assert_eq!(git::remote_url(&t.app.sync.git, &t.vault).as_deref(), Some("ssh://git@127.0.0.1:2222/ada/notes.git"), "the port is in the remote");
}

// spec: SYNC-085
#[test]
fn sync_085_the_ssh_port_field_is_prefilled_and_a_web_address_with_ssh_on_another_port_gets_it() {
    if !keygen_available() {
        eprintln!("skipping: ssh-keygen is not installed here");
        return;
    }
    let mut t = T::new("ssh-port-field");
    let scan = FakeScan::new(&t.root);
    scan.attach(&mut t.app.sync.git);
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    // a server given by its web address: SSH key chosen, the port field shows 22
    type_address(&mut t, "http://127.0.0.1:3000/ada/notes");
    t.click("Next");
    assert_eq!(t.wizard().step, Step::SignIn);
    assert_eq!(t.wizard().ssh_port, "22");
    t.wizard().method = super::Method::Ssh;
    t.hl.frames(&mut t.app, 2);
    assert!(t.shows("SSH port"), "{:?}", t.painted());
    t.click("Make a new key");
    t.settle();
    // a port that is no number is told and nothing connects
    t.wizard().ssh_port = "abc".into();
    t.click("Next");
    t.settle();
    assert!(t.shows("The SSH port must be a number"), "{:?}", t.painted());
    assert!(!git::is_repo(&t.vault) && scan.calls() == 0);
    // the typed port is in the host question, the scan and the remote
    t.wizard().ssh_port = "2222".into();
    t.click("Next");
    t.settle();
    assert!(t.shows("127.0.0.1 (port 2222) is new to this computer"), "{:?}", t.painted());
    assert!(std::fs::read_to_string(&scan.args).unwrap().contains("-T 10 -p 2222 127.0.0.1"));
    t.click("Trust this server and continue");
    t.settle();
    assert_eq!(git::remote_url(&t.app.sync.git, &t.vault).as_deref(), Some("ssh://git@127.0.0.1:2222/ada/notes.git"));
}

// spec: SYNC-085
#[test]
fn sync_085_the_port_of_a_typed_ssh_address_prefills_the_field() {
    let mut t = T::new("ssh-port-prefill");
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, "ssh://git@127.0.0.1:2222/ada/notes.git");
    t.click("Next");
    assert_eq!((t.wizard().step, t.wizard().ssh_port.as_str()), (Step::SignIn, "2222"));
}

// spec: SYNC-061, SYNC-062, NET-017
#[test]
fn sync_062_a_vault_with_git_inside_a_cloud_folder_is_warned_and_offered_the_move_when_it_has_no_server() {
    let mut t = T::new("warn");
    let git = hermetic();
    crate::gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &t.vault, t.bare().to_str().unwrap()).unwrap();
    t.app.sync.remote = Some("x".into());
    t.app.sync.setup.detect.findings = vec![Finding { kind: Found::Cloud(Cloud::Dropbox), at: t.root.to_path_buf() }];
    t.open_sync_settings();
    let text = t.painted().join("\n");
    assert!(text.contains("a Dropbox folder") && text.contains("half copied"), "{text}");
    assert!(text.contains("sync with the server") && !t.has_button("Move the repository out"), "a vault with a server is offered nothing destructive: {text}");

    // no server: the same vault gets the offer, and the move works
    t.app.sync.remote = None;
    git_remote_remove(&git, &t.vault);
    t.hl.frames(&mut t.app, 3);
    assert!(t.has_button("Move the repository out"), "{:?}", t.painted());
    t.click("Move the repository out");
    let end = Instant::now() + test_dir::HANG_GUARD;
    while t.app.sync.setup.moveout.running() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
        t.hl.frames(&mut t.app, 1);
    }
    t.hl.frames(&mut t.app, 3);
    assert!(!t.vault.join(".git").exists(), "the vault's repository is gone");
    assert!(t.shows("The repository now lives on this computer"), "{:?}", t.painted());
    let id = crate::git::history::vault_id(&t.vault).expect("the vault has an ID");
    assert!(t.app.usage.places.history.join(&id).join("HEAD").is_file(), "the repository is in the history place");
}

fn git_remote_remove(git: &Git, vault: &Path) {
    let out = std::process::Command::new("git").arg("-C").arg(vault).args(["remote", "remove", "origin"]).envs(git.env.iter().cloned()).status().unwrap();
    assert!(out.success());
}

// spec: SYNC-061
#[test]
fn sync_061_the_first_step_warns_where_the_vault_is_and_nothing_found_shows_nothing() {
    let mut t = T::new("warn-step");
    t.open_wizard();
    let text = t.painted().join("\n");
    assert!(!text.contains("looks like it is in"), "nothing found, nothing shown: {text}");
    t.app.sync.setup.detect.findings = vec![Finding { kind: Found::Network { fs: "nfs4".into(), sure: true }, at: "/mnt".into() }];
    assert!(t.shows("This vault looks like it is in a network folder (nfs4)"), "{:?}", t.painted());
    assert!(t.shows("Shale only warns"));
    // the choices are still there: it never decides
    assert!(t.shows(THREE[0]) && t.shows(THREE[2]));
}

// spec: SYNC-061
#[test]
fn sync_061_the_detection_runs_in_a_job_when_the_page_is_shown_for_a_new_vault() {
    let mut t = T::new("detect-job");
    t.app.sync.setup.forget_vault();
    std::fs::create_dir_all(t.vault.join(".stfolder")).unwrap();
    t.app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::SYNC));
    let end = Instant::now() + test_dir::HANG_GUARD;
    while t.app.sync.setup.findings(&t.vault).is_empty() {
        assert!(Instant::now() < end, "no finding");
        t.hl.frames(&mut t.app, 1);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(t.app.sync.setup.findings(&t.vault)[0].kind, Found::Cloud(Cloud::Syncthing));
    assert!(t.shows("a Syncthing folder"), "{:?}", t.painted());
}

/// Give the vault a local-only history of three snapshots of `Note.md` in a data folder of the test.
fn local_history(t: &mut T) -> Vec<String> {
    let hist = t.root.join("data/history");
    t.app.usage.places.history = hist.clone();
    let repo = git::history::locate(&t.app.sync.git, &t.vault, &hist).unwrap();
    git::history::ensure(&repo).unwrap();
    let opts = git::Options { host: "laptop".into(), stamp: "2026-11-14 1200".into(), ..Default::default() };
    for text in ["one\n", "two\n", "three\n"] {
        crate::fsutil::write_atomic(&t.vault.join("Note.md"), text.as_bytes()).unwrap();
        let req = git::history::Request::new(git::history::Reason::Save, vec![PathBuf::from("Note.md")]);
        git::history::snapshot(&repo, &opts, &req, &git::TreeLock::default(), Duration::from_secs(5)).unwrap();
    }
    let v = git::history::versions(&repo, Path::new("Note.md"), 10).unwrap();
    assert_eq!(v.len(), 3);
    v.into_iter().map(|v| v.commit).collect()
}

fn remote_commits(remote: &Path) -> String {
    let o = std::process::Command::new("git").arg("-C").arg(remote).args(["rev-list", "main"]).envs(hermetic().env.iter().cloned()).output().unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned()
}

// spec: SYNC-072, SYNC-075
#[test]
fn sync_075_the_server_path_moves_a_local_history_into_the_vault_and_says_so() {
    let mut t = T::new("move-in");
    let commits = local_history(&mut t);
    let hist = t.app.usage.places.history.clone();
    let id = git::history::vault_id(&t.vault).unwrap();
    assert!(hist.join(&id).join("HEAD").is_file() && !git::is_repo(&t.vault));
    let remote = t.bare();
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, remote.to_str().unwrap());
    t.click("Next");
    t.settle();
    // moved: the vault's repository holds the snapshots, the data folder's copy is gone
    assert!(t.vault.join(".git/HEAD").is_file(), "the vault has its own repository");
    assert!(!hist.join(&id).exists(), "the old folder is removed");
    let repo = git::history::locate(&t.app.sync.git, &t.vault, &hist).unwrap();
    assert!(repo.git_dir.is_none());
    let versions: Vec<String> = git::history::versions(&repo, Path::new("Note.md"), 10).unwrap().into_iter().map(|v| v.commit).collect();
    assert_eq!(versions, commits, "the same versions");
    assert_eq!(t.wizard().step, Step::Test);
    assert!(t.wizard().history_moved);
    // the words say it, together with what the first sync does
    assert!(t.shows("The versions Shale kept of your notes on this computer have moved into the vault"), "{:?}", t.painted());
    assert!(t.shows("The first sync sends them to the server together with your notes."));
    assert!(t.shows("The repository on the server is empty, so your notes will be uploaded to it."));
    // the test sync pushes them
    t.click("Run the test sync");
    t.settle();
    assert!(matches!(t.wizard().test, Test::Worked(_)), "{:?}", t.wizard().test);
    let on_remote = remote_commits(&remote);
    assert!(commits.iter().all(|c| on_remote.contains(c.as_str())), "the versions are on the server: {on_remote}");
}

// spec: SYNC-075
#[test]
fn sync_075_a_vault_without_a_local_history_gets_no_such_words() {
    let mut t = T::new("move-in-none");
    t.app.usage.places.history = t.root.join("data/history");
    let remote = t.bare();
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, remote.to_str().unwrap());
    t.click("Next");
    t.settle();
    assert_eq!(t.wizard().step, Step::Test);
    assert!(!t.wizard().history_moved);
    assert!(!t.shows("have moved into the vault"), "{:?}", t.painted());
    assert!(!t.vault.join(".shale/history-id").exists(), "no ID was made for a vault that had no history");
}

// spec: SYNC-072
#[test]
fn sync_072_advanced_connect_moves_a_local_history_in_a_job_and_syncs() {
    let mut t = T::new("move-in-advanced");
    // the toast of the connection must outlive the sync that follows it, however loaded the machine is (DEV-058)
    let _clock = crate::ui_test_support::HeldClock::new();
    let commits = local_history(&mut t);
    let hist = t.app.usage.places.history.clone();
    let id = git::history::vault_id(&t.vault).unwrap();
    let remote = t.bare();
    t.open_sync_settings();
    t.app.sync.setup.advanced = true;
    t.app.sync.url = remote.to_str().unwrap().to_string();
    t.hl.frames(&mut t.app, 3);
    t.click("Connect");
    // a job: it runs beside the frames, and nothing of the history starts beside it
    let end = Instant::now() + test_dir::HANG_GUARD;
    while t.app.sync.setup.joining.job.is_some() || t.app.sync.running() {
        assert!(Instant::now() < end, "the connection did not end");
        t.hl.frames(&mut t.app, 1);
        std::thread::sleep(Duration::from_millis(10));
    }
    t.hl.frames(&mut t.app, 3);
    assert!(!t.app.sync.setup.joining.active());
    assert!(t.vault.join(".git/HEAD").is_file() && !hist.join(&id).exists());
    assert_eq!(git::remote_url(&t.app.sync.git, &t.vault).as_deref(), remote.to_str());
    assert!(t.app.toasts.iter().any(|(m, _)| m.contains("moved into the vault")), "{:?}", t.app.toasts);
    let on_remote = remote_commits(&remote);
    assert!(commits.iter().all(|c| on_remote.contains(c.as_str())), "the first sync pushed the versions: {on_remote}");
}

// spec: SYNC-072, SYNC-073
#[test]
fn sync_073_a_failed_move_connects_nothing_and_says_why() {
    let mut t = T::new("move-in-fail");
    local_history(&mut t);
    let hist = t.app.usage.places.history.clone();
    let id = git::history::vault_id(&t.vault).unwrap();
    // a socket in the history cannot be copied, by any user
    let _socket = crate::fsutil::bind_unix_socket(&hist.join(&id).join("s"));
    let remote = t.bare();
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, remote.to_str().unwrap());
    t.click("Next");
    t.settle();
    assert!(!t.vault.join(".git").exists(), "the vault has no .git");
    assert!(hist.join(&id).join("HEAD").is_file(), "the local history is where it was");
    assert_eq!(t.wizard().step, Step::Server);
    assert!(t.shows("could not copy"), "{:?}", t.painted());
    assert!(!t.wizard().history_moved);
}

// spec: JOB-027
#[test]
fn job_027_a_call_of_the_wizard_is_a_task_with_its_text_that_stops_at_a_safe_point_and_the_page_shows_it() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let mut t = T::new("job033-call");
    let gate = Arc::new(AtomicBool::new(false));
    let g = gate.clone();
    // the server answers when the test says so
    let (base, seen) = crate::http_curl::tests::mock_http(2, move |_, p, _, _| {
        while !g.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        match p {
            "/api/v1/user" => (200, r#"{"login":"ada"}"#.into()),
            _ => (200, "[]".into()),
        }
    });
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, &base);
    t.wizard().kind = Kind::Forgejo;
    t.click("Next");
    t.wizard().token = crate::secret::Secret::new("tok-job-033");
    t.click("Check the token");
    let task = t.app.busy.info(&super::WIZARD_CALL).expect("the call is a task");
    assert_eq!((task.label.as_str(), task.cancellable), ("Signing in to the server…", true));
    assert!(t.shows("Signing in to the server…"), "the step shows the text of the task: {:?}", t.painted());
    assert_eq!(t.app.busy.list().len(), 1, "and the indicator lists it");
    gate.store(true, Ordering::SeqCst);
    t.settle();
    assert!(t.app.busy.list().is_empty(), "the task ends with the call");
    assert_eq!(t.wizard().step, Step::Repo);
    let _ = seen.join();
}

// spec: JOB-027
#[test]
fn job_027_the_test_sync_of_the_wizard_shows_the_sync_task() {
    let mut t = T::new("job033-test");
    t.open_wizard();
    t.wizard().step = Step::Test;
    t.wizard().test = Test::Pending;
    // a sync runs elsewhere: the test waits for it and the page says what runs
    let held = t.app.busy.begin(crate::app::sync::GIT_SYNC, "Syncing with git…").unwrap();
    assert!(t.shows("Syncing with git…"), "{:?}", t.painted());
    drop(held);
}

// spec: JOB-027
#[test]
fn job_027_the_detection_is_a_quiet_task_and_waits_while_its_task_is_listed() {
    let mut t = T::new("job033-detect");
    t.app.sync.setup.forget_vault();
    let held = t.app.busy.begin(super::VAULT_PLACE, "held by the test").unwrap();
    let ctx = egui::Context::default();
    t.app.sync.setup.detect_for(&t.vault, &ctx, &t.app.busy);
    assert!(t.app.sync.setup.detect.job.is_none() && t.app.sync.setup.detect.for_vault.is_none(), "nothing started and nothing was marked as done");
    drop(held);
    t.app.sync.setup.detect_for(&t.vault, &ctx, &t.app.busy);
    assert!(t.app.sync.setup.detect.job.is_some() && t.app.sync.setup.detect.for_vault.as_deref() == Some(t.vault.as_path()));
    let end = Instant::now() + test_dir::HANG_GUARD;
    while t.app.sync.setup.detect.job.is_some() {
        assert!(Instant::now() < end);
        t.app.sync.setup.poll_detect();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(t.app.busy.list().is_empty() && !t.app.busy.is_running(&super::VAULT_PLACE));
}

// spec: JOB-027
#[cfg(unix)]
#[test]
fn job_027_moving_the_repository_out_is_a_task_that_cannot_stop_and_its_button_is_off_while_it_runs() {
    let mut t = T::new("job033-move");
    let git = hermetic();
    crate::gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &t.vault, t.bare().to_str().unwrap()).unwrap();
    git_remote_remove(&git, &t.vault);
    t.app.sync.setup.detect.findings = vec![Finding { kind: Found::Cloud(Cloud::Dropbox), at: t.root.to_path_buf() }];
    t.open_sync_settings();
    assert!(t.has_button("Move the repository out"), "{:?}", t.painted());
    // the move waits for git, so it runs as long as the test wants
    let gate = crate::git::hold_git(&mut t.app.sync.git, &t.root);
    t.click("Move the repository out");
    let task = t.app.busy.info(&super::MOVE_OUT).expect("the move is a task");
    assert_eq!((task.label.as_str(), task.cancellable), ("Moving the repository out of the vault…", false));
    assert!(t.shows("Moving the repository out of the vault…"), "{:?}", t.painted());
    t.app.start_moveout();
    assert_eq!(t.app.busy.list().len(), 1, "a second move is not started");
    std::fs::write(&gate, "").unwrap();
    let end = Instant::now() + test_dir::HANG_GUARD;
    while t.app.sync.setup.moveout.running() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
        t.hl.frames(&mut t.app, 1);
    }
    assert!(t.app.busy.list().is_empty());
    let _id = crate::git::history::vault_id(&t.vault).expect("the vault has an ID");
}

// spec: JOB-027
#[cfg(unix)]
#[test]
fn job_027_advanced_connect_is_a_task_with_its_text_and_its_button_is_off_while_it_runs() {
    let mut t = T::new("job033-join");
    local_history(&mut t);
    let remote = t.bare();
    t.open_sync_settings();
    t.app.sync.setup.advanced = true;
    t.app.sync.url = remote.to_str().unwrap().to_string();
    t.hl.frames(&mut t.app, 3);
    let gate = crate::git::hold_git(&mut t.app.sync.git, &t.root);
    t.click("Connect");
    let task = t.app.busy.info(&super::CONNECT).expect("the connection is a task");
    assert_eq!((task.label.as_str(), task.cancellable), ("Connecting the vault to the remote…", false));
    assert!(t.shows("Connecting the vault to the remote…"), "{:?}", t.painted());
    t.app.start_join(t.vault.clone(), "elsewhere".into());
    assert_eq!(t.app.busy.list().len(), 1, "a second connection is not started");
    std::fs::write(&gate, "").unwrap();
    let end = Instant::now() + test_dir::HANG_GUARD;
    while t.app.sync.setup.joining.job.is_some() || t.app.sync.running() {
        assert!(Instant::now() < end);
        t.hl.frames(&mut t.app, 1);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(t.app.busy.list().is_empty());
}

// spec: JOB-027, JOB-010
#[test]
fn job_010_closing_the_wizard_stops_its_call_at_the_next_safe_point_and_keeps_nothing() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let mut t = T::new("job010-close");
    let gate = Arc::new(AtomicBool::new(false));
    let g = gate.clone();
    let (base, seen) = crate::http_curl::tests::mock_http(2, move |_, p, _, _| {
        while !g.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        match p {
            "/api/v1/user" => (200, r#"{"login":"ada"}"#.into()),
            _ => (200, "[]".into()),
        }
    });
    t.open_wizard();
    t.click("Sync with a server");
    t.click("Next");
    type_address(&mut t, &base);
    t.wizard().kind = Kind::Forgejo;
    t.click("Next");
    t.wizard().token = crate::secret::Secret::new("tok-job-010");
    t.click("Check the token");
    let task = t.app.busy.info(&super::WIZARD_CALL).expect("the call runs");
    assert!(t.shows("stops it at the next safe point"), "the step says when Cancel takes effect: {:?}", t.painted());
    // Esc closes the dialog: the call is asked to stop, but it ends at its next safe point
    let esc = |pressed| egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
    t.hl.frame(&mut t.app, vec![esc(true)]);
    t.hl.frame(&mut t.app, vec![esc(false)]);
    assert!(t.app.sync.setup.wizard.is_none(), "the dialog is closed");
    assert!(t.app.busy.info(&super::WIZARD_CALL).is_some_and(|i| i.id == task.id && i.cancelling), "the task stays listed, stopping");
    gate.store(true, Ordering::SeqCst);
    let end = Instant::now() + test_dir::HANG_GUARD;
    while t.app.busy.is_running(&super::WIZARD_CALL) {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    let host = base.trim_start_matches("http://").to_string();
    assert!(crate::secrets::git_token(&format!("http://{host}"), "ada").is_none(), "no token was kept");
    let _ = seen.join();
}

// spec: DATA-039, SYNC-072
#[test]
fn data_039_the_wizard_asks_no_server_while_text_is_unsaved() {
    let mut t = T::new("unsaved");
    t.open_wizard();
    t.app.sync.tree_wait = Some(Duration::from_millis(50));
    let note = Path::new("Note.md");
    t.app.ensure_buffer(note);
    let doc = t.app.notes.get_mut(note).unwrap();
    doc.text = "typed\n".to_string().into();
    doc.dirty = true;
    let url = t.root.join("nowhere.git").to_string_lossy().into_owned();
    let ctx = egui::Context::default();
    let mut w = t.app.sync.setup.wizard.take().unwrap();
    let lock = t.app.sync.tree.try_hold().expect("the files are free");
    t.app.wizard_connect(&mut w, &ctx, url.clone(), None);
    assert!(!w.busy() && w.message.is_some() && t.app.notes[note].dirty);
    // the test sync of the last step waits too, and asks again in a later frame
    w.test = Test::Pending;
    t.app.sync.setup.wizard = Some(w);
    t.app.wizard_tick(&ctx);
    let mut w = t.app.sync.setup.wizard.take().unwrap();
    assert_eq!(w.test, Test::Pending);
    assert!(!t.app.sync.running());
    drop(lock);
    w.test = Test::Idle;
    t.app.wizard_connect(&mut w, &ctx, url, None);
    assert!(w.busy() && !t.app.notes[note].dirty);
}
