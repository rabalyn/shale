//! The publish against real `git` and a bare repository in a temporary folder (SITE-062…SITE-076);
//! the Forgejo suite of `env_tests.rs` does the same against a real server.

use super::*;
use crate::site_export::test_support::Fixture;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// A vault that publishes to a bare repository, a hermetic git and the folder of the publish repositories.
struct Stack {
    f: Fixture,
    git: Git,
    remote: PathBuf,
    base: PathBuf,
}

const BRANCH: &str = "site";

pub(crate) fn hermetic(lfs: bool) -> Git {
    let none = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let env = [
        ("GIT_CONFIG_GLOBAL", none),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_COUNT", "3"),
        ("GIT_CONFIG_KEY_0", "init.defaultBranch"),
        ("GIT_CONFIG_VALUE_0", "main"),
        ("GIT_CONFIG_KEY_1", "protocol.file.allow"),
        ("GIT_CONFIG_VALUE_1", "always"),
        ("GIT_CONFIG_KEY_2", "core.autocrlf"),
        ("GIT_CONFIG_VALUE_2", "false"),
    ];
    let mut git = Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() };
    if !lfs {
        crate::git::hide_lfs(&mut git);
    }
    git
}

impl Stack {
    /// `lfs`: the real git-lfs, or None (with a printed note) where it is not installed (BUILD-018).
    fn new(tag: &str, lfs: bool, files: &[(&str, &str)]) -> Option<Stack> {
        if lfs && Git::default().lfs_version().is_none() {
            eprintln!("skipping: git-lfs is not installed here (CI installs it)");
            return None;
        }
        let f = Fixture::new(tag);
        let git = hermetic(lfs);
        let remote = f.root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        run(&git, &remote, &["init", "--quiet", "--bare"]);
        let base = f.root.join("data");
        let stack = Stack { f, git, remote, base };
        stack.rules(&format!("\"all_notes\": true, \"url\": {}, \"branch\": \"{BRANCH}\"", serde_json::to_string(&stack.url()).unwrap()));
        for (path, text) in files {
            stack.f.file(path, text);
        }
        Some(stack)
    }

    fn url(&self) -> String {
        self.remote.to_string_lossy().into_owned()
    }

    fn rules(&self, rules: &str) {
        self.f.publish(rules);
    }

    fn request<'a>(&'a self, device: &'a str, take_over: bool) -> Request<'a> {
        static NO_LIBRARIES: std::sync::LazyLock<crate::shapes::makers::Lookup> = std::sync::LazyLock::new(|| crate::shapes::makers::Lookup::new(Default::default(), Vec::new()));
        Request { vault: &self.f.dir, libraries: &[], makers: &NO_LIBRARIES, base: &self.base, device, take_over, without_notes: false, checked: false, notices: true, side: crate::one_state::Side::Window }
    }

    fn publish_as(&self, device: &str, take_over: bool) -> Result<Published, Failure> {
        publish(&self.git, &self.request(device, take_over), &Cancel::default(), &|_| {})
    }

    fn publish(&self) -> Result<Published, Failure> {
        self.publish_as("laptop", false)
    }

    fn remote(&self, args: &[&str]) -> String {
        run(&self.git, &self.remote, args)
    }

    /// The files of the branch on the remote.
    fn remote_files(&self) -> Vec<String> {
        self.remote(&["ls-tree", "-r", "--name-only", BRANCH]).lines().map(String::from).collect()
    }

    fn remote_tip(&self) -> String {
        self.remote(&["rev-parse", &format!("refs/heads/{BRANCH}")])
    }

    fn id(&self) -> String {
        history::vault_id(&self.f.dir).expect("the publish gave the vault an ID")
    }
}

fn run(git: &Git, dir: &Path, args: &[&str]) -> String {
    let a: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let o = git.run(dir, &a).unwrap();
    assert!(o.ok, "git {args:?} failed: {}", o.stderr);
    o.text()
}

// spec: SITE-073, SITE-072
#[test]
fn site_073_the_message_names_the_device_the_time_the_vault_id_and_its_name_and_reads_back() {
    let meta = Meta { device: Some("laptop".into()), time: Some(1_795_000_000), vault_id: Some("ab".repeat(16)), vault_name: Some("My notes".into()) };
    let text = message::compose(3, &meta);
    assert_eq!(text.lines().next(), Some("Publish My notes: 3 notes"));
    assert!(text.contains("\nShale-Device: laptop\n") && text.contains(&format!("\nShale-Vault: {}\n", "ab".repeat(16))) && text.contains("\nShale-Vault-Name: My notes\n"), "{text}");
    assert!(text.contains(&format!("\nShale-Time: {}\n", message::iso(1_795_000_000))));
    assert_eq!(message::parse(&text), meta);
    // one note, and a name or a device that tries to add a line of its own
    assert_eq!(message::compose(1, &Meta { vault_name: Some("A\nShale-Vault: evil".into()), ..Default::default() }).lines().next(), Some("Publish AShale-Vault: evil: 1 note"));
    let sneaky = message::compose(1, &Meta { device: Some("pc\nShale-Vault: ffff".into()), vault_id: Some("1".repeat(32)), ..Default::default() });
    assert_eq!(message::parse(&sneaky).vault_id, Some("1".repeat(32)));
    // a message that no publish made says nothing
    assert_eq!(message::parse("Fix the typo\n\nBody text: with a colon\n"), Meta::default());
    assert_eq!(message::iso(0), "1970-01-01T00:00:00Z");
    assert_eq!(message::parse_iso("2026-11-24T14:05:09Z").map(message::iso), Some("2026-11-24T14:05:09Z".to_string()));
    assert_eq!(message::parse_iso("yesterday"), None);
    assert_eq!(message::parse_iso("2026-11-24T25:00:00Z"), None);
}

// spec: SITE-064
#[test]
fn site_064_the_address_follows_the_rules_of_git_sync_and_a_password_in_it_is_refused() {
    let s = |url: &str, branch: &str| PublishSettings { url: url.into(), branch: branch.into(), ..Default::default() };
    assert_eq!(target(&s("https://git.example.org/me/site.git", "")).unwrap(), ("https://git.example.org/me/site.git".into(), "main".into()));
    assert_eq!(target(&s("git@example.org:me/site.git", " pages ")).unwrap().1, "pages");
    // a folder path is absolute on the system it runs on (`/srv/…` has no drive on Windows)
    let folder = if cfg!(windows) { r"C:\srv\git\site.git" } else { "/srv/git/site.git" };
    assert_eq!(target(&s(folder, "main")).unwrap().0, folder);
    assert_eq!(target(&s(r"C:\srv\git\site.git", "main")).unwrap().0, r"C:\srv\git\site.git");
    assert!(target(&s("", "")).unwrap_err().contains("No address"));
    let pw = target(&s("https://me:secret@example.org/site.git", "")).unwrap_err();
    assert!(pw.contains("password") && !pw.contains("secret"), "{pw}");
    assert!(target(&s("http://example.org/site.git", "")).unwrap_err().contains("unencrypted"));
    assert!(target(&s("ext::sh -c touch /tmp/x", "")).is_err());
    assert!(target(&s("-oProxyCommand=x", "")).is_err());
    for bad in ["-x", "a b", "a..b", "a:b", "x/", "x.lock", "a~b", "/x", ".x", ""] {
        assert!(check_branch(bad).is_err(), "{bad:?}");
    }
    assert!(check_branch("release/site-1").is_ok());
}

// spec: SITE-062, SITE-063, SITE-068, SITE-073, SITE-072
#[test]
fn site_068_a_publish_is_one_commit_with_no_parent_and_the_next_one_replaces_it_with_the_notes_gone() {
    let st = Stack::new("snap", false, &[("Open.md", "Open note #pub\n"), ("Secret.md", "---\npublish: false\n---\nthe launch codes\n")]).unwrap();
    let before = crate::site_export::test_support::snapshot(&st.f.dir);
    let first = st.publish().unwrap();
    assert_eq!((first.summary.notes, first.summary.media), (1, 0));
    assert_eq!(first.summary.line(), "Published 1 note, 0 media files and 0 links; 0 links became plain text.");
    // the branch is one commit without a parent, and it is what was made
    assert_eq!(st.remote_tip(), first.commit);
    assert_eq!(st.remote(&["rev-list", "--count", BRANCH]), "1");
    assert_eq!(st.remote(&["rev-list", "--parents", "-1", BRANCH]), first.commit, "no parent");
    let files = st.remote_files();
    assert!(files.contains(&"content/open.md".to_string()) && files.contains(&"hugo.toml".to_string()) && files.iter().any(|f| f.starts_with("themes/shale/")), "{files:?}");
    assert!(!files.iter().any(|f| f.contains("secret") || f.starts_with(".shale") || f == ".shale-export.json"), "{files:?}");
    // the message names the vault, the device and the time (SITE-073, SITE-072)
    let meta = message::parse(&st.remote(&["log", "-1", "--format=%B", BRANCH]));
    assert_eq!((meta.device.as_deref(), meta.vault_id.as_deref(), meta.vault_name.as_deref()), (Some("laptop"), Some(st.id().as_str()), Some("vault")));
    assert!(meta.time.is_some_and(|t| (crate::time::now() - t).abs() < 600));
    // the repository is of its own below the data folder (SITE-063) and the vault has none
    assert!(st.base.join(st.id()).join("publish/.git").is_dir());
    assert!(!st.f.dir.join(".git").exists(), "the vault is no repository");
    // the vault changed in one file: its ID
    let after = crate::site_export::test_support::snapshot(&st.f.dir);
    let changed: Vec<_> = after.iter().filter(|a| !before.iter().any(|b| b.0 == a.0 && b.1 == a.1)).map(|a| a.0.strip_prefix(&st.f.dir).unwrap().to_string_lossy().replace('\\', "/")).collect();
    assert_eq!(changed, [".shale/history-id", ".shale/personal-scan.json"], "the ID, and the local list of clean notes of the personal-data check (SITE-099)");

    // a note is unpublished and another is new: the next snapshot has no trace of the first, in the tree or in the history
    st.f.file("Open.md", "---\npublish: false\n---\nOpen note\n");
    st.f.file("Next.md", "The next note\n");
    let second = st.publish_as("desktop", false).unwrap();
    assert_ne!(second.commit, first.commit);
    assert_eq!(st.remote(&["rev-list", "--count", BRANCH]), "1", "still one commit");
    assert!(st.remote_files().contains(&"content/next.md".to_string()) && !st.remote_files().contains(&"content/open.md".to_string()));
    assert!(st.remote(&["log", "--all", "-p", "--format=%H"]).lines().all(|l| !l.contains("Open note")), "the old note is in no commit of the remote");
    assert!(!st.remote(&["rev-list", "--all"]).contains(&first.commit), "the first snapshot is in no branch of the remote");
    assert_eq!(message::parse(&st.remote(&["log", "-1", "--format=%B", BRANCH])).device.as_deref(), Some("desktop"), "the last publish wins (SITE-072)");
}

