//! The `.gitignore` editor, its preview against real `git check-ignore`, the default rules and the tracked-and-ignored
//! files (#836, SYNC-088…SYNC-094, ZAM-011).

use super::tests::{write, Env};
use super::*;
use crate::vault_state::VaultSettings;
use std::collections::BTreeSet;

fn sources() -> ignore::Sources {
    let settings = VaultSettings { people_dir: "Adressbuch".into(), ..VaultSettings::default() };
    ignore::Sources { address_books: ignore::address_book_folders(&settings), addons: "addons".into(), old: old(&["Zammad-Kontakte", "Zammad-Tickets", "Chat"]) }
}

fn old(folders: &[&str]) -> Vec<ignore::OldFolder> {
    folders.iter().map(|f| ignore::OldFolder { folder: (*f).into(), what: "old" }).collect()
}

// spec: SYNC-089, ZAM-011, DMS-063
#[test]
fn the_default_rules_cover_the_addons_folder_the_address_books_and_the_old_source_folders() {
    let rules = sources().rules();
    let patterns: Vec<&str> = rules.iter().map(|r| r.pattern.as_str()).collect();
    assert_eq!(patterns, vec!["/addons/", "/Adressbuch/", "/Zammad-Kontakte/", "/Zammad-Tickets/", "/Chat/", "/.shale/paperless.json"]);
    assert_eq!(sources().folders(), vec![".shale/paperless.json", "Adressbuch", "Chat", "Zammad-Kontakte", "Zammad-Tickets", "addons"]);
    // a folder twice is one rule; an unusable folder is none
    let s = ignore::Sources { address_books: vec!["Adressbuch".into(), "/Adressbuch/".into(), "../x".into(), String::new()], addons: "addons".into(), old: old(&["Chat", "Chat/", ".."]) };
    assert_eq!(s.rules().len(), 4);
}

// spec: SYNC-089, ZAM-011, ADDON-019
#[test]
fn addon_019_one_rule_names_the_addons_folder_and_the_old_folders_count_only_while_they_exist() {
    let dir = test_dir::TestDir::new("ignore-addons-rule");
    let data = |settings: VaultSettings| {
        let mut d = crate::vault_state::VaultData::load(&dir).0;
        d.settings = settings;
        d
    };
    let settings = VaultSettings::default();
    let config = crate::config::Config::default();
    // a vault with no old folder: the addons folder and the people folder, nothing else
    let patterns = |s: &ignore::Sources| s.rules().into_iter().map(|r| r.pattern).collect::<Vec<_>>();
    let fresh = ignore::Sources::of(&data(settings.clone()), &config);
    assert_eq!(patterns(&fresh), vec!["/addons/", "/Adressbuch/", "/.shale/paperless.json"]);
    assert_eq!(fresh.folders(), vec![".shale/paperless.json", "Adressbuch", "addons"]);
    // a vault not moved yet: the old folders that are there are read as before, except the chat folder, which the global setting
    // no longer names as a vault folder (ADDON-039): a `Chat/` of the person's own notes gets no rule
    for f in ["Zammad-Tickets", "Chat"] {
        std::fs::create_dir_all(dir.join(f)).unwrap();
    }
    let old = ignore::Sources::of(&data(settings.clone()), &config);
    assert_eq!(patterns(&old), vec!["/addons/", "/Adressbuch/", "/Zammad-Tickets/", "/.shale/paperless.json"]);
    assert_eq!(old.folders(), vec![".shale/paperless.json", "Adressbuch", "Zammad-Tickets", "addons"]);
    // the setting names the folder; one that is no folder name makes no rule
    let named = ignore::Sources::of(&data(VaultSettings { addons_folder: "Quellen/Import".into(), ..settings.clone() }), &config);
    assert_eq!(named.rules()[0].pattern, "/Quellen/Import/");
    let bad = ignore::Sources::of(&data(VaultSettings { addons_folder: "../out".into(), ..settings }), &config);
    assert!(!patterns(&bad).iter().any(|p| p.contains("out")), "{:?}", patterns(&bad));
}

