//! The window side of a command that the command line sends (CLI-035), in the headless whole window: the
//! socket and the protocol are tested in `instance.rs` and `cli/instance.rs`.

use super::{Options, ShaleApp};
use crate::actions::lock::VaultLock;
use crate::actions::remote::Request;
use crate::actions::test_support::{git, hermetic_git};
use crate::actions::{Failure, Outcome};
use crate::instance::{self, CallError};
use crate::ui_test_support::{poll_until, Headless};
use std::path::{Path, PathBuf};

struct W {
    app: ShaleApp,
    hl: Headless,
    base: test_dir::TestDir,
    data: PathBuf,
    vault: PathBuf,
}

type Sent = (Vec<String>, Result<Result<Outcome, Failure>, CallError>);

impl W {
    /// A window with the vault `vault` of the test open, holding its lock shared as the real one does.
    fn new(tag: &str, make: impl FnOnce(&Path)) -> W {
        let base = test_dir::TestDir::new(&format!("remote-{tag}"));
        let vault = base.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        make(&vault);
        let data = base.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.clone()), view: None, keys: None }, false);
        app.sync.git = hermetic_git();
        app.vault_lock = Some(VaultLock::acquire(&data, &vault, true, None).unwrap().unwrap());
        app.handover = Some(instance::listen(&data).unwrap());
        let mut w = W { app, hl: Headless::new_held(), base, data, vault };
        w.hl.frames(&mut w.app, 3);
        w
    }

    /// What `shale <args>` does with `--instance require` from the folder of the test, while the window runs frames.
    fn send(&mut self, args: &[&str]) -> Sent {
        let sender = self.start(args, false);
        self.wait_for(sender)
    }

    /// Run frames until the answer of a command that `start` sent is there.
    fn wait_for(&mut self, sender: std::thread::JoinHandle<Sent>) -> Sent {
        poll_until("the answer of the window", || {
            self.hl.frame(&mut self.app, vec![]);
            sender.is_finished()
        });
        sender.join().unwrap()
    }

    /// The same command from an AI tool (`shale mcp`) when `mcp`; the answer is not waited for.
    fn start(&mut self, args: &[&str], mcp: bool) -> std::thread::JoinHandle<Sent> {
        let typed: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let crate::cli::parse::Parsed::Command(inv) = crate::cli::parse::parse(&typed) else { panic!("a command: {args:?}") };
        let (mut request, data) = (Request::of(&inv, &self.base), self.data.clone());
        request.mcp = mcp;
        std::thread::spawn(move || {
            let mut lines = Vec::new();
            let sent = instance::run_action(&data, &request, &mut |l| lines.push(l.to_string()));
            (lines, sent)
        })
    }

    /// Click the button named `label` of the dialog on the screen.
    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), eframe::egui::PointerButton::Primary);
    }

    fn exclusive_is_free(&self) -> bool {
        VaultLock::acquire(&self.data, &self.vault, false, None).unwrap().is_some()
    }
}

// spec: CLI-035
#[test]
fn cli_035_unsaved_typing_is_on_disk_before_the_command_runs() {
    let mut w = W::new("flush", |v| std::fs::write(v.join("N.md"), "disk\n").unwrap());
    w.app.open(Path::new("N.md"), false);
    let doc = w.app.notes.get_mut(Path::new("N.md")).unwrap();
    doc.text = "typed\n".into();
    doc.dirty = true;
    let at = w.vault.to_string_lossy().into_owned();
    let (_, sent) = w.send(&["vault", "check", "--instance", "require", "--vault", &at]);
    assert_eq!(sent.unwrap().unwrap().exit(), crate::cli::exit::Exit::Done);
    assert_eq!(crate::note_props::unstamped(&crate::fsutil::read_to_string(w.vault.join("N.md")).unwrap()), "typed\n");
    assert!(!w.app.notes[Path::new("N.md")].dirty);
}