fn run_fails(st: &Stack, args: &[&str]) -> bool {
    let a: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    !st.git.run(&st.remote, &a).unwrap().ok
}

// spec: SITE-072, SITE-074
#[test]
fn site_074_a_target_of_another_vault_or_of_no_vault_asks_and_a_new_branch_or_its_own_does_not() {
    let st = Stack::new("takeover", false, &[("A.md", "a note\n")]).unwrap();
    // a branch that does not exist yet is taken without asking
    assert!(run_fails(&st, &["rev-parse", "--verify", &format!("refs/heads/{BRANCH}")]));
    let first = st.publish().unwrap();
    // the same vault again: no question
    let again = st.publish().unwrap();
    assert_eq!(st.remote_tip(), again.commit);
    assert_eq!(st.remote(&["rev-list", "--count", BRANCH]), "1");
    let last = last_published(&st.git, &st.f.dir, &st.base, &Cancel::default()).unwrap().unwrap();
    assert!(last.this_vault && last.meta.device.as_deref() == Some("laptop"));

    // another vault with its own ID publishes to the same target
    let other = Stack::new("takeover-other", false, &[("B.md", "another vault\n")]).unwrap();
    let url = st.url();
    other.rules(&format!("\"all_notes\": true, \"url\": {}, \"branch\": \"{BRANCH}\"", serde_json::to_string(&url).unwrap()));
    other.f.file(".shale/history-id", &format!("{}\n", "cd".repeat(16)));
    let refused = other.publish_as("tablet", false).unwrap_err();
    let Failure::Takeover(t) = &refused else { panic!("{refused:?}") };
    assert_eq!((t.meta.vault_id.as_deref(), t.meta.vault_name.as_deref(), t.meta.device.as_deref()), (Some(st.id().as_str()), Some("vault"), Some("laptop")));
    assert!(t.words().contains("“vault”") && t.words().contains("from laptop at "), "{}", t.words());
    assert!(refused.words().contains("--take-over"));
    assert_eq!(st.remote_tip(), again.commit, "nothing was pushed");
    let seen = last_published(&other.git, &other.f.dir, &other.base, &Cancel::default()).unwrap().unwrap();
    assert!(!seen.this_vault, "the settings say whose it is");
    // confirmed: it is taken over, and the old vault is asked from then on
    let taken = other.publish_as("tablet", true).unwrap();
    assert_eq!(st.remote_tip(), taken.commit);
    assert!(st.remote_files().contains(&"content/b.md".to_string()) && !st.remote_files().contains(&"content/a.md".to_string()));
    assert!(matches!(st.publish(), Err(Failure::Takeover(_))));
    let _ = first;

    // a branch whose last commit no publish made asks as well, and says so
    let foreign = Stack::new("takeover-foreign", false, &[("C.md", "c\n")]).unwrap();
    let work = foreign.f.root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    run(&foreign.git, &work, &["init", "--quiet"]);
    std::fs::write(work.join("README.md"), "somebody's repository\n").unwrap();
    run(&foreign.git, &work, &["add", "-A"]);
    run(&foreign.git, &work, &["-c", "user.name=x", "-c", "user.email=x@x", "commit", "--quiet", "-m", "Add a readme"]);
    run(&foreign.git, &work, &["push", "--quiet", &foreign.url(), &format!("HEAD:refs/heads/{BRANCH}")]);
    let tip = foreign.remote_tip();
    let Failure::Takeover(t) = foreign.publish().unwrap_err() else { panic!("a foreign branch asks") };
    assert_eq!(t.meta, Meta::default());
    assert!(t.words().contains("not made by a publish of Shale"), "{}", t.words());
    assert_eq!(foreign.remote_tip(), tip);
    foreign.publish_as("laptop", true).unwrap();
    assert!(!foreign.remote_files().contains(&"README.md".to_string()));
}

// spec: SITE-065
#[test]
fn site_065_a_cancelled_or_failed_publish_leaves_the_remote_as_it_was() {
    let st = Stack::new("fail", false, &[("A.md", "a note\n")]).unwrap();
    let first = st.publish().unwrap();
    st.f.file("A.md", "a changed note\n");
    // cancelled before it starts, and cancelled when it comes to the push
    let cancel = Cancel::default();
    cancel.cancel();
    assert_eq!(publish(&st.git, &st.request("laptop", false), &cancel, &|_| {}).unwrap_err(), Failure::Cancelled);
    let late = Cancel::default();
    let stop = late.clone();
    let r = publish(&st.git, &st.request("laptop", false), &late, &|step| {
        if step == "Publishing…" {
            stop.cancel();
        }
    });
    assert_eq!(r.unwrap_err(), Failure::Cancelled);
    assert_eq!(st.remote_tip(), first.commit, "the remote was not changed");
    // a remote that refuses the push (a hook that fails): the error says why and the branch is as it was
    #[cfg(unix)]
    {
        crate::test_exec::write_script(&st.remote.join("hooks/pre-receive"), "#!/bin/sh\necho 'no pushes today' >&2\nexit 1\n");
        let e = st.publish().unwrap_err();
        assert!(matches!(&e, Failure::Error(m) if m.contains("no pushes today")), "{e:?}");
        assert_eq!(st.remote_tip(), first.commit);
    }
    // an address that is nowhere
    st.rules(&format!("\"all_notes\": true, \"url\": {}, \"branch\": \"{BRANCH}\"", serde_json::to_string(&st.f.root.join("nowhere.git").to_string_lossy()).unwrap()));
    assert!(matches!(st.publish(), Err(Failure::Error(_))));
    // a stopped git is stopped: the long step is killed, not waited for
    let slow = Cancel::default();
    let stopper = slow.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        stopper.cancel();
    });
    #[cfg(unix)]
    {
        let mut git = st.git.clone();
        let dir = st.f.root.join("gate");
        std::fs::create_dir_all(&dir).unwrap();
        let _gate = crate::git::hold_git(&mut git, &dir);
        let started = std::time::Instant::now();
        assert_eq!(process::run(&git, &st.f.root, &[OsStr::new("status")], &slow).unwrap_err(), Failure::Cancelled);
        assert!(started.elapsed() < std::time::Duration::from_secs(60), "cancelled while the gate holds git (a guard against a hang, DEV-130)");
    }
    t.join().unwrap();
}

// spec: SITE-051, SITE-064, SITE-066, SITE-063
#[test]
fn site_064_a_publish_needs_the_switch_an_address_and_a_repository_of_its_own() {
    let st = Stack::new("needs", false, &[("A.md", "a note\n")]).unwrap();
    st.f.file(".shale/settings.json", "{\"version\": 1}");
    assert!(matches!(st.publish(), Err(Failure::Error(m)) if m.contains("off for this vault")));
    st.f.file(".shale/settings.json", "{\"version\": 1, \"publish\": {\"enabled\": true, \"all_notes\": true}}");
    assert!(matches!(st.publish(), Err(Failure::Error(m)) if m.contains("No address")));
    // the address the vault syncs with is never a target: a force-push there would replace the notes
    st.rules(&format!("\"all_notes\": true, \"url\": {}", serde_json::to_string(&st.url()).unwrap()));
    run(&st.git, &st.f.dir, &["init", "--quiet"]);
    run(&st.git, &st.f.dir, &["remote", "add", "origin", &format!("{}/", st.url())]);
    let before = st.f.dir.join(".git/config");
    let config = std::fs::read(&before).unwrap();
    assert!(matches!(st.publish(), Err(Failure::Error(m)) if m.contains("syncs with")));
    assert_eq!(std::fs::read(&before).unwrap(), config, "the vault's repository is never touched");
    assert!(st.remote(&["for-each-ref"]).is_empty(), "nothing was pushed");
}