// spec: SYNC-088
#[test]
fn a_folder_becomes_an_anchored_rule_with_the_special_characters_escaped() {
    assert_eq!(ignore::folder_pattern("Adressbuch").as_deref(), Some("/Adressbuch/"));
    assert_eq!(ignore::folder_pattern("Mail\\Inbox/").as_deref(), Some("/Mail/Inbox/"));
    assert_eq!(ignore::folder_pattern("a*b[1]").as_deref(), Some("/a\\*b\\[1\\]/"));
    assert_eq!(ignore::file_pattern("A/b c.md").as_deref(), Some("/A/b c.md"));
    for bad in ["", "  ", "..", "a/../b", ".git", "C:/x", "a\nb"] {
        assert_eq!(ignore::folder_pattern(bad), None, "{bad:?}");
    }
}

// spec: SYNC-088, SYNC-089
#[test]
fn the_editor_changes_only_its_own_lines_and_keeps_the_rest_byte_for_byte() {
    let text = "# my rules\n*.log\n\n!keep.log\nbuild/\n";
    let mut d = ignore::Doc::parse(text);
    assert_eq!(d.render(), text, "a file without a block is written back as it was");
    assert_eq!(d.own_patterns(), vec!["*.log", "!keep.log", "build/"]);
    assert!(d.ensure_block(&sources().rules()));
    assert!(d.add_own("*.tmp").unwrap());
    assert!(!d.add_own("*.tmp").unwrap(), "a rule that is there is not added twice");
    let out = d.render();
    assert!(out.starts_with(text), "the person's lines come first and stay: {out}");
    assert!(out.contains("/Adressbuch/\n") && out.contains(ignore::END) && out.ends_with("*.tmp\n"), "{out}");
    // a second reading gives the same document
    assert_eq!(ignore::Doc::parse(&out), d);
    // switching a rule off keeps it listed, as a comment git does not read
    assert!(d.set_on("/Adressbuch/", false));
    let out = d.render();
    assert!(out.contains("# off: /Adressbuch/\n"), "{out}");
    assert!(d.remove_own("*.log") && !d.remove_own("*.log"));
    assert!(!d.render().contains("*.log"));
    assert!(d.set_on("/Adressbuch/", true) && !d.set_on("/nothing/", true));
}

// spec: SYNC-088
#[test]
fn the_editor_refuses_a_comment_an_empty_rule_and_two_lines() {
    let mut d = ignore::Doc::default();
    assert!(d.add_own("  ").is_err());
    assert!(d.add_own("# hello").unwrap_err().contains("comment"));
    assert!(d.add_own("a\nb").is_err());
    assert!(d.add_own("\\#hash").unwrap());
    assert_eq!(d.render(), "\\#hash\n");
}

// spec: SYNC-089
#[test]
fn a_cut_block_is_the_persons_own_text_and_is_never_changed() {
    let text = "a\n# shale-ignore-begin\n/x/\nb\n";
    let d = ignore::Doc::parse(text);
    assert!(d.block().is_none());
    assert_eq!(d.render(), text);
}

// spec: SYNC-088, SYNC-089, SYNC-090
#[test]
fn the_file_is_written_only_when_the_text_changes_and_never_made_for_nothing() {
    let env = Env::new("ignore-write");
    let v = env.folder("vault");
    ignore::write(&v, &ignore::Doc::default()).unwrap();
    assert!(!v.join(ignore::FILE).exists(), "no empty .gitignore is made");
    ignore::write_raw(&v, "x\n").unwrap();
    assert_eq!(ignore::read_raw(&v).unwrap(), "x\n");
    // the expert's editor writes the text as it is
    ignore::write_raw(&v, "# only a comment\n\n\n*.a\n").unwrap();
    assert_eq!(ignore::read_raw(&v).unwrap(), "# only a comment\n\n\n*.a\n");
}

// spec: SYNC-089, ZAM-011
#[test]
fn turning_sync_on_adds_the_block_once_and_never_touches_the_persons_lines() {
    let env = Env::new("ignore-apply");
    let remote = env.bare();
    let v = env.folder("vault");
    write(&v, ignore::FILE, "# mine\n*.log\n");
    write(&v, "Adressbuch/Max.md", "---\ntype: person\n---\nMax\n");
    write(&v, "Note.md", "note\n");
    connect(&env.git, &v, remote.to_str().unwrap()).unwrap();
    assert!(ignore::apply_defaults(&v, &sources().rules()).unwrap());
    let text = ignore::read_raw(&v).unwrap();
    assert!(text.starts_with("# mine\n*.log\n"), "{text}");
    assert!(text.contains("/Adressbuch/\n") && text.contains("/Chat/\n"), "{text}");
    // a second time changes nothing, also when the person turned a rule off meanwhile
    let mut d = ignore::read(&v).unwrap();
    d.set_on("/Chat/", false);
    ignore::write(&v, &d).unwrap();
    let before = ignore::read_raw(&v).unwrap();
    assert!(!ignore::apply_defaults(&v, &sources().rules()).unwrap());
    assert_eq!(ignore::read_raw(&v).unwrap(), before);
    // the sync keeps the address book out of the history, with the push check as well
    let o = Options { private_folders: sources().folders(), ..env.opts("test") };
    let r = sync(&env.git, &v, &o, &TreeLock::default()).unwrap();
    assert!(r.pushed && r.blocked.is_empty(), "{r:?}");
    let files = env.git(&v, &["ls-files"]);
    assert!(files.contains("Note.md") && !files.contains("Adressbuch"), "{files}");
}