// spec: DATA-039, CLI-035
#[test]
fn data_039_a_command_that_reads_the_notes_does_not_run_while_they_are_unsaved() {
    let mut w = W::new("unsaved", |v| std::fs::write(v.join("N.md"), "disk\n").unwrap());
    w.app.sync.tree_wait = Some(std::time::Duration::from_millis(50));
    w.app.open(Path::new("N.md"), false);
    let doc = w.app.notes.get_mut(Path::new("N.md")).unwrap();
    doc.text = "typed\n".into();
    doc.dirty = true;
    let at = w.vault.to_string_lossy().into_owned();
    let args = ["export", "docx", "N.md", "-o", "N.docx", "--instance", "require", "--vault", &at];
    let lock = w.app.sync.tree.try_hold().expect("the files are free");
    let failure = w.send(&args).1.unwrap().unwrap_err();
    assert_eq!(failure.exit, crate::cli::exit::Exit::Busy);
    assert_eq!(failure.message, crate::i18n::tr("flush-busy"));
    assert!(w.app.notes[Path::new("N.md")].dirty);
    drop(lock);
    // it runs now (with or without pandoc on this computer), and the text is on disk first
    let (_, sent) = w.send(&args);
    assert!(sent.unwrap().err().is_none_or(|f| f.message != crate::i18n::tr("flush-busy")));
    assert!(!w.app.notes[Path::new("N.md")].dirty);
}

// spec: CLI-035, CLI-013, CLI-018
#[test]
fn cli_035_a_command_that_changes_the_vault_takes_the_windows_own_lock_and_gives_it_back_as_shared() {
    let mut w = W::new("import", |v| std::fs::create_dir_all(v.join(".shale")).unwrap());
    assert!(!w.exclusive_is_free(), "the window holds the vault");
    std::fs::write(w.base.join("Notes.md"), "# Imported\n").unwrap();
    let (notes, at) = (w.base.join("Notes.md").to_string_lossy().into_owned(), w.vault.to_string_lossy().into_owned());
    let (lines, sent) = w.send(&["import", "files", &notes, "--folder", "Inbox", "--instance", "require", "--vault", &at]);
    let done = sent.unwrap().unwrap();
    assert!(done.text.ends_with("Imported 1 note into “Inbox”."), "{}", done.text);
    assert!(lines.iter().any(|l| l.contains("importing 1 item(s)")), "{lines:?}");
    assert!(w.vault.join("Inbox").is_dir());
    assert!(!w.exclusive_is_free(), "shared again: no other command can change the vault while the window has it");
    assert!(VaultLock::acquire(&w.data, &w.vault, true, None).unwrap().is_some(), "(a shared holder is welcome)");
    assert!(w.app.busy.list().is_empty(), "the task of the command ended with it");
}

// spec: CLI-035, CLI-018
#[test]
fn cli_035_vault_check_fix_is_refused_in_the_window_and_a_second_run_of_the_same_command_is_busy() {
    let mut w = W::new("refused", |v| std::fs::create_dir_all(v.join(".shale")).unwrap());
    let at = w.vault.to_string_lossy().into_owned();
    let (_, sent) = w.send(&["vault", "check", "--fix", "--instance", "require", "--vault", &at]);
    let failure = sent.unwrap().unwrap_err();
    assert_eq!(failure.exit, crate::cli::exit::Exit::Refused);
    assert!(failure.message.contains("Settings → Vault → Rename all"), "{}", failure.message);
    // a command of the same kind that runs already is busy (CLI-018)
    let _running = w.app.busy.begin(crate::busy::Key::new("cli-command").with("vault.check"), "Running “shale vault check” from the command line…").unwrap();
    let (_, sent) = w.send(&["vault", "check", "--instance", "require", "--vault", &at]);
    assert_eq!(sent.unwrap().unwrap_err().exit, crate::cli::exit::Exit::Busy);
}

// spec: CLI-035, CLI-018
#[test]
fn cli_035_sync_now_is_the_windows_own_sync_and_the_answer_is_its_report() {
    let mut w = W::new("sync", |v| {
        let (g, remote) = (hermetic_git(), v.parent().unwrap().join("remote.git"));
        std::fs::create_dir_all(&remote).unwrap();
        git(&g, &remote, &["init", "--quiet", "--bare"]);
        git(&g, v, &["init", "--quiet"]);
        std::fs::write(v.join("A.md"), "a\n").unwrap();
        git(&g, v, &["add", "-A"]);
        git(&g, v, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "a"]);
        git(&g, v, &["remote", "add", "origin", remote.to_str().unwrap()]);
        git(&g, v, &["push", "--quiet", "-u", "origin", "main"]);
        std::fs::write(v.join("B.md"), "b\n").unwrap();
    });
    let at = w.vault.to_string_lossy().into_owned();
    let (lines, sent) = w.send(&["sync", "now", "--json", "--vault", &at]);
    let done = sent.unwrap().unwrap();
    // what the window's own sync did is what the command prints (the same words as `shale sync now` in a process of its own)
    assert_eq!((done.data["committed"].clone(), done.data["pushed"].clone()), (1.into(), true.into()), "{}", done.text);
    assert_eq!(lines, [format!("syncing {}", crate::known_vaults::canonical(&w.vault).display())]);
    assert!(matches!(&w.app.sync.last, Some((_, Ok(_)))), "it was the sync of the window: {:?}", w.app.sync.last);
    assert!(!w.exclusive_is_free(), "the window holds its lock shared again");
    // the vault that is not a repository, said as the command says it
    let plain = w.base.join("plain");
    std::fs::create_dir_all(plain.join(".shale")).unwrap();
    let (_, sent) = w.send(&["sync", "now", "--vault", plain.to_str().unwrap(), "--instance", "require"]);
    assert!(sent.unwrap().unwrap_err().message.contains("is not a git repository"));
}