// spec: SITE-036, SITE-067
#[test]
fn site_067_the_summary_counts_and_lists_every_warning_among_them_the_off_vault_files_that_did_not_resolve() {
    let st = Stack::new("summary", false, &[("A.md", "![[@Gone/x.png]] and [[B]] and [[Missing]] ![[pic.png]]\n"), ("B.md", "b\n")]).unwrap();
    st.f.bytes("pic.png", b"png");
    let done = st.publish().unwrap();
    let s = &done.summary;
    assert_eq!((s.notes, s.media), (2, 1));
    assert_eq!(s.line(), "Published 2 notes, 1 media file and 1 link; 2 links became plain text.");
    assert_eq!(s.warnings.len(), 1, "{:?}", s.warnings);
    assert!(s.warnings[0].contains("@Gone/x.png"), "{:?}", s.warnings);
    assert!(s.empty_because.is_none());
    // nothing chosen: the site is empty and says why
    st.rules(&format!("\"url\": {}, \"branch\": \"{BRANCH}\"", serde_json::to_string(&st.url()).unwrap()));
    let empty = publish(&st.git, &Request { without_notes: true, ..st.request("laptop", false) }, &Cancel::default(), &|_| {}).unwrap();
    assert_eq!(empty.summary.notes, 0);
    assert!(empty.summary.empty_because.is_some_and(|w| w.contains("No note is chosen")));
}

// spec: SITE-001
#[test]
fn site_001_an_empty_publish_pushes_the_hello_world_page() {
    let st = Stack::new("hello", false, &[("A.md", "a note\n")]).unwrap();
    st.rules(&format!("\"url\": {}, \"branch\": \"{BRANCH}\"", serde_json::to_string(&st.url()).unwrap()));
    let done = st.publish().unwrap();
    assert_eq!(done.summary.notes, 0);
    assert_eq!(st.remote_files().iter().filter(|f| f.starts_with("content/")).collect::<Vec<_>>(), ["content/_index.md"]);
    let page = st.remote(&["show", &format!("{BRANCH}:content/_index.md")]);
    assert!(page.contains("No notes are chosen for publishing yet.") && !page.contains("laptop") && !page.contains(&st.id()), "{page}");
    // a note chosen later replaces the page
    st.f.file("A.md", "#pub a note\n");
    st.rules(&format!("\"include_tags\": [\"pub\"], \"url\": {}, \"branch\": \"{BRANCH}\"", serde_json::to_string(&st.url()).unwrap()));
    st.publish().unwrap();
    assert!(!st.remote(&["show", &format!("{BRANCH}:content/_index.md")]).contains("Hello from Shale"));
}

// spec: SITE-109, SITE-074
// the break: leave out the look at `empty_because` before the push in `publish`
#[test]
fn site_109_a_site_without_notes_replaces_an_earlier_one_only_when_the_person_says_so() {
    let st = Stack::new("no-notes", false, &[("A.md", "a note\n")]).unwrap();
    let first = st.publish().unwrap();
    // the notes are not there now
    std::fs::remove_file(st.f.dir.join("A.md")).unwrap();
    let refused = st.publish().unwrap_err();
    let Failure::NoNotes(n) = &refused else { panic!("{refused:?}") };
    assert!(n.why.contains("No note is chosen") && !n.take_over);
    assert!(refused.words().contains("--without-notes"), "{}", refused.words());
    assert_eq!(st.remote_tip(), first.commit, "nothing was pushed");
    // the command refuses with the kind of a refusal, and publishes with the option
    let go = |without_notes: bool| {
        crate::site_export::cli::publish(
            &crate::site_export::cli::PublishArgs { data_dir: None, vault: st.f.dir.clone(), take_over: false, without_notes, confirm_target: true, personal_data_checked: false, no_notices: false, dry_run: false },
            &st.git,
            (&[], &crate::shapes::makers::Lookup::new(Default::default(), Vec::new())),
            &st.base,
            &Default::default(),
            &mut Vec::new(),
            &mut Vec::new(),
        )
    };
    assert!(matches!(go(false), Err(crate::site_export::cli::PublishError::Refused(_))));
    assert_eq!(st.remote_tip(), first.commit);
    go(true).unwrap();
    assert_ne!(st.remote_tip(), first.commit);
    assert!(!st.remote_files().contains(&"content/a.md".to_string()));
    // a target of another vault is asked about first, and that answer is kept
    let other = Stack::new("no-notes-other", false, &[]).unwrap();
    other.rules(&format!("\"all_notes\": true, \"url\": {}, \"branch\": \"{BRANCH}\"", serde_json::to_string(&st.url()).unwrap()));
    other.f.file(".shale/history-id", &format!("{}\n", "ab".repeat(16)));
    assert!(matches!(other.publish_as("tablet", false), Err(Failure::Takeover(_))));
    assert!(matches!(other.publish_as("tablet", true), Err(Failure::NoNotes(NoNotes { take_over: true, .. }))));
}

// spec: SITE-069, SITE-071, SITE-036
#[test]
fn site_069_media_go_to_lfs_are_uploaded_once_and_without_git_lfs_the_publish_says_so() {
    let Some(st) = Stack::new("lfs", true, &[("A.md", "listen ![[song.mp3]] and ![[pic.png]]\n")]) else { return };
    st.f.bytes("song.mp3", b"not really an mp3, but bytes");
    st.f.bytes("pic.png", b"png");
    let first = st.publish().unwrap();
    assert_eq!(first.summary.media, 2);
    // on the remote the song is a pointer, the picture is a plain file, and the song is in the LFS store
    let pointer = st.remote(&["show", &format!("{BRANCH}:static/media/files/song.mp3")]);
    assert!(pointer.starts_with("version https://git-lfs.github.com/spec/v1"), "{pointer}");
    assert_eq!(st.remote(&["show", &format!("{BRANCH}:static/media/files/pic.png")]), "png");
    let oid = pointer.lines().find_map(|l| l.strip_prefix("oid sha256:")).unwrap().to_string();
    let object = st.remote.join("lfs/objects").join(&oid[..2]).join(&oid[2..4]).join(&oid);
    assert_eq!(std::fs::read(&object).unwrap(), b"not really an mp3, but bytes");
    assert!(st.remote(&["show", &format!("{BRANCH}:.gitattributes")]).contains("*.mp3 filter=lfs"));
    // a second publish with the same file does not send it again
    let stamp = std::fs::metadata(&object).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    st.f.file("A.md", "listen again ![[song.mp3]]\n");
    st.publish().unwrap();
    assert_eq!(std::fs::metadata(&object).unwrap().modified().unwrap(), stamp, "the object was not uploaded again");
    // a song that is no longer published stays in the store until the server collects it (SITE-071)
    st.f.file("A.md", "no song\n");
    st.publish().unwrap();
    assert!(object.is_file());
    assert!(!st.remote_files().iter().any(|f| f.ends_with("song.mp3")));

    // without git-lfs the publish stops before it touches the remote, and says what to do
    let Some(plain) = Stack::new("lfs-missing", false, &[("A.md", "listen ![[song.mp3]]\n")]) else { return };
    plain.f.bytes("song.mp3", b"bytes");
    let e = plain.publish().unwrap_err();
    assert!(matches!(&e, Failure::Error(m) if m.contains("Git LFS is not installed") && m.contains("git-lfs.com")), "{e:?}");
    assert!(plain.remote(&["for-each-ref"]).is_empty());
    // and a site with no media needs none
    plain.f.file("A.md", "no media\n");
    std::fs::remove_file(plain.f.dir.join("song.mp3")).unwrap();
    plain.publish().unwrap();
}

/// The first line of a request and its body.
type Seen = (String, Vec<u8>);

/// A pretend LFS server on this computer, set as `lfs.url` of the publish: it asks for every object of a batch request to
/// be uploaded and records each request. While `hold` is set, an upload is not answered: the publish is cancelled and the
/// connection stays open until [`LfsServer::end`] (or, as a guard against a hang, for a long time).
struct LfsServer {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    hold: Arc<Mutex<Option<Cancel>>>,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<bool>>,
}

/// A test that fails before [`LfsServer::end`] leaves no server behind.
impl Drop for LfsServer {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
    }
}

impl LfsServer {
    fn start() -> LfsServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let (seen, hold, done) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(None::<Cancel>)), Arc::new(AtomicBool::new(false)));
        let (record, held_by, ended, base) = (seen.clone(), hold.clone(), done.clone(), url.clone());
        let thread = std::thread::spawn(move || {
            let mut held = Vec::new();
            // since when an upload is held: only then the server gives up, however long the publish takes before (a busy computer)
            let mut since: Option<std::time::Instant> = None;
            while !ended.load(Ordering::SeqCst) {
                // below the two minutes after which curl itself ends a transfer that stands still
                if since.is_some_and(|s| s.elapsed() > std::time::Duration::from_secs(60)) {
                    return true;
                }
                let Ok((mut stream, _)) = crate::test_net::accept_within(&listener, std::time::Duration::from_millis(50)) else { continue };
                stream.set_read_timeout(Some(std::time::Duration::from_secs(60))).unwrap();
                let (line, body) = read_request(&mut stream);
                record.lock().unwrap().push((line.clone(), body.clone()));
                if line.starts_with("PUT ") {
                    if let Some(cancel) = held_by.lock().unwrap().as_ref() {
                        cancel.cancel();
                        held.push(stream);
                        since = Some(std::time::Instant::now());
                        continue;
                    }
                }
                let answer = if line.contains("/objects/batch") { batch_answer(&base, &body) } else { String::new() };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.git-lfs+json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
            }
            false
        });
        LfsServer { url, seen, hold, done, thread: Some(thread) }
    }

    /// The method and path of every request so far.
    fn lines(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().map(|(line, _)| line.clone()).collect()
    }

    /// The server is gone; true when it had to give up waiting.
    fn end(mut self) -> bool {
        self.done.store(true, Ordering::SeqCst);
        self.thread.take().unwrap().join().unwrap()
    }
}