// spec: SYNC-089, SYNC-092, ZAM-060
#[test]
fn every_address_book_gets_a_rule_and_a_file_in_the_second_book_is_held_by_the_push_check() {
    use crate::vault_state::{AddressBook, BookKind};
    let settings = VaultSettings {
        address_books: vec![AddressBook { name: "Mine".into(), folder: "Kontakte".into(), kind: BookKind::Own }, AddressBook { name: "Work".into(), folder: "Firma/Leute/".into(), kind: BookKind::Zammad }],
        ..VaultSettings::default()
    };
    let old_dirs = test_dir::TestDir::new("ignore-books-old");
    for f in ["Zammad-Kontakte", "Zammad-Tickets", "Chat"] {
        std::fs::create_dir_all(old_dirs.join(f)).unwrap();
    }
    let mut vdata = crate::vault_state::VaultData::load(&old_dirs).0;
    vdata.settings = settings;
    let s = ignore::Sources::of(&vdata, &crate::config::Config { chat_archive_folder: "Chat".into(), ..Default::default() });
    let patterns: Vec<String> = s.rules().into_iter().map(|r| r.pattern).collect();
    assert_eq!(patterns, vec!["/addons/", "/Kontakte/", "/Firma/Leute/", "/Zammad-Tickets/", "/Zammad-Kontakte/", "/.shale/paperless.json"], "a folder of the vault that is named like the global chat folder is no source folder (ADDON-039)");
    assert!(s.folders().contains(&"Firma/Leute".to_string()));
    // the push check holds a file of the second book
    let env = Env::new("ignore-books");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Note.md", "a note\n");
    write(&v, "Firma/Leute/Berta.md", "Berta\n");
    let o = Options { private_folders: s.folders(), ..env.opts("test") };
    let r = sync(&env.git, &v, &o, &TreeLock::default()).unwrap();
    assert!(!r.pushed);
    assert_eq!(r.blocked.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["Firma/Leute/Berta.md"]);
}

// spec: SYNC-089
#[test]
fn a_new_default_rule_is_added_to_a_block_and_a_rule_turned_off_stays_off() {
    let mut d = ignore::Doc::default();
    d.ensure_block(&sources().rules()[..3]);
    d.set_on("/Adressbuch/", false);
    let missing = ignore::missing(&d, &sources().rules());
    assert_eq!(missing.iter().map(|r| r.pattern.as_str()).collect::<Vec<_>>(), vec!["/Zammad-Tickets/", "/Chat/", "/.shale/paperless.json"]);
    assert!(d.ensure_block(&sources().rules()));
    assert!(!d.ensure_block(&sources().rules()), "nothing is left to add");
    assert!(d.block().unwrap().iter().any(|e| e.pattern == "/Adressbuch/" && !e.on), "the rule turned off is still off");
    assert!(d.remove_entry("/Chat/") && !d.remove_entry("/Chat/"));
}

/// The rules of the preview test: every kind of line the editor can write and the expert may write.
const RULES: [&str; 11] = ["/Adressbuch/", "*.tmp", "Chat/", "/a b/", "\\#x.md", "/[x]/", "*.md\n!keep.md", "/docs/**/*.pdf", "build", "/Adressbuch", "a?c.md"];

const FILES: [&str; 20] = [
    "Adressbuch/Max.md",
    "Adressbuch/sub/Eva.md",
    "Note.md",
    "keep.md",
    "x.tmp",
    "deep/x.tmp",
    "Chat/room/a.md",
    "deep/Chat/a.md",
    "a b/n.md",
    "#x.md",
    "[x]/n.md",
    "x/n.md",
    "docs/a/b/c.pdf",
    "docs/c.pdf",
    "docs/a.txt",
    "build/out.bin",
    "src/build",
    "abc.md",
    "ac.md",
    "Adressbuch.md",
];

