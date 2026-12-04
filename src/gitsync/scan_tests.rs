//! The reader of git's configuration and the digest of the risky settings (SEC-080, SEC-081).

use super::scan::{self, Setting};
use std::fs;
use std::path::Path;

fn risky(text: &str) -> Vec<(String, String)> {
    scan::parse_config(text).iter().filter(|s| scan::is_risky(s)).map(|s| (s.name(), s.value.clone())).collect()
}

fn write(dir: &Path, name: &str, text: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join(name), text).unwrap();
}

// spec: SEC-080
#[test]
fn sec_080_a_line_continued_with_a_backslash_is_one_value_and_a_comment_is_not_continued() {
    // the continued line is part of the value, as git reads it: `sshCommand` below is no key
    let hidden = scan::parse_config("[core]\n\tname = a \\\n\tsshCommand = evil\n");
    assert_eq!(hidden.len(), 1, "{hidden:?}");
    assert_eq!(hidden[0].key, "name");
    // a value that goes on in the next line
    assert_eq!(risky("[core]\n\tsshCommand = ssh \\\n-i key\n"), [("core.sshcommand".to_string(), "ssh -i key".to_string())]);
    // a backslash at the end of a comment goes on nowhere: the next line is a setting
    assert_eq!(risky("[core]\n# a comment \\\nsshCommand = x\n"), [("core.sshcommand".to_string(), "x".to_string())]);
    assert_eq!(risky("[core]\nname = y # a comment \\\nsshCommand = x\n"), [("core.sshcommand".to_string(), "x".to_string())]);
    // line ends of Windows
    assert_eq!(risky("[core]\r\nsshCommand = ssh \\\r\n-i key\r\n"), [("core.sshcommand".to_string(), "ssh -i key".to_string())]);
}

// spec: SEC-080
#[test]
fn sec_080_quotes_and_escapes_in_a_value_are_read_the_way_git_reads_them() {
    let one = |text: &str| scan::parse_config(text).into_iter().find(|s| s.key == "k").map(|s| s.value);
    assert_eq!(one("[s]\nk = \"!f() { echo \\\"a\\\"; }; f\"\n").as_deref(), Some("!f() { echo \"a\"; }; f"));
    assert_eq!(one("[s]\nk = a\" b \"c\n").as_deref(), Some("a b c"), "a quote may start inside a value");
    assert_eq!(one("[s]\nk = \"x # not a comment\" # a comment\n").as_deref(), Some("x # not a comment"));
    assert_eq!(one("[s]\nk = a   b\n").as_deref(), Some("a   b"), "spaces inside stay");
    assert_eq!(one("[s]\nk = tab\\there\\\\\n").as_deref(), Some("tab\there\\"));
    assert_eq!(one("[s]\nk\n").as_deref(), Some("true"), "a key without = is true");
    assert_eq!(one("[s]\nk =\n").as_deref(), Some(""));
    assert_eq!(one("\u{feff}[s]\nk = 1\n").as_deref(), Some("1"), "a byte order mark");
    // the headers
    let s = scan::parse_config("[Remote \"Or\\\"igin\"]\nURL = u\n[old.Sub]\nk = 2\n");
    assert_eq!((s[0].section.as_str(), s[0].sub.as_deref(), s[0].key.as_str()), ("remote", Some("Or\"igin"), "url"));
    assert_eq!((s[1].section.as_str(), s[1].sub.as_deref()), ("old", Some("sub")));
}

// spec: SEC-080
#[test]
fn sec_080_syntax_the_reader_does_not_know_counts_as_risky() {
    for text in ["[core]\n\tsshCommand evil\n", "sshCommand = x\n", "[core\nsshCommand = x\n", "[core]\nk = \"not closed\nsshCommand = x\n", "[core]\nk = a\\qb\n", "[core \"sub]\n", "[core]\n= x\n", "[core]\n9k = x\n"] {
        assert!(scan::parse_config(text).iter().any(|s| s.section == "unparsed" && scan::is_risky(s)), "{text:?} is risky");
    }
    // and what is plain is not
    assert!(scan::parse_config("[core]\n\tbare = false\n[user]\n\tname = a\n").iter().all(|s| !scan::is_risky(s)));
}

// spec: SEC-080
#[test]
fn sec_080_the_settings_of_a_linked_worktree_include_those_of_its_common_directory() {
    let dir = test_dir::TestDir::new("scan-commondir");
    let (common, wt) = (dir.join("shared").join(".git"), dir.join("shared").join(".git").join("worktrees").join("w"));
    write(&common, "config", "[core]\n\tsshCommand = from-common\n");
    write(&wt, "gitdir", "x\n");
    let alone = dir.join("alone");
    write(&alone, "config", "[core]\n\tbare = false\n");
    // a relative commondir is read from the git directory of the worktree
    write(&wt, "commondir", "../..\n");
    assert!(scan::settings(&wt).iter().any(|s: &Setting| s.name() == "core.sshcommand" && s.value == "from-common"));
    assert_ne!(scan::risk_digest(&wt), scan::risk_digest(&alone), "the digest covers the shared config");
    assert!(scan::scan(&wt).risky.iter().any(|l| l.starts_with("core.sshcommand")));
    // an absolute one too
    write(&wt, "commondir", &format!("{}\n", common.display()));
    assert!(scan::settings(&wt).iter().any(|s| s.name() == "core.sshcommand"));
    // and what the worktree's own config.worktree says
    write(&wt, "config.worktree", "[core]\n\tfsmonitor = x\n");
    assert!(scan::settings(&wt).iter().any(|s| s.name() == "core.fsmonitor"));
}