/// The method and path, and the body, of one request.
fn read_request(stream: &mut std::net::TcpStream) -> (String, Vec<u8>) {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        if reader.read_line(&mut head).unwrap_or(0) == 0 {
            break;
        }
    }
    let lower = head.to_ascii_lowercase();
    let length: usize = lower.lines().find_map(|l| l.strip_prefix("content-length:")).map_or(0, |n| n.trim().parse().unwrap());
    if lower.contains("expect: 100-continue") {
        reader.get_mut().write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let line = head.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    (line, body)
}

/// Every object of the batch request is to be uploaded.
fn batch_answer(base: &str, request: &[u8]) -> String {
    let mut request: serde_json::Value = serde_json::from_slice(request).unwrap();
    let mut objects = request["objects"].take();
    for object in objects.as_array_mut().unwrap() {
        let oid = object["oid"].as_str().unwrap().to_string();
        object["actions"] = serde_json::json!({"upload": {"href": format!("{base}/object/{oid}")}});
    }
    serde_json::json!({"transfer": "basic", "objects": objects}).to_string()
}

impl Stack {
    /// The git of this stack also says that the LFS server is `url`.
    fn lfs_url(&mut self, url: &str) {
        self.git.env.retain(|(k, _)| k != "GIT_CONFIG_COUNT");
        for (k, v) in [("GIT_CONFIG_COUNT", "4"), ("GIT_CONFIG_KEY_3", "lfs.url"), ("GIT_CONFIG_VALUE_3", url)] {
            self.git.env.push((k.into(), v.into()));
        }
    }

    /// The object of `content` in the LFS store of the publish repository.
    fn stored_object(&self, content: &[u8]) -> PathBuf {
        let oid = crate::digest::sha256_hex(content);
        repo_dir(&self.base, &self.id()).join(".git/lfs/objects").join(&oid[..2]).join(&oid[2..4]).join(oid)
    }
}

// spec: SITE-062, SITE-069, SEC-105, SYNC-250
#[test]
fn site_069_the_media_of_a_publish_are_sent_by_shales_transfer_also_after_an_object_was_damaged() {
    if !crate::test_net::curl_usable() {
        return;
    }
    let Some(mut st) = Stack::new("lfs-server", true, &[("A.md", "listen ![[song.mp3]]\n")]) else { return };
    let server = LfsServer::start();
    st.lfs_url(&server.url);
    let song = b"not really an mp3, but bytes".to_vec();
    st.f.bytes("song.mp3", &song);
    let first = st.publish().unwrap();
    assert_eq!(st.remote_tip(), first.commit);
    let upload = format!("PUT /object/{}", crate::digest::sha256_hex(&song));
    assert_eq!(server.lines(), ["POST /objects/batch".to_string(), upload.clone()], "nothing by git-lfs itself");
    assert_eq!(server.seen.lock().unwrap()[1].1, song);
    // the object in the publish repository is damaged, at the same size: it is made again from the file and sent whole
    std::fs::write(st.stored_object(&song), vec![b'x'; song.len()]).unwrap();
    st.publish().unwrap();
    assert_eq!(server.seen.lock().unwrap().last().unwrap(), &(upload, song.clone()));
    assert_eq!(std::fs::read(st.stored_object(&song)).unwrap(), song);
    assert!(!server.end());
}

// spec: SITE-065, SITE-069
#[test]
fn site_065_a_stop_during_the_media_upload_ends_it_and_pushes_nothing() {
    if !crate::test_net::curl_usable() {
        return;
    }
    let Some(mut st) = Stack::new("lfs-stop", true, &[("A.md", "listen ![[song.mp3]]\n")]) else { return };
    let server = LfsServer::start();
    st.lfs_url(&server.url);
    st.f.bytes("song.mp3", b"the first song");
    let first = st.publish().unwrap();
    st.f.bytes("song.mp3", b"the second song");
    let cancel = Cancel::default();
    *server.hold.lock().unwrap() = Some(cancel.clone());
    let asked = server.lines().len();
    let stopped = publish(&st.git, &st.request("laptop", false), &cancel, &|_| {});
    assert_eq!(stopped.unwrap_err(), Failure::Cancelled);
    assert_eq!(st.remote_tip(), first.commit, "nothing was pushed");
    assert_eq!(server.lines().len(), asked + 2, "one batch request and the upload that was held: {:?}", server.lines());
    assert!(!server.end(), "the publish ended by the stop, not because the server gave up");
}

// spec: SITE-069, SYNC-250
#[test]
fn site_069_a_publish_to_a_folder_makes_a_damaged_object_again_and_goes_through() {
    let Some(st) = Stack::new("lfs-folder-damaged", true, &[("A.md", "listen ![[song.mp3]]\n")]) else { return };
    let song = b"not really an mp3, but bytes".to_vec();
    st.f.bytes("song.mp3", &song);
    st.publish().unwrap();
    let oid = crate::digest::sha256_hex(&song);
    let there = st.remote.join("lfs/objects").join(&oid[..2]).join(&oid[2..4]).join(&oid);
    std::fs::write(st.stored_object(&song), vec![b'x'; song.len()]).unwrap();
    let again = st.publish().unwrap();
    assert_eq!(st.remote_tip(), again.commit);
    assert_eq!(std::fs::read(st.stored_object(&song)).unwrap(), song);
    assert_eq!(std::fs::read(&there).unwrap(), song);
}

// spec: SITE-066, SITE-076
#[test]
fn site_066_the_command_line_names_one_vault_and_the_confirmation_of_a_takeover() {
    use crate::cli::parse::{parse, Parsed};
    let words = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let command = |v: &[&str]| match parse(&words(v)) {
        Parsed::Command(i) => i,
        other => panic!("{v:?}: {other:?}"),
    };
    let message = |v: &[&str]| match parse(&words(v)) {
        Parsed::Usage(u) => u.message,
        other => panic!("{v:?}: {other:?}"),
    };
    let i = command(&["publish", "site", "--vault", "v"]);
    assert_eq!((i.command.id, i.global.vault.as_deref(), i.flag("take-over")), ("publish.site", Some(std::path::Path::new("v")), false));
    assert!(command(&["publish", "site", "--take-over", "--vault", "v"]).flag("take-over"));
    // one vault, never an output folder: there is no publishing of all vaults at once (SITE-076)
    assert_eq!(message(&["publish", "site", "o"]), "publish site takes 0 arguments, not o as well");
    assert_eq!(message(&["publish", "site", "--vault", "a", "--vault", "b"]), "one vault folder only, got a and b");
    assert!(command(&["publish", "site", "--dry-run"]).global.dry_run, "a dry run shows what the personal-data check finds (SITE-101)");
    assert_eq!(message(&["export", "site", "o", "--take-over"]), "unknown option --take-over");
}