// spec: SYNC-091
#[test]
fn the_preview_agrees_with_git_check_ignore_and_with_what_git_add_leaves_out() {
    let env = Env::new("ignore-preview");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    let files: Vec<String> = FILES.iter().map(|f| f.to_string()).collect();
    for f in &files {
        write(&v, f, "x\n");
    }
    for rule in RULES {
        let p = ignore::preview(&env.git, &v, rule).unwrap();
        let shown: BTreeSet<String> = p.matched.iter().cloned().collect();
        assert_eq!(p.total, shown.len());
        // 1. git check-ignore in the vault itself, with the rule as its .gitignore
        write(&v, ignore::FILE, &format!("{rule}\n"));
        let mut c = env.git.command(&v, args!["check-ignore", "--no-index", "-z", "--stdin"]);
        c.stdin(Stdio::piped());
        let mut child = c.spawn().unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), files.join("\0").as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        let by_git: BTreeSet<String> = out.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect();
        // 2. what `git add -A` leaves out
        env.git(&v, &["add", "-A"]);
        let added: BTreeSet<String> = env.git(&v, &["ls-files"]).lines().map(String::from).collect();
        let left_out: BTreeSet<String> = files.iter().filter(|f| !added.contains(*f)).cloned().collect();
        env.git(&v, &["rm", "--cached", "-r", "--quiet", "."]);
        assert_eq!(shown, by_git, "preview and check-ignore differ for {rule:?}");
        assert_eq!(shown, left_out, "preview and git add differ for {rule:?}");
    }
    // spot checks, so that the loop is not comparing two empty sets
    let p = ignore::preview(&env.git, &v, "/Adressbuch/").unwrap();
    assert_eq!(p.matched, vec!["Adressbuch/Max.md", "Adressbuch/sub/Eva.md"]);
    let p = ignore::preview(&env.git, &v, "*.md\n!keep.md").unwrap();
    assert!(p.matched.contains(&"Note.md".to_string()) && !p.matched.contains(&"keep.md".to_string()));
}

// spec: SYNC-091
#[test]
fn the_preview_says_how_many_matches_git_tracks_already() {
    let env = Env::new("ignore-preview-tracked");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Adressbuch/Max.md", "x\n");
    write(&v, "Adressbuch/Eva.md", "x\n");
    env.git(&v, &["add", "Adressbuch/Max.md"]);
    let p = ignore::preview(&env.git, &v, "/Adressbuch/").unwrap();
    assert_eq!((p.total, p.tracked), (2, 1));
}

// spec: SYNC-091
#[test]
fn the_preview_of_a_vault_with_thousands_of_files_and_a_long_name_list_does_not_stall() {
    let env = Env::new("ignore-preview-many");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    for i in 0..3000 {
        write(&v, &format!("d{}/note {i} with a rather long name to fill the pipe of git.md", i % 30), "x\n");
    }
    let p = ignore::preview(&env.git, &v, "/d1/").unwrap();
    assert_eq!(p.total, 100);
    assert_eq!(ignore::preview(&env.git, &v, "*.md").unwrap().matched.len(), ignore::PREVIEW_LIST);
}