// spec: CLI-035
#[test]
fn cli_035_a_command_for_another_vault_than_the_open_one_runs_under_the_lock_of_that_vault() {
    let mut w = W::new("other", |v| std::fs::create_dir_all(v.join(".shale")).unwrap());
    let other = w.base.join("other");
    std::fs::create_dir_all(other.join(".shale")).unwrap();
    // another process (a sync from cron) holds the other vault: the command is busy, and the window's vault is not
    let held = VaultLock::acquire(&w.data, &other, false, None).unwrap().unwrap();
    std::fs::write(w.base.join("Notes.md"), "# Imported\n").unwrap();
    let notes = w.base.join("Notes.md").to_string_lossy().into_owned();
    let args = ["import", "files", &notes, "--folder", "Inbox", "--instance", "require", "--vault", other.to_str().unwrap()];
    let (_, sent) = w.send(&args);
    let failure = sent.unwrap().unwrap_err();
    assert_eq!(failure.exit, crate::cli::exit::Exit::Busy, "{}", failure.message);
    assert!(!other.join("Inbox").exists());
    drop(held);
    let (_, sent) = w.send(&args);
    assert_eq!(sent.unwrap().unwrap().exit(), crate::cli::exit::Exit::Done);
    assert!(other.join("Inbox").is_dir());
    assert!(!w.exclusive_is_free(), "the vault of the window is still held by it");
}

// spec: CLI-029
#[test]
fn cli_029_an_ai_tool_is_refused_while_mcp_is_off_and_a_tool_that_only_reads_runs_when_it_is_on() {
    let mut w = W::new("mcp-read", |v| std::fs::create_dir_all(v.join(".shale")).unwrap());
    let at = w.vault.to_string_lossy().into_owned();
    assert!(!w.app.cfg.mcp_enabled, "off by default");
    let sender = w.start(&["vault", "check", "--vault", &at], true);
    let failure = w.wait_for(sender).1.unwrap().unwrap_err();
    assert_eq!(failure.exit, crate::cli::exit::Exit::Refused);
    assert!(failure.message.contains("Let AI tools use Shale (MCP)"), "{}", failure.message);
    w.app.cfg.mcp_enabled = true;
    let sender = w.start(&["vault", "check", "--vault", &at], true);
    assert_eq!(w.wait_for(sender).1.unwrap().unwrap().exit(), crate::cli::exit::Exit::Done);
    // a command that is no tool (the completion scripts) is not run for an AI tool either
    let sender = w.start(&["completions", "bash"], true);
    assert_eq!(w.wait_for(sender).1.unwrap().unwrap_err().exit, crate::cli::exit::Exit::Refused);
}