// spec: SITE-066, SITE-074
#[test]
fn site_066_the_command_publishes_prints_the_summary_and_stops_at_a_target_of_another_vault_unless_told() {
    use crate::site_export::cli::{publish as run_publish, PublishArgs};
    let st = Stack::new("cli", false, &[("A.md", "a note ![[@Gone/x.png]]\n")]).unwrap();
    let go = |st: &Stack, take_over: bool| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let r = run_publish(
            &PublishArgs { data_dir: None, vault: st.f.dir.clone(), take_over, without_notes: false, confirm_target: true, personal_data_checked: false, no_notices: false, dry_run: false },
            &st.git,
            (&[], &crate::shapes::makers::Lookup::new(Default::default(), Vec::new())),
            &st.base,
            &Default::default(),
            &mut out,
            &mut err,
        );
        (r, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    let (r, out, err) = go(&st, false);
    r.unwrap();
    assert_eq!(out, "Published 1 note, 0 media files and 0 links; 1 link became plain text.\n");
    assert!(err.contains("shale: Writing the site…\n") && err.contains("shale: warning: A.md: @Gone/x.png"), "{err}");
    assert_eq!(st.remote(&["rev-list", "--count", BRANCH]), "1");
    // another vault's target
    let other = Stack::new("cli-other", false, &[("B.md", "b\n")]).unwrap();
    other.rules(&format!("\"all_notes\": true, \"url\": {}, \"branch\": \"{BRANCH}\"", serde_json::to_string(&st.url()).unwrap()));
    other.f.file(".shale/history-id", &format!("{}\n", "ef".repeat(16)));
    let tip = st.remote_tip();
    let (r, out, _) = go(&other, false);
    assert!(r.unwrap_err().to_string().contains("published there") && out.is_empty());
    assert_eq!(st.remote_tip(), tip);
    let (r, out, _) = go(&other, true);
    r.unwrap();
    assert!(out.starts_with("Published 1 note"));
    assert_ne!(st.remote_tip(), tip);
    // a folder that is no vault: the reason, and nothing is pushed
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let args = PublishArgs { data_dir: None, vault: st.f.root.join("nothing"), take_over: false, without_notes: false, confirm_target: true, personal_data_checked: false, no_notices: false, dry_run: false };
    assert!(run_publish(&args, &st.git, (&[], &crate::shapes::makers::Lookup::new(Default::default(), Vec::new())), &st.base, &Default::default(), &mut o, &mut e).unwrap_err().to_string().contains("is not a folder"));
}

// spec: SITE-075, SITE-064, SITE-052
#[test]
fn site_075_targets_on_one_server_and_user_share_one_keyring_entry_and_the_command_uses_the_askpass_helper() {
    use crate::git::credentials::{parse_prompt, server_key, user_of, ASKPASS_ENV};
    let a = "https://shale@Git.Example.org/me/site.git";
    let b = "https://shale@git.example.org:443/other/place.git";
    assert_eq!((server_key(a), user_of(a)), (server_key(b), user_of(b)));
    assert_eq!(server_key(a).as_deref(), Some("https://git.example.org"));
    // another host, or another user on the same host, has an entry of its own
    assert_ne!(server_key(a), server_key("https://shale@git.other.org/me/site.git"));
    assert_ne!(user_of(a), user_of("https://ada@git.example.org/me/site.git"));
    // the prompt of git for either target names the same entry
    let (pa, pb) = (parse_prompt(&format!("Password for '{a}': ")).unwrap(), parse_prompt(&format!("Password for '{b}': ")).unwrap());
    assert_eq!(pa, pb);
    // the program of the command line asks Shale for passwords, like the one of the window
    let program = crate::site_export::cli::device_git(crate::git::managed::GitChoice::Auto);
    assert!(program.env.iter().any(|(k, v)| k == "GIT_ASKPASS" && !v.is_empty()) && program.env.iter().any(|(k, v)| k == ASKPASS_ENV && v == "1"));
}

// spec: SITE-078
#[test]
fn site_078_a_second_publish_is_refused_while_one_holds_the_lock_and_a_dead_ones_lock_does_not_block() {
    let st = Stack::new("lock", false, &[("A.md", "a\n")]).unwrap();
    st.publish().unwrap();
    let id = st.id();
    let (tip, commits) = (st.remote_tip(), st.remote(&["rev-list", "--count", BRANCH]));
    let repo = repo_dir(&st.base, &id);
    let head = run(&st.git, &repo, &["rev-parse", "HEAD"]);
    let tree = std::fs::read_dir(&repo).unwrap().count();
    st.f.file("B.md", "b\n");
    // another publish is running: the second one stops at once and changes nothing
    let held = crate::fsutil::try_lock_file(&st.base.join(&id).join("publish.lock")).unwrap().expect("the lock is free");
    let steps = std::cell::RefCell::new(Vec::new());
    let r = publish(&st.git, &st.request("laptop", false), &Cancel::default(), &|s| steps.borrow_mut().push(s.to_string()));
    let Err(Failure::Error(why)) = r else { panic!("the publish must be refused") };
    assert!(why.contains("Another publish of this vault is running"), "{why}");
    assert!(steps.borrow().is_empty(), "nothing started: {:?}", steps.borrow());
    assert_eq!((st.remote_tip(), st.remote(&["rev-list", "--count", BRANCH])), (tip.clone(), commits));
    assert_eq!(run(&st.git, &repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(std::fs::read_dir(&repo).unwrap().count(), tree);
    assert!(!repo.join("B.md").exists());
    // the other one ends (or its process died: the system lets go of the lock): the file stays, the next publish goes through
    drop(held);
    assert!(st.base.join(&id).join("publish.lock").exists());
    st.publish().unwrap();
    assert_ne!(st.remote_tip(), tip);
    // and the lock of a finished publish is free again
    // (a child process that another test thread forks at this moment may still hold a copy: #659)
    let lock_path = st.base.join(&id).join("publish.lock");
    let free = crate::fsutil::eventually(|| crate::fsutil::try_lock_file(&lock_path).unwrap().is_some());
    assert!(free, "the lock of a finished publish must be free again");
}

// spec: SITE-078, SITE-066
#[test]
fn site_078_the_command_says_why_on_stderr_and_exits_with_1() {
    use crate::site_export::cli::{publish as run_publish, PublishArgs};
    let st = Stack::new("lock-cli", false, &[("A.md", "a\n")]).unwrap();
    st.publish().unwrap();
    let tip = st.remote_tip();
    let _held = crate::fsutil::try_lock_file(&st.base.join(st.id()).join("publish.lock")).unwrap().unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let r = run_publish(
        &PublishArgs { data_dir: None, vault: st.f.dir.clone(), take_over: false, without_notes: false, confirm_target: true, personal_data_checked: false, no_notices: false, dry_run: false },
        &st.git,
        (&[], &crate::shapes::makers::Lookup::new(Default::default(), Vec::new())),
        &st.base,
        &Default::default(),
        &mut out,
        &mut err,
    );
    let why = r.unwrap_err().to_string();
    assert!(why.contains("Another publish of this vault is running") && out.is_empty() && err.is_empty(), "{why}");
    assert_eq!(st.remote_tip(), tip);
    // the command turns an Err into "shale: <reason>" on stderr and exit code 1 (SITE-066)
    let mut world = crate::actions::test_support::env(&st.f.root);
    world.git = st.git.clone();
    world.base = st.base.clone();
    let missing = st.f.dir.join("missing");
    let (code, _, err) = crate::actions::test_support::cli(&["publish", "site", "--vault", missing.to_str().unwrap()], world);
    assert_eq!(code, 1);
    assert!(err.starts_with("shale: ") && err.contains("is not a folder"), "{err}");
}

// spec: SYNC-165, SEC-030
#[test]
fn sync_165_without_the_vaults_id_busy_files_leave_the_publish_target_unconfirmed_and_nothing_is_written() {
    let st = Stack::new("confirm-busy", false, &[("A.md", "a\n")]).unwrap();
    let id = st.f.dir.join(crate::git::history::ID_FILE);
    let _ = std::fs::remove_file(&id);
    let lock = crate::git::TreeLock::for_vault(&st.f.dir).try_hold().expect("the files are free");
    assert_eq!(unconfirmed_target(&st.f.dir, &st.base), Err(crate::git::history::ID_BUSY.to_string()), "never taken as confirmed");
    assert_eq!(confirm_target(&st.f.dir, &st.base, &st.url(), BRANCH), Err(crate::git::history::ID_BUSY.to_string()));
    assert!(!id.exists(), "nothing was written");
    assert_eq!(crate::git::TreeLock::for_vault(&st.f.dir).waits(), 0, "never waited for");
    drop(lock);
    assert!(unconfirmed_target(&st.f.dir, &st.base).unwrap().is_some());
}

// spec: SEC-030, SITE-066
#[test]
fn sec_030_settings_that_came_with_the_vault_publish_nowhere_until_this_computer_confirms_the_address() {
    use crate::site_export::cli::{publish as run_publish, PublishArgs};
    let st = Stack::new("confirm", false, &[("A.md", "a\n")]).unwrap();
    let go = |confirm_target: bool| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        run_publish(
            &PublishArgs { data_dir: None, vault: st.f.dir.clone(), take_over: false, without_notes: false, confirm_target, personal_data_checked: false, no_notices: false, dry_run: false },
            &st.git,
            (&[], &crate::shapes::makers::Lookup::new(Default::default(), Vec::new())),
            &st.base,
            &Default::default(),
            &mut out,
            &mut err,
        )
    };
    assert_eq!(unconfirmed_target(&st.f.dir, &st.base).unwrap(), Some((st.url(), BRANCH.to_string())));
    let why = go(false).unwrap_err().to_string();
    assert!(why.contains("not confirmed") && why.contains("--confirm-target"), "{why}");
    assert!(st.remote(&["for-each-ref"]).is_empty(), "nothing was sent");
    go(true).unwrap();
    assert!(unconfirmed_target(&st.f.dir, &st.base).unwrap().is_none(), "the confirmation is kept on this computer");
    go(false).unwrap();
    // another address or branch is another question
    st.rules(&format!("\"all_notes\": true, \"url\": {}, \"branch\": \"other\"", serde_json::to_string(&st.url()).unwrap()));
    assert!(unconfirmed_target(&st.f.dir, &st.base).unwrap().is_some());
    // a confirmation that is written into the vault means nothing
    st.f.file(".shale/publish-targets", "x\n");
    assert!(unconfirmed_target(&st.f.dir, &st.base).unwrap().is_some());
}

// spec: SEC-030
#[test]
fn sec_030_a_vault_whose_id_cannot_be_read_or_made_is_not_confirmed() {
    let st = Stack::new("confirm-no-id", false, &[("A.md", "a\n")]).unwrap();
    let id = st.f.dir.join(crate::git::history::ID_FILE);
    let _ = std::fs::remove_file(&id);
    // a folder where the ID file should be: nothing to read, and nothing can be written there
    std::fs::create_dir_all(&id).unwrap();
    assert_eq!(unconfirmed_target(&st.f.dir, &st.base).unwrap(), Some((st.url(), BRANCH.to_string())));
}

fn personal(r: Result<Published, Failure>) -> Vec<crate::personal_data::Finding> {
    match r {
        Err(Failure::Personal(found)) => found,
        other => panic!("expected the personal-data stop, got {other:?}"),
    }
}

fn no_branch(st: &Stack) -> bool {
    st.remote(&["for-each-ref", "refs/heads"]).trim().is_empty()
}

// spec: SITE-090, SITE-092
#[test]
fn site_092_a_note_with_personal_data_stops_the_publish_before_anything_is_pushed_unless_it_was_checked() {
    use crate::personal_data::Kind;
    let st = Stack::new("personal", false, &[("Plan.md", "Call Ada Example on +49 30 1234567 or write to ada@example.org.\n"), ("Clean.md", "Nothing personal here.\n")]).unwrap();
    let found = personal(st.publish());
    assert_eq!(found.iter().map(|f| (f.path.as_str(), f.kind)).collect::<Vec<_>>(), [("Plan.md", Kind::Email), ("Plan.md", Kind::Phone)]);
    assert!(no_branch(&st), "nothing was pushed");
    // checked by the person: the publish goes on
    let request = Request { checked: true, ..st.request("laptop", false) };
    publish(&st.git, &request, &Cancel::default(), &|_| {}).unwrap();
    assert!(st.remote_files().contains(&"content/plan.md".to_string()));
}

// spec: SITE-091, SITE-090
#[test]
fn site_091_a_folder_or_note_left_out_of_publishing_is_not_scanned_and_a_note_can_be_left_out_by_its_path() {
    let st = Stack::new("personal-out", false, &[("Secret/Contacts.md", "ada@example.org\n"), ("Own.md", "---\npublish: true\n---\nbob@example.org\n"), ("Clean.md", "fine\n")]).unwrap();
    st.rules(&format!("\"all_notes\": true, \"exclude_folders\": [\"Secret\"], \"exclude_notes\": [\"own.md\"], \"url\": {}, \"branch\": \"{BRANCH}\"", serde_json::to_string(&st.url()).unwrap()));
    // neither the folder nor the note (which says publish: true) is chosen, so nothing of them is scanned
    st.publish().unwrap();
    assert_eq!(st.remote_files().into_iter().filter(|f| f.starts_with("content/") && f.ends_with(".md") && !f.ends_with("_index.md")).collect::<Vec<_>>(), ["content/clean.md"]);
}

// spec: SITE-093
#[test]
fn site_093_publish_anyway_is_remembered_until_the_note_changes_and_the_other_findings_are_asked_again() {
    let st = Stack::new("personal-memory", false, &[("Plan.md", "Write to ada@example.org\n")]).unwrap();
    let found = personal(st.publish());
    // "publish anyway (I checked)" as the dialog does it
    let mut memory = crate::personal_data::Memory::load(&st.f.dir);
    memory.allow(crate::site_export::personal::SCOPE, &found);
    memory.save(crate::git::TreeGuard::shared_test(), &st.f.dir).unwrap();
    st.publish().unwrap();
    // nothing changed: publishing again does not ask again
    st.publish().unwrap();
    // the note changed: asked again, with the finding that is still there
    st.f.file("Plan.md", "Write to ada@example.org\nand to bob@example.org\n");
    let again = personal(st.publish());
    assert_eq!(again.len(), 2);
}

// spec: SITE-094
#[test]
fn site_094_the_command_refuses_and_lists_the_findings_unless_the_flag_says_they_were_checked() {
    use crate::site_export::cli::{publish as run_publish, PublishArgs};
    let st = Stack::new("personal-cli", false, &[("Plan.md", "line one\nWrite to ada@example.org\n")]).unwrap();
    let go = |checked: bool| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let r = run_publish(
            &PublishArgs { data_dir: None, vault: st.f.dir.clone(), take_over: false, without_notes: false, confirm_target: true, personal_data_checked: checked, no_notices: false, dry_run: false },
            &st.git,
            (&[], &crate::shapes::makers::Lookup::new(Default::default(), Vec::new())),
            &st.base,
            &Default::default(),
            &mut out,
            &mut err,
        );
        (r, String::from_utf8(out).unwrap())
    };
    let (r, out) = go(false);
    let message = r.unwrap_err().to_string();
    assert!(message.contains("Plan.md: e-mail address, line 2: Write to ada@example.org") && message.contains("--personal-data-checked"), "{message}");
    assert!(out.is_empty() && no_branch(&st), "nothing was published");
    let (r, out) = go(true);
    r.unwrap();
    assert!(out.starts_with("Published 1 note"), "{out}");
}

// spec: SITE-100, SITE-090
#[test]
fn site_100_a_note_that_names_a_known_contact_stops_the_publish() {
    use crate::personal_data::Kind;
    let st = Stack::new("personal-known", false, &[("Meeting.md", "Talked to Ada Lovelace today.\n"), ("People/Ada Lovelace.md", "---\nname: Ada Lovelace\ntype: contact\n---\nFriend\n"), ("Clean.md", "Only first names like Ada here.\n")])
        .unwrap();
    let found = personal(st.publish());
    assert!(found.iter().any(|f| f.path == "Meeting.md" && f.kind == Kind::KnownContact && f.line == 1), "{found:?}");
    assert!(found.iter().all(|f| f.path != "Clean.md"), "{found:?}");
    assert!(no_branch(&st), "nothing was pushed");
}

// spec: SITE-100, SITE-090, DATA-034
#[test]
fn site_100_a_contact_note_that_cannot_be_read_stops_the_publish_and_is_said() {
    use crate::personal_data::Kind;
    let st = Stack::new("personal-known-unread", false, &[("Clean.md", "Nothing about anybody.\n")]).unwrap();
    // damaged text in the address book folder: its names and addresses cannot be looked for
    st.f.bytes("Adressbuch/Anna Schmidt.md", b"---\nname: Anna Schmidt\n---\nGr\xc3\xbc\xc3\x9fe \xff Byte\n");
    let found = personal(st.publish());
    // the break: in `scan_vault` take out `list_findings`: the unread contact is then said nowhere and the clean note is published
    let list: Vec<_> = found.iter().filter(|f| f.path == crate::personal_data::VAULT_WIDE).collect();
    assert!(list.len() == 1 && list[0].kind == Kind::Unread && list[0].id == "unread-contacts" && list[0].preview.contains("Adressbuch/Anna Schmidt.md"), "{found:?}");
    assert!(found.iter().all(|f| f.path != "Clean.md"), "{found:?}");
    assert!(no_branch(&st), "nothing was pushed");
}

// spec: SITE-101, SITE-094
#[test]
fn site_101_the_command_ends_with_the_exit_code_of_a_refusal_and_dry_run_shows_the_findings_and_changes_nothing() {
    let st = Stack::new("personal-exit", false, &[("Plan.md", "line one\nWrite to ada@example.org\n"), ("Clean.md", "fine\n")]).unwrap();
    let world = || {
        let mut world = crate::actions::test_support::env(&st.f.root);
        world.git = st.git.clone();
        world.base = st.base.clone();
        world
    };
    let vault = st.f.dir.to_str().unwrap().to_string();
    let (code, out, err) = crate::actions::test_support::cli(&["publish", "site", "--vault", &vault, "--confirm-target"], world());
    assert_eq!(code, 7, "refused: {err}");
    assert!(out.is_empty() && err.contains("Plan.md: e-mail address, line 2") && err.contains("--personal-data-checked"), "{err}");
    assert!(no_branch(&st));
    // a dry run lists the findings, says what was not looked into, ends well and writes and pushes nothing
    let (code, out, err) = crate::actions::test_support::cli(&["publish", "site", "--vault", &vault, "--dry-run"], world());
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Plan.md: e-mail address, line 2: Write to ada@example.org") && out.contains("Would publish 2 notes") && out.contains("1 finding, 1 not checked yet") && out.contains("does not look into pictures or PDFs"), "{out}");
    assert!(no_branch(&st) && !st.base.join(st.id()).join("publish").exists(), "a dry run makes no repository");
    // with the flag it publishes
    let (code, _, err) = crate::actions::test_support::cli(&["publish", "site", "--vault", &vault, "--personal-data-checked"], world());
    assert_eq!(code, 0, "{err}");
    assert!(!no_branch(&st));
    // the flag remembers nothing: a dry run still lists the finding as not checked
    let (_, out, _) = crate::actions::test_support::cli(&["publish", "site", "--vault", &vault, "--dry-run"], world());
    assert!(out.contains("1 not checked yet"), "{out}");
}

// spec: SITE-101
#[test]
fn site_101_a_dry_run_changes_no_file_of_the_vault() {
    fn snapshot(dir: &std::path::Path) -> Vec<(PathBuf, Vec<u8>)> {
        let (mut out, mut todo) = (Vec::new(), vec![dir.to_path_buf()]);
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    todo.push(p);
                } else {
                    let bytes = std::fs::read(&p).unwrap();
                    out.push((p, bytes));
                }
            }
        }
        out.sort();
        out
    }
    let st = Stack::new("personal-dry-files", false, &[("Plan.md", "Write to ada@example.org\n"), ("Clean.md", "fine\n")]).unwrap();
    let mut world = crate::actions::test_support::env(&st.f.root);
    world.git = st.git.clone();
    world.base = st.base.clone();
    let before = snapshot(&st.f.dir);
    let vault = st.f.dir.to_str().unwrap().to_string();
    let (code, out, err) = crate::actions::test_support::cli(&["publish", "site", "--vault", &vault, "--dry-run"], world);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("1 not checked yet"), "{out}");
    assert!(snapshot(&st.f.dir) == before, "a dry run wrote or changed a file of the vault");
    assert!(!st.f.dir.join(".shale/personal-scan.json").exists());
}