// spec: SYNC-093
#[test]
fn a_tracked_file_that_is_ignored_now_is_found_and_git_rm_cached_stops_tracking_it() {
    let env = Env::new("ignore-tracked");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Adressbuch/Max.md", "Max\n");
    write(&v, "Note.md", "note\n");
    assert!(sync(&env.git, &v, &env.opts("test"), &TreeLock::default()).unwrap().pushed);
    assert!(ignore::tracked_but_ignored(&env.git, &v).unwrap().is_empty());
    // the rule comes later: git keeps tracking the file, and keeps syncing it
    write(&v, ignore::FILE, "/Adressbuch/\n");
    assert_eq!(ignore::tracked_but_ignored(&env.git, &v).unwrap(), vec!["Adressbuch/Max.md"]);
    write(&v, "Adressbuch/Max.md", "Max, changed\n");
    sync(&env.git, &v, &env.opts("test"), &TreeLock::default()).unwrap();
    assert_eq!(env.git(&remote, &["show", "main:Adressbuch/Max.md"]), "Max, changed", "an ignore rule does not stop a tracked file");

    ignore::stop_tracking(&env.git, &v, &["Adressbuch/Max.md".to_string()]).unwrap();
    assert!(ignore::tracked_but_ignored(&env.git, &v).unwrap().is_empty());
    assert!(v.join("Adressbuch/Max.md").exists(), "the file stays in the vault");
    let r = sync(&env.git, &v, &env.opts("test"), &TreeLock::default()).unwrap();
    assert!(r.pushed);
    let now = env.git(&remote, &["ls-tree", "-r", "--name-only", "main"]);
    assert!(!now.contains("Adressbuch"), "the remote's tree has no such file any more: {now}");
    // but not the history
    let old = env.git(&remote, &["log", "--all", "--format=%H", "--", "Adressbuch/Max.md"]);
    assert!(!old.is_empty(), "the file stays in the remote's history");
    assert_eq!(env.git(&remote, &["show", &format!("{}^:Adressbuch/Max.md", old.lines().next().unwrap())]), "Max, changed");
}

// spec: SYNC-093
#[test]
fn a_file_name_with_special_characters_is_stopped_literally() {
    let env = Env::new("ignore-tracked-literal");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "A/[x] *.md", "1\n");
    write(&v, "A/x.md", "2\n");
    env.git(&v, &["add", "-A"]);
    ignore::stop_tracking(&env.git, &v, &["A/[x] *.md".to_string()]).unwrap();
    assert_eq!(env.git(&v, &["ls-files"]), "A/x.md");
    ignore::stop_tracking(&env.git, &v, &[]).unwrap();
}

// spec: SYNC-094
#[test]
fn what_an_address_says_about_who_can_read_the_repository() {
    use ignore::Exposure::{Folder, PublicService, Server};
    for (url, want) in [
        ("https://github.com/ada/notes.git", PublicService("github.com".into())),
        ("git@github.com:ada/notes.git", PublicService("github.com".into())),
        ("ssh://git@gitlab.com:22/ada/notes.git", PublicService("gitlab.com".into())),
        ("https://user:pw@codeberg.org/ada/n.git", PublicService("codeberg.org".into())),
        ("https://GITHUB.com/ada/n", PublicService("github.com".into())),
        ("https://git.home.example/ada/notes.git", Server("git.home.example".into())),
        ("git@nas.lan:notes.git", Server("nas.lan".into())),
        ("https://notgithub.com/x", Server("notgithub.com".into())),
        ("/srv/git/notes.git", Folder),
        ("file:///srv/git/notes.git", Folder),
        ("C:\\Users\\Ada\\notes.git", Folder),
        ("\\\\server\\share\\notes.git", Folder),
    ] {
        assert_eq!(ignore::exposure(url), want, "{url}");
    }
    assert!(ignore::exposure("https://github.com/a/b").warning().unwrap().contains("cannot tell"));
    assert!(ignore::exposure("/srv/x").warning().is_none());
    assert!(ignore::exposure("https://git.home.example/x").warning().is_none());
}

// spec: SEC-047, SEC-056, SEC-079
#[test]
fn sec_056_a_linked_gitignore_is_neither_read_nor_written_through() {
    let env = Env::new("ignore-link");
    let v = env.folder("vault");
    let outside = env.folder("outside");
    write(&outside, "target", "keep me\n");
    if !crate::fsutil::try_link(&outside.join("target"), &v.join(ignore::FILE)) {
        return;
    }
    assert!(ignore::read_raw(&v).is_err(), "a link is not read");
    assert!(ignore::write_raw(&v, "*.log\n").is_err());
    assert!(ignore::apply_defaults(&v, &sources().rules()).is_err());
    assert_eq!(std::fs::read_to_string(outside.join("target")).unwrap(), "keep me\n", "nothing was written behind the link");
}

// spec: SEC-047, SEC-056, SEC-080
#[test]
fn sec_056_a_folder_with_a_shell_character_is_no_rule() {
    for bad in ["People $(touch PWNED)", "a`id`", "a;b", "a|b", "a&b", "a<b", "a>b", "a\"b", "a'b"] {
        assert_eq!(ignore::folder_pattern(bad), None, "{bad:?}");
    }
    assert_eq!(ignore::folder_pattern("Kontakte & Co").as_deref(), None);
}