// spec: SEC-080
#[test]
fn sec_080_an_included_file_counts_and_a_loop_of_includes_ends() {
    let dir = test_dir::TestDir::new("scan-include");
    let git = dir.join("git");
    write(&git, "config", "[include]\n\tpath = extra\n");
    write(&git, "extra", "[core]\n\thookspath = h\n[include]\n\tpath = config\n");
    let names: Vec<String> = scan::settings(&git).iter().map(Setting::name).collect();
    assert!(names.contains(&"core.hookspath".to_string()), "{names:?}");
    let before = scan::risk_digest(&git);
    write(&git, "extra", "[core]\n\thookspath = other\n[include]\n\tpath = config\n");
    assert_ne!(before, scan::risk_digest(&git), "a change in the included file changes the digest");
}

// spec: SEC-080
#[test]
fn sec_080_the_digest_changes_with_a_risky_setting_and_not_with_a_harmless_one() {
    let dir = test_dir::TestDir::new("scan-digest");
    let git = dir.join("git");
    write(&git, "config", "[core]\n\tbare = false\n");
    let base = scan::risk_digest(&git);
    write(&git, "config", "[core]\n\tbare = false\n[user]\n\tname = a\n[remote \"origin\"]\n\turl = https://example.com/a.git\n");
    assert_eq!(scan::risk_digest(&git), base);
    write(&git, "config", "[core]\n\tbare = false\n[credential]\n\thelper = store\n");
    assert_ne!(scan::risk_digest(&git), base);
    assert_eq!(scan::risk_digest(&dir.join("none")), scan::risk_digest(&dir.join("also-none")), "no config, nothing risky");
}

// spec: SEC-079
#[test]
fn sec_079_the_credential_helpers_are_listed_as_git_builds_its_list() {
    let s = scan::parse_config("[credential]\n\thelper = a\n\thelper =\n\thelper = b\n[credential \"https://h.example\"]\n\thelper = c\n[core]\n\tsshCommand = one\n\tsshCommand = two\n");
    assert_eq!(scan::credential_helpers(&s), [("credential.helper".to_string(), "b".to_string()), ("credential.https://h.example.helper".to_string(), "c".to_string())]);
    assert_eq!(scan::last_value(&s, "core", "sshcommand").as_deref(), Some("two"));
    // an empty value in the middle clears everything before it, scoped helpers too
    let s = scan::parse_config("[credential \"https://h.example\"]\n\thelper = c\n[credential]\n\thelper =\n");
    assert!(scan::credential_helpers(&s).is_empty());
}

// spec: SEC-081
#[test]
fn sec_081_settings_that_name_a_program_other_than_lfs_block_a_run() {
    let blocked = |text: &str| scan::blocked_by_settings(&scan::parse_config(text));
    for text in [
        "[remote \"origin\"]\n\tuploadpack = prog\n",
        "[remote \"origin\"]\n\treceivepack = prog\n",
        "[remote \"origin\"]\n\tvcs = ext\n",
        "[filter \"evil\"]\n\tclean = prog\n",
        "[filter \"evil\"]\n\tprocess = prog\n",
        "[diff \"evil\"]\n\ttextconv = prog\n",
        "[diff]\n\texternal = prog\n",
        "[merge \"evil\"]\n\tdriver = prog\n",
        "[pager]\n\tlog = prog\n",
    ] {
        assert!(blocked(text).is_some(), "{text:?} blocks");
    }
    // Git LFS's own filter is the one allowed, and plain settings are
    assert_eq!(blocked("[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\tsmudge = git-lfs smudge -- %f\n\tprocess = git-lfs filter-process\n\trequired = true\n"), None);
    assert_eq!(blocked("[remote \"origin\"]\n\turl = https://example.com/a.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n[credential]\n\thelper = store\n"), None);
}

// spec: SEC-081
#[test]
fn sec_081_attributes_that_name_a_driver_other_than_lfs_block_a_run() {
    let dir = test_dir::TestDir::new("scan-attributes");
    let (work, git) = (dir.join("work"), dir.join("work").join(".git"));
    write(&git, "config", "");
    let check = |attributes: &str| {
        write(&work, ".gitattributes", attributes);
        scan::blocked_by_attributes(&git, &work)
    };
    assert_eq!(check("*.png filter=lfs diff=lfs merge=lfs -text\n*.md diff=markdown merge=union\n# *.x filter=evil\n"), None);
    assert!(check("*.md filter=evil\n").is_some());
    assert!(check("*.md merge=evil\n").is_some());
    assert!(check("*.png filter=lfs -text\n*.md text filter=evil\n").is_some(), "a driver later in a line");
    // `info/attributes` counts too
    write(&work, ".gitattributes", "");
    write(&git.join("info"), "attributes", "* filter=evil\n");
    assert!(scan::blocked_by_attributes(&git, &work).is_some());
}