// spec: DATA-040
#[test]
fn data_040_a_publish_while_a_holder_replaces_files_reads_again_and_removes_no_page() {
    let Some(st) = Stack::new("publish-one-state", false, &[("A.md", "a\n"), ("B.md", "b\n")]) else { return };
    st.publish().unwrap();
    let before = st.remote_files();
    st.f.file("A.md", "a, changed\n");
    let reads = crate::one_state::holder_in_the_middle(&st.f.dir, "B.md");
    st.publish().unwrap();
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(st.remote_files(), before, "the page of B is still published");
}

// spec: DATA-040
#[test]
fn data_040_a_publish_sends_nothing_while_the_files_stay_busy_and_holds_no_lock_while_it_sends() {
    let Some(st) = Stack::new("publish-one-state-busy", false, &[("A.md", "a\n")]) else { return };
    st.publish().unwrap();
    let tip = st.remote_tip();
    let tree = crate::git::TreeLock::for_vault(&crate::known_vaults::canonical(&st.f.dir));
    st.f.file("A.md", "a, changed\n");
    tree.set_reader_wait(std::time::Duration::from_millis(20));
    let held = tree.try_hold().unwrap();
    assert_eq!(st.publish().unwrap_err().words(), crate::one_state::busy_words());
    assert_eq!(st.remote_tip(), tip, "nothing was sent");
    drop(held);
    let sending = std::cell::Cell::new(false);
    publish(&st.git, &st.request("laptop", false), &Cancel::default(), &|step| {
        if step == "Publishing…" {
            sending.set(true);
            assert!(tree.try_hold().is_some(), "a note can be saved while the site is sent");
        }
    })
    .unwrap();
    assert!(sending.get() && st.remote_tip() != tip);
}