// spec: CLI-029
#[test]
fn cli_029_a_tool_that_changes_things_waits_for_allow_in_the_window_and_deny_refuses_it() {
    let mut w = W::new("mcp-confirm", |v| std::fs::create_dir_all(v.join(".shale")).unwrap());
    w.app.cfg.mcp_enabled = true;
    let out = w.base.join("site").to_string_lossy().into_owned();
    let at = w.vault.to_string_lossy().into_owned();
    // nothing happens until the person answers: the question names the command
    let sender = w.start(&["export", "site", &out, "--vault", &at, "--dry-run"], true);
    poll_until("the question", || {
        w.hl.frame(&mut w.app, vec![]);
        w.hl.try_label(&mut w.app, "Allow").is_some()
    });
    assert!(!sender.is_finished() && w.app.shortcuts_blocked(), "it waits, and the keyboard belongs to the question");
    assert!(w.hl.text.iter().any(|(t, _)| t.starts_with("shale export site")), "the command is shown");
    w.click("Deny");
    let failure = w.wait_for(sender).1.unwrap().unwrap_err();
    assert_eq!((failure.exit, failure.message.contains("refused it in the Shale window")), (crate::cli::exit::Exit::Refused, true), "{}", failure.message);
    assert!(!w.app.shortcuts_blocked());
    // Allow runs it
    let sender = w.start(&["export", "site", &out, "--vault", &at, "--dry-run"], true);
    poll_until("the question again", || {
        w.hl.frame(&mut w.app, vec![]);
        w.hl.try_label(&mut w.app, "Allow").is_some()
    });
    w.click("Allow");
    assert_eq!(w.wait_for(sender).1.unwrap().unwrap().exit(), crate::cli::exit::Exit::Done);
    // an AI tool that has gone takes its question with it
    let typed: Vec<String> = ["export", "site", &out, "--vault", &at, "--dry-run"].iter().map(|s| s.to_string()).collect();
    let crate::cli::parse::Parsed::Command(inv) = crate::cli::parse::parse(&typed) else { panic!("a command") };
    let mut request = Request::of(&inv, &w.base);
    request.mcp = true;
    let mut stream = instance::socket::connect(&w.data, std::time::Duration::from_secs(1)).unwrap();
    use std::io::Write;
    stream.write_all(format!("{}\n", serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "actions/run", "params": request.to_json() })).as_bytes()).unwrap();
    poll_until("the question a third time", || {
        w.hl.frame(&mut w.app, vec![]);
        w.app.shortcuts_blocked()
    });
    drop(stream);
    poll_until("the question goes", || {
        w.hl.frame(&mut w.app, vec![]);
        !w.app.shortcuts_blocked()
    });
}

// spec: CLI-029
#[test]
fn cli_029_the_window_shows_that_an_ai_tool_is_connected_for_as_long_as_it_holds_its_connection() {
    let mut w = W::new("mcp-present", |v| std::fs::create_dir_all(v.join(".shale")).unwrap());
    assert_eq!(w.app.remote.mcp_clients(), 0);
    let connection = instance::mcp_connect(&w.data).expect("the window answers");
    poll_until("the AI tool shows", || {
        w.hl.frame(&mut w.app, vec![]);
        w.app.remote.mcp_clients() == 1
    });
    assert!(w.app.toasts.iter().any(|t| t.0.contains("An AI tool is connected")), "{:?}", w.app.toasts.iter().map(|t| &t.0).collect::<Vec<_>>());
    drop(connection);
    poll_until("the AI tool goes", || {
        w.hl.frame(&mut w.app, vec![]);
        w.app.remote.mcp_clients() == 0
    });
}

// spec: CLI-035, CLI-013
#[test]
fn cli_035_the_windows_own_sync_does_not_start_while_a_command_holds_the_vault_lock_exclusive() {
    let mut w = W::new("sync-guard", |v| {
        std::fs::create_dir_all(v.join(".shale")).unwrap();
        git(&hermetic_git(), v, &["init", "--quiet"]);
    });
    // another process holds the vault shared too, so the import (with --wait) waits for the exclusive lock and keeps running
    let other = VaultLock::acquire(&w.data, &w.vault, true, None).unwrap().unwrap();
    std::fs::write(w.base.join("Notes.md"), "# Imported\n").unwrap();
    let (notes, at) = (w.base.join("Notes.md").to_string_lossy().into_owned(), w.vault.to_string_lossy().into_owned());
    let importing = w.start(&["import", "files", &notes, "--folder", "Inbox", "--wait", "--instance", "require", "--vault", &at], false);
    poll_until("the import that waits for the lock", || {
        w.hl.frame(&mut w.app, vec![]);
        w.app.remote_changes_vault()
    });
    assert!(!w.app.start_sync_with(w.app.sync.git.clone()), "no sync of the window beside the command");
    assert!(!w.app.sync.running());
    // the command line's own `sync now` is told why, and the window's sync is not started for it either
    let (_, sent) = w.send(&["sync", "now", "--instance", "require", "--vault", &at]);
    let failure = sent.unwrap().unwrap_err();
    assert_eq!(failure.exit, crate::cli::exit::Exit::Busy);
    assert!(failure.message.contains("changes the vault"), "{}", failure.message);
    assert!(!w.app.sync.running());
    drop(other);
    assert_eq!(w.wait_for(importing).1.unwrap().unwrap().exit(), crate::cli::exit::Exit::Done);
    assert!(!w.app.remote_changes_vault(), "the guard ends with the command");
    assert!(w.app.start_sync_with(w.app.sync.git.clone()), "and the window syncs again");
}