// spec: DATA-040, SEC-030
#[test]
fn data_040_an_address_that_changes_while_the_site_is_worked_out_gets_nothing() {
    let Some(st) = Stack::new("publish-one-state-target", false, &[("A.md", "a\n")]) else { return };
    st.publish().unwrap();
    let tip = st.remote_tip();
    st.f.file("A.md", "a, changed\n");
    let settings = crate::vault_state::VaultData::settings_path(&st.f.dir);
    let tree = crate::git::TreeLock::for_vault(&crate::known_vaults::canonical(&st.f.dir));
    tree.on_reading(move |at| {
        if at == crate::git::Reading::Begins {
            let text = std::fs::read_to_string(&settings).unwrap();
            assert!(text.contains("remote.git"), "{text}");
            std::fs::write(&settings, text.replace("remote.git", "other.git")).unwrap();
        }
    });
    let words = st.publish().unwrap_err().words();
    assert!(words.contains("publish settings changed"), "{words}");
    assert_eq!(st.remote_tip(), tip, "nothing was sent");
}

// spec: DATA-040, SYNC-200
#[test]
fn data_040_a_publish_is_refused_while_a_pull_is_not_finished_and_writes_nothing() {
    let Some(st) = Stack::new("publish-pending-pull", false, &[("A.md", "a\n")]) else { return };
    run(&st.git, &st.f.dir, &["init", "--quiet"]);
    let note = st.f.dir.join(".git").join(crate::git::MERGE_NOTE);
    std::fs::write(&note, "{}").unwrap();
    assert_eq!(st.publish().unwrap_err().words(), crate::i18n::tr("pull-pending"));
    assert_eq!(st.remote(&["for-each-ref"]), "", "nothing was sent");
    assert_eq!(crate::git::history::vault_id(&st.f.dir), None, "nothing was written");
    std::fs::remove_file(note).unwrap();
    st.publish().unwrap();
    assert_ne!(st.remote(&["for-each-ref"]), "");
}

// spec: PPL-061, SITE-062
#[test]
fn ppl_061_publishing_sends_no_waiting_value_even_when_a_note_links_the_file() {
    use crate::people::waiting::leak_fixture;
    let Some(stack) = Stack::new("publish-waiting", false, &[("Adressbuch/Anna.md", "---\ntype: person\ncity: Kiel\n---\n# Anna\n")]) else { return };
    stack.f.file("Home.md", &leak_fixture::linked(&stack.f.dir));
    stack.publish().unwrap();
    let files = stack.remote_files();
    assert!(files.iter().any(|f| f == "content/home.md"), "{files:?}");
    for file in &files {
        assert!(!file.contains(".waiting"), "{file}");
        let text = stack.remote(&["show", &format!("{BRANCH}:{file}")]);
        assert!(!text.contains(leak_fixture::VALUE), "{file}: {text}");
    }
}

// spec: SHAPE-113, SITE-066, CLI-035
#[test]
fn shape_113_publish_site_has_the_line_unless_no_notices_is_given_and_a_window_is_told_so() {
    use crate::actions::remote::Request as Sent;
    use crate::actions::test_support::{cli, env};
    use crate::cli::parse::{parse, Parsed};
    let drawing = crate::pdf::credits_tests::drawing();
    let st = Stack::new("makers-cli", false, &[("A.md", "![[m.excalidraw]]\n"), ("m.excalidraw", &drawing)]).unwrap();
    let settings = std::fs::read(st.f.dir.join(".shale/settings.json")).unwrap();
    let vault = st.f.dir.to_string_lossy().into_owned();
    for (more, line) in [(None, true), (Some("--no-notices"), false), (None, true)] {
        let mut args = vec!["publish", "site", "--vault", &vault, "--confirm-target", "--instance", "never"];
        args.extend(more);
        let mut world = env(&st.f.root);
        world.git = st.git.clone();
        let (code, _, err) = cli(&args, world);
        assert_eq!(code, 0, "{err}");
        assert_eq!(st.remote(&["ls-tree", "-r", "--name-only", BRANCH]).contains("data/drawing_credits.json"), line, "{more:?}");
    }
    assert_eq!(std::fs::read(st.f.dir.join(".shale/settings.json")).unwrap(), settings, "nothing is kept");
    // handed to a window, the option goes with the request; a window that does not know an option refuses the command
    let words: Vec<String> = ["publish", "site", "--no-notices"].map(String::from).to_vec();
    let Parsed::Command(typed) = parse(&words) else { panic!("a command") };
    let mut sent = Sent::from_json(&Sent::of(&typed, &st.f.root).to_json()).unwrap();
    assert!(sent.invocation().unwrap().flag("no-notices"));
    sent.opts.push(("not-there".into(), None));
    assert_eq!(sent.invocation().unwrap_err(), "publish.site has no option --not-there");
}

// spec: SHAPE-113, CLI-021
#[test]
fn shape_113_publish_site_names_the_maker_of_an_old_shape_of_a_vault_library() {
    use crate::actions::test_support::{cli, env};
    use crate::shapes::label::{DeviceLabel, Label};
    let mut scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    let label = Label::Device(DeviceLabel { device: "mine/box/a".into(), article: None, set: "1".into(), origin: Some("vault".into()), maker: None, maker_url: None, details: None, object: None });
    assert!(crate::drawing::board::write_label(&mut scene.elements[0], &label));
    let set = "format = 1\nname = \"S\"\nversion = \"1\"\nlicence = \"CC0\"\nsource = \"made up\"\nmaker = \"Copper Lamp Works\"\n";
    let st = Stack::new("makers-cli-old", false, &[("A.md", "![[m.excalidraw]]\n"), ("m.excalidraw", &scene.to_json()), (".shale/shapes/mine/set.toml", set)]).unwrap();
    let vault = st.f.dir.to_string_lossy().into_owned();
    let mut world = env(&st.f.root);
    world.git = st.git.clone();
    let (code, _, err) = cli(&["publish", "site", "--vault", &vault, "--confirm-target", "--instance", "never"], world);
    assert_eq!(code, 0, "{err}");
    assert!(st.remote(&["show", &format!("{BRANCH}:data/drawing_credits.json")]).contains("Copper Lamp Works"));
}

// The tests of #1867: the target of a publish is never the repository of the notes, however its address is written.

/// An address that no test reaches: only a rule of git turns it into a folder.
const ELSEWHERE: &str = "https://site.example.invalid/site.git";

/// The git of the person with these rules, as `url.<base>.<kind> = <address>`.
fn add_rule(git: &mut Git, base: &str, kind: &str, address: &str) {
    for (k, v) in [("GIT_CONFIG_COUNT", "4".to_string()), ("GIT_CONFIG_KEY_3", format!("url.{base}.{kind}")), ("GIT_CONFIG_VALUE_3", address.to_string())] {
        git.env.push((OsString::from(k), OsString::from(v)));
    }
}

fn bare(git: &Git, dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    run(git, dir, &["init", "--quiet", "--bare"]);
}

fn commit(git: &Git, dir: &Path, message: &str) {
    run(git, dir, &["add", "-A"]);
    run(git, dir, &["-c", "user.name=x", "-c", "user.email=x@x", "commit", "--quiet", "--allow-empty", "-m", message]);
}

fn refs(git: &Git, repo: &Path) -> String {
    run(git, repo, &["for-each-ref"])
}

impl Stack {
    fn publish_to(&self, url: &str) {
        self.rules(&format!("\"all_notes\": true, \"url\": {}, \"branch\": \"{BRANCH}\"", serde_json::to_string(url).unwrap()));
    }

    /// The vault as a repository with one commit, which is on the branch `main` of a bare repository `notes.git`; `origin` is the address.
    fn synced(&self, origin: &str) -> PathBuf {
        let notes = self.f.root.join("notes.git");
        bare(&self.git, &notes);
        run(&self.git, &self.f.dir, &["init", "--quiet"]);
        run(&self.git, &self.f.dir, &["remote", "add", "origin", origin]);
        commit(&self.git, &self.f.dir, "Add the notes");
        run(&self.git, &self.f.dir, &["push", "--quiet", &notes.to_string_lossy(), "main"]);
        notes
    }

    /// A publish, also with "take over", is refused with `words` and leaves every ref of `target` as it was.
    fn refused(&self, target: &Path, words: &str) {
        let before = refs(&self.git, target);
        for take_over in [false, true] {
            let e = self.publish_as("laptop", take_over).unwrap_err().words();
            assert!(e.contains(words), "{e}");
        }
        assert_eq!(refs(&self.git, target), before, "nothing was sent");
    }
}

// spec: SITE-063
#[test]
fn site_063_a_rule_that_turns_the_publish_address_into_the_sync_repository_is_refused() {
    // the break: take the call of `refuse_the_same_address` out of `own.rs`
    let mut st = Stack::new("own-rule", false, &[("A.md", "a\n")]).unwrap();
    let notes = st.f.root.join("notes.git");
    st.synced(&notes.to_string_lossy());
    add_rule(&mut st.git, &notes.to_string_lossy(), "insteadOf", ELSEWHERE);
    st.publish_to(ELSEWHERE);
    st.refused(&notes, "syncs with");
}

// spec: SITE-063
#[test]
fn site_063_the_same_address_in_both_is_compared_as_the_rules_resolve_it() {
    // the break: take the call of `refuse_the_same_address` out of `own.rs`
    let mut st = Stack::new("own-both", false, &[("A.md", "a\n")]).unwrap();
    let notes = st.f.root.join("notes.git");
    add_rule(&mut st.git, &notes.to_string_lossy(), "insteadOf", ELSEWHERE);
    st.synced(ELSEWHERE);
    st.publish_to(ELSEWHERE);
    st.refused(&notes, "syncs with");
}

// spec: SITE-063
#[test]
fn site_063_a_push_rule_that_leads_to_the_sync_repository_is_refused() {
    // the break: take the call of `refuse_the_same_address` out of `own.rs`
    let mut st = Stack::new("own-push", false, &[("A.md", "a\n")]).unwrap();
    let notes = st.f.root.join("notes.git");
    st.synced(&notes.to_string_lossy());
    add_rule(&mut st.git, &notes.to_string_lossy(), "pushInsteadOf", ELSEWHERE);
    st.publish_to(ELSEWHERE);
    st.refused(&notes, "syncs with");
}

// spec: SITE-063
#[test]
fn site_063_the_sync_folder_written_another_way_is_refused() {
    // the break: take the call of `refuse_the_same_address` out of `own.rs`
    let mut st = Stack::new("own-folder", false, &[("A.md", "a\n")]).unwrap();
    let notes = st.synced("../notes.git");
    let text = notes.to_string_lossy().into_owned();
    let slashes = text.replace('\\', "/").replace(' ', "%20");
    let file = format!("file://{}{slashes}", if slashes.starts_with('/') { "" } else { "/" });
    for url in [text.clone(), format!("{text}/"), text.trim_end_matches(".git").to_string(), file] {
        st.publish_to(&url);
        st.refused(&notes, "syncs with");
    }
    // a relative folder is one of the repository that it is set in: here the publish repository
    add_rule(&mut st.git, "../../../notes.git", "insteadOf", ELSEWHERE);
    st.publish_to(ELSEWHERE);
    st.refused(&notes, "syncs with");
}

// spec: SITE-063
#[cfg(unix)]
#[test]
fn site_063_a_link_to_the_sync_folder_is_refused() {
    // the break: take the call of `refuse_the_same_address` out of `own.rs`
    let st = Stack::new("own-link", false, &[("A.md", "a\n")]).unwrap();
    let notes = st.f.root.join("notes.git");
    st.synced(&notes.to_string_lossy());
    let link = st.f.root.join("link.git");
    std::os::unix::fs::symlink(&notes, &link).unwrap();
    st.publish_to(&link.to_string_lossy());
    st.refused(&notes, "syncs with");
}

// spec: SITE-063
#[test]
fn site_063_server_addresses_are_the_same_by_host_and_path() {
    // the break: let `same_repository` in `own.rs` return `super::same_address(a, b)`
    let same = |a: &str, b: &str| own::same_repository(a, Path::new("a"), b, Path::new("b"));
    for (a, b) in [
        ("git@host.example:a/b.git", "ssh://git@host.example/a/b"),
        ("git@host.example:a/b.git", "https://host.example/a/b/"),
        ("ssh://host.example:22/a/b", "ssh://other@host.example/a/b"),
        ("https://host.example/a/b", "https://HOST.example:443/A/B.git"),
        ("https://host.example:8443/a/b", "ssh://host.example/a/b"),
        ("https://host.example/a/%62", "git@host.example:a/b"),
        ("git://host.example/a/b", "https://host.example/a/b"),
    ] {
        assert!(same(a, b) && same(b, a), "{a} {b}");
    }
    for (a, b) in [
        ("https://host.example/a/b", "https://host.example:8443/a/b"),
        ("ssh://host.example:2222/a/b", "ssh://host.example/a/b"),
        ("git@host.example:a/b", "git@other.example:a/b"),
        ("git@host.example:a/b", "git@host.example:a/c"),
        ("https://host.example/a/b", "https://host.example/b"),
    ] {
        assert!(!same(a, b) && !same(b, a), "{a} {b}");
    }
}

// spec: SITE-063
#[test]
fn site_063_a_copy_of_the_sync_repository_is_refused_and_no_branch_is_made() {
    // the break: take the check with `holds_history` out of `own.rs`
    let st = Stack::new("own-copy", false, &[("A.md", "a\n")]).unwrap();
    st.synced(&st.f.root.join("notes.git").to_string_lossy());
    // an empty target has nothing to lose
    let copy = st.f.root.join("copy.git");
    bare(&st.git, &copy);
    run(&st.git, &st.f.dir, &["push", "--quiet", &copy.to_string_lossy(), "main"]);
    st.publish_to(&copy.to_string_lossy());
    st.refused(&copy, "own history");
}

// spec: SITE-063
#[test]
fn site_063_an_older_branch_or_tag_of_the_vault_at_the_target_is_refused() {
    // the break: take the check with `holds_history` out of `own.rs`
    let st = Stack::new("own-older", false, &[("A.md", "a\n")]).unwrap();
    st.synced(&st.f.root.join("notes.git").to_string_lossy());
    run(&st.git, &st.f.dir, &["-c", "user.name=x", "-c", "user.email=x@x", "tag", "-a", "-m", "kept", "kept"]);
    // another device pushed since: the newest commit of the branch is not known here
    let other = st.f.root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    run(&st.git, &other, &["init", "--quiet"]);
    commit(&st.git, &other, "From another device");
    for (n, known) in ["HEAD:refs/heads/older", "HEAD:refs/tags/light", "refs/tags/kept:refs/tags/kept"].into_iter().enumerate() {
        let target = st.f.root.join(format!("target{n}.git"));
        bare(&st.git, &target);
        run(&st.git, &other, &["push", "--quiet", &target.to_string_lossy(), "main"]);
        run(&st.git, &st.f.dir, &["push", "--quiet", &target.to_string_lossy(), known]);
        st.publish_to(&target.to_string_lossy());
        st.refused(&target, "own history");
    }
}

// spec: SITE-063, SITE-074
#[test]
fn site_063_the_publishes_of_a_site_go_through_also_when_the_vault_fetched_them() {
    // the break: let `is_publish` in `own.rs` return false
    let st = Stack::new("own-again", false, &[("A.md", "a\n")]).unwrap();
    st.synced(&st.f.root.join("notes.git").to_string_lossy());
    st.publish().unwrap();
    st.publish().unwrap();
    run(&st.git, &st.f.dir, &["fetch", "--quiet", &st.url(), BRANCH]);
    st.publish().unwrap();
    // the site of another vault asks as before, also when its commit is here
    let other = Stack::new("own-again-other", false, &[("B.md", "b\n")]).unwrap();
    other.publish_to(&st.url());
    other.publish_as("tablet", true).unwrap();
    assert!(matches!(st.publish(), Err(Failure::Takeover(_))));
    run(&st.git, &st.f.dir, &["fetch", "--quiet", &st.url(), BRANCH]);
    assert!(matches!(st.publish(), Err(Failure::Takeover(_))));
}

// spec: SITE-063
#[test]
fn site_063_a_rule_that_leads_elsewhere_still_publishes() {
    // the break: let `same_repository` in `own.rs` return true
    let mut st = Stack::new("own-elsewhere", false, &[("A.md", "a\n")]).unwrap();
    st.synced(&st.f.root.join("notes.git").to_string_lossy());
    let url = st.url();
    add_rule(&mut st.git, &url, "insteadOf", ELSEWHERE);
    st.publish_to(ELSEWHERE);
    st.publish().unwrap();
    st.publish().unwrap();
    assert!(st.remote_files().contains(&"content/a.md".to_string()));
}

// spec: SITE-063
#[test]
fn site_063_a_vault_repository_that_git_cannot_ask_publishes_nothing() {
    // the break: take the call of `refuse_the_notes_repository` out of `publish.rs`
    let st = Stack::new("own-unasked", false, &[("A.md", "a\n")]).unwrap();
    // a `.git` that Shale does not trust: git is not run in it
    std::fs::create_dir_all(st.f.dir.join(".git")).unwrap();
    st.refused(&st.remote, "could not ask");
}

// spec: SITE-063
#[cfg(unix)]
#[test]
fn site_063_a_damaged_commit_of_the_vault_at_the_target_publishes_nothing() {
    // the break: take the check with `holds_history` out of `own.rs`
    let st = Stack::new("own-damaged", false, &[("A.md", "a\n")]).unwrap();
    st.synced(&st.f.root.join("notes.git").to_string_lossy());
    let copy = st.f.root.join("copy.git");
    bare(&st.git, &copy);
    run(&st.git, &st.f.dir, &["push", "--quiet", &copy.to_string_lossy(), "main"]);
    let id = run(&st.git, &st.f.dir, &["rev-parse", "HEAD"]);
    let object = st.f.dir.join(".git").join("objects").join(&id[..2]).join(&id[2..]);
    std::fs::remove_file(&object).unwrap();
    std::fs::write(&object, b"not an object").unwrap();
    st.publish_to(&copy.to_string_lossy());
    st.refused(&copy, "vault's copy of a commit");
}