// spec: CLI-035, CLI-033
#[cfg(unix)]
#[test]
fn cli_035_update_install_is_the_windows_own_update_and_the_window_shows_the_new_version() {
    use crate::update::logic_tests::{fake, portable_kind, state, Counts};
    use crate::update::{Phase, UpdateMode};
    let mut w = W::new("update", |v| std::fs::create_dir_all(v.join(".shale")).unwrap());
    let (backend, counts) = fake(Some("99.0.0"));
    w.app.update = state(portable_kind(), backend);
    w.app.update.busy = w.app.busy.clone();
    w.app.cfg.updates.mode = UpdateMode::Notify;
    let (lines, sent) = w.send(&["update", "install", "--instance", "require"]);
    let done = sent.unwrap().unwrap();
    assert!(done.text.starts_with("Updated to Shale 99.0.0."), "{}", done.text);
    assert_eq!((done.data["installed"].clone(), done.data["latest"].clone()), (true.into(), "99.0.0".into()));
    assert!(lines.iter().any(|l| l.contains("asking for the newest release")), "{lines:?}");
    // the window's UpdateState did it: it holds the installed version, ready for Restart now, and counted each step once
    assert!(matches!(&w.app.update.phase, Phase::Installed(i) if i.version == "99.0.0"), "{:?}", w.app.update.phase);
    assert_eq!((Counts::n(&counts.fetches), Counts::n(&counts.installs)), (1, 1));
    // a newest release that is not newer says so and installs nothing
    let (backend, counts) = fake(Some("0.0.1"));
    w.app.update = state(portable_kind(), backend);
    w.app.update.busy = w.app.busy.clone();
    let (_, sent) = w.send(&["update", "install", "--instance", "require"]);
    let done = sent.unwrap().unwrap();
    assert_eq!((done.text.as_str(), done.data["installed"].clone()), ("Shale 0.6.6 is up to date.", false.into()));
    assert_eq!(Counts::n(&counts.installs), 0);
    // a failed download is the command's failure; updates off are refused as in a process of their own
    let (backend, counts) = fake(Some("99.0.0"));
    *counts.fetch_error.lock().unwrap() = Some("the download broke".into());
    w.app.update = state(portable_kind(), backend);
    w.app.update.busy = w.app.busy.clone();
    let failure = w.send(&["update", "install", "--instance", "require"]).1.unwrap().unwrap_err();
    assert_eq!((failure.exit, failure.message.as_str()), (crate::cli::exit::Exit::Failed, "the download broke"));
    w.app.cfg.updates.mode = UpdateMode::Off;
    let failure = w.send(&["update", "install", "--instance", "require"]).1.unwrap().unwrap_err();
    assert_eq!(failure.exit, crate::cli::exit::Exit::Refused);
    assert!(failure.message.contains("updates are off in the settings"), "{}", failure.message);
}

// spec: CLI-035
#[test]
fn cli_035_publish_site_is_the_windows_own_publish_task_so_settings_and_the_command_never_run_together() {
    let mut w = W::new("publish-key", |v| std::fs::create_dir_all(v.join(".shale")).unwrap());
    let at = w.vault.to_string_lossy().into_owned();
    // the publish of Settings runs: the command is busy, and it did not start
    let settings = w.app.busy.begin(crate::site_export::job::PUBLISH, "Publishing the site…").unwrap();
    let failure = w.send(&["publish", "site", "--instance", "require", "--vault", &at]).1.unwrap().unwrap_err();
    assert_eq!(failure.exit, crate::cli::exit::Exit::Busy);
    assert!(failure.message.contains("runs already"), "{}", failure.message);
    assert_eq!(w.app.busy.list().len(), 1, "only the task of Settings");
    drop(settings);
    // reading the target in Settings is no time for a publish either
    let look = w.app.busy.begin(crate::site_export::job::PUBLISH_LOOK, "Reading the publishing target…").unwrap();
    let failure = w.send(&["publish", "site", "--instance", "require", "--vault", &at]).1.unwrap().unwrap_err();
    assert_eq!(failure.exit, crate::cli::exit::Exit::Busy);
    assert!(failure.message.contains("reading the publishing target"), "{}", failure.message);
    drop(look);
    // free: the command runs as the task of the window's publish, and says why it cannot publish (nothing is set up)
    let failure = w.send(&["publish", "site", "--instance", "require", "--vault", &at]).1.unwrap().unwrap_err();
    assert!(!failure.message.contains("runs already"), "{}", failure.message);
    assert!(w.app.busy.list().is_empty());
}
