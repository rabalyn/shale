//! `scripts/guide-video-report.sh`, called as `guide-video.sh --coverage` and `--stale <folder>` (DEV-175, DEV-176, #1348): which
//! spec rows and FEATURES sections no review recipe shows, and which review takes are out of date.
//!
//! Each test makes a small git repository with made-up spec files, FEATURES.md, recipes and take manifests, and runs a copy of the
//! script in it (the script finds the repository from its own place). Linux only: the scripts are bash. Needs git and jq.
#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::{Command, Output};
use test_dir::TestDir;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A table of the made-up spec file `name`: the rows are `(ID, rule, status, test)`.
fn spec_table(rows: &[(&str, &str, &str, &str)]) -> String {
    let mut text = String::from("# Spec\n\n| ID | Rule | Status | Code | Test |\n|---|---|---|---|---|\n");
    for (id, rule, status, test) in rows {
        text.push_str(&format!("| {id} | {rule} | {status} | `code.rs` | {test} |\n"));
    }
    text
}

const FEATURES: &str = "# Features\n\nIntro.\n\n## Notes\n\nText.\n\n## Tools\n\nTool text.\n\n### Search\n\nText.\n\n### Replace\n\nText.\n\n## Groups\n\n### Alpha\n\nText.\n\n### Beta\n\nText.\n";

const RECIPES: &str = "# recipes\n\n[show-a]\ntitle = A\nfeature = Notes\nspec = AAA-001, AAA-002\nsize = 800x600\nfuture-key = anything\n\n[show-b]\ntitle = B\nfeature = Search\nspec = BBB-001\n";

struct Repo {
    dir: TestDir,
}

impl Repo {
    /// A repository with two spec files (`aaa.md`: AAA-001, AAA-002 and AAA-003; `bbb.md`: BBB-001 and a SHOULD BE row), FEATURES.md
    /// and the recipes `show-a` and `show-b`, committed.
    fn new(tag: &str) -> Repo {
        let dir = TestDir::new(&format!("guide-video-report-{tag}"));
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::create_dir_all(dir.join("docs/spec")).unwrap();
        std::fs::create_dir_all(dir.join("docs/screenshots")).unwrap();
        std::fs::copy(root().join("scripts/guide-video-report.sh"), dir.join("scripts/guide-video-report.sh")).unwrap();
        let repo = Repo { dir };
        repo.write("docs/spec/aaa.md", &spec_table(&[("AAA-001", "**First** rule", "IS NOW", "`t.rs::a`"), ("AAA-002", "**Second** rule with `a\\|b`", "IS NOW (#5)", "`t.rs::b`"), ("AAA-003", "**Third** rule", "IS NOW", "`t.rs::c`")]));
        repo.write("docs/spec/bbb.md", &spec_table(&[("BBB-001", "**Bee** rule", "IS NOW", "untested"), ("BBB-002", "**Later** rule", "SHOULD BE", "")]));
        repo.write("docs/FEATURES.md", FEATURES);
        repo.write("docs/screenshots/videos.conf", RECIPES);
        repo.git(&["init", "-q", "-b", "main"]);
        repo.commit("first");
        repo
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn git_command(&self) -> Command {
        let mut cmd = Command::new("git");
        cmd.current_dir(self.dir.path()).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        cmd.env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@example.invalid").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@example.invalid");
        cmd.args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"]);
        cmd
    }

    fn git(&self, args: &[&str]) -> String {
        let out = self.git_command().args(args).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Commits everything and returns the commit.
    fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new("bash").arg(self.dir.join("scripts/guide-video-report.sh")).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().expect("bash runs")
    }

    /// A take folder `<name>-<stamp>` in `takes/` with the manifest text (nothing when `None`).
    fn take(&self, name: &str, stamp: &str, manifest: Option<&str>) {
        let folder = format!("takes/{name}-{stamp}");
        std::fs::create_dir_all(self.dir.join(&folder)).unwrap();
        if let Some(text) = manifest {
            self.write(&format!("{folder}/manifest.json"), text);
        }
    }

    fn takes(&self) -> PathBuf {
        self.dir.join("takes")
    }
}

fn manifest(name: &str, specs: &[&str], commit: &str) -> String {
    let list: Vec<String> = specs.iter().map(|s| format!("\"{s}\"")).collect();
    format!("{{\"version\":1,\"name\":\"{name}\",\"title\":\"T\",\"feature\":\"Notes\",\"spec\":[{}],\"commit\":\"{commit}\",\"build\":\"abc\",\"size\":\"800x600\",\"frames\":3,\"video_sha256\":\"00\"}}\n", list.join(","))
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn coverage(repo: &Repo) -> (i32, String) {
    let out = repo.run(&["--coverage"]);
    (out.status.code().unwrap_or(-1), text(&out))
}

fn stale(repo: &Repo) -> String {
    let out = repo.run(&["--stale", &repo.takes().display().to_string()]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    text(&out)
}

/// The lines of the report that mention `needle`.
fn lines_with<'a>(report: &'a str, needle: &str) -> Vec<&'a str> {
    report.lines().filter(|l| l.contains(needle)).collect()
}

// spec: DEV-175
#[test]
fn dev_175_counts_per_file_and_the_uncovered_rows_with_their_titles() {
    let repo = Repo::new("counts");
    let (code, report) = coverage(&repo);
    assert_eq!(code, 0, "{report}");
    // aaa.md: AAA-001 and AAA-002 are named, AAA-003 is not; bbb.md: BBB-001 is named, BBB-002 is no IS NOW row
    let aaa = lines_with(&report, "aaa.md");
    assert!(aaa.iter().any(|l| l.contains("2/3") && l.contains("1 uncovered")), "{report}");
    assert!(lines_with(&report, "bbb.md").iter().any(|l| l.contains("1/1")), "{report}");
    assert!(lines_with(&report, "AAA-003").iter().any(|l| l.contains("Third")), "{report}");
    assert!(!report.contains("First"), "{report}");
    assert!(!report.contains("BBB-002"), "a SHOULD BE row is no row to cover: {report}");
    // sections: Notes and Search are named; Tools (has text of its own), Replace, Groups (groups only), Alpha and Beta are not
    assert!(report.contains("FEATURES.md sections (## and ###): 2/7 covered"), "{report}");
    assert!(report.contains("## Tools") && report.contains("### Replace"), "{report}");
    assert!(!report.contains("## Notes\n") && !report.contains("### Search"), "{report}");
    assert!(report.contains("Totals: spec rows 4: 3 covered, 0 not showable, 1 uncovered"), "{report}");
}

// spec: DEV-175
#[test]
fn dev_175_a_recipe_that_names_a_missing_row_or_section_is_an_error_at_the_top() {
    let repo = Repo::new("unknown");
    repo.write("docs/screenshots/videos.conf", &format!("{RECIPES}\n[bad]\nfeature = No such section\nspec = ZZZ-999, BBB-002\n"));
    let (code, report) = coverage(&repo);
    assert_eq!(code, 1, "{report}");
    assert!(report.starts_with("ERRORS (2)"), "{report}");
    assert!(report.contains("recipe [bad]: spec row ZZZ-999 does not exist"), "{report}");
    assert!(report.contains("recipe [bad]: feature section \"No such section\""), "{report}");
    assert!(!report.contains("BBB-002 does not exist"), "a row of any status exists: {report}");
    // uncovered rows alone are no error
    let repo = Repo::new("uncovered-only");
    repo.write("docs/screenshots/videos.conf", "[only]\nspec = AAA-001\n");
    assert_eq!(coverage(&repo).0, 0);
}

// spec: DEV-175
#[test]
fn dev_175_the_not_showable_list_counts_apart_and_a_bad_entry_is_an_error() {
    let repo = Repo::new("notshowable");
    repo.write("docs/spec/ccc.md", &spec_table(&[("CCC-001", "**Internal** rule", "IS NOW", "untested")]));
    repo.write("docs/screenshots/not-showable.conf", "# comment\n\nAAA-003 | needs a second screen\nfile ccc.md | developer rules\nfeature Replace | no window for it\n");
    let (code, report) = coverage(&repo);
    assert_eq!(code, 0, "{report}");
    assert!(!report.contains("Third"), "a not showable row is not listed as uncovered: {report}");
    assert!(lines_with(&report, "aaa.md").iter().any(|l| l.contains("2/2") && l.contains("1 not showable") && l.contains("0 uncovered")), "{report}");
    assert!(lines_with(&report, "ccc.md").iter().any(|l| l.contains("1 not showable (whole file: developer rules)")), "{report}");
    assert!(report.contains("Totals: spec rows 5: 3 covered, 2 not showable, 0 uncovered; FEATURES sections 7: 2 covered, 1 not showable"), "{report}");
    // a file without one family of its rows: those count like the rows of any other file
    repo.write("docs/spec/ccc.md", &spec_table(&[("CCC-001", "**Internal** rule", "IS NOW", "untested"), ("DDD-001", "**Seen** in the window", "IS NOW", "untested")]));
    repo.write("docs/screenshots/not-showable.conf", "file ccc.md except DDD | developer rules\n");
    let (code, report) = coverage(&repo);
    assert_eq!(code, 0, "{report}");
    assert!(lines_with(&report, "ccc.md").iter().any(|l| l.contains("0/1") && l.contains("1 not showable, 1 uncovered")), "{report}");
    assert!(report.contains("Seen") && !report.contains("Internal"), "{report}");
    // each bad entry on its own: no reason, no such target, covered by a recipe
    for (entry, error) in [
        ("AAA-003\n", "\"AAA-003\" has no reason"),
        ("AAA-003 |   \n", "\"AAA-003\" has no reason"),
        ("QQQ-001 | why\n", "spec row QQQ-001 does not exist"),
        ("BBB-002 | why\n", "BBB-002 has no status IS NOW"),
        ("file nope.md | why\n", "file nope.md is not a file of docs/spec"),
        ("feature Nope | why\n", "feature section \"Nope\" is not a heading"),
        ("AAA-001 | why\n", "AAA-001 is listed, but recipe [show-a] covers it"),
        ("file aaa.md | why\n", "file aaa.md is listed, but recipe [show-a] covers AAA-001"),
        ("feature Notes | why\n", "section \"Notes\" is listed, but recipe [show-a] covers it"),
    ] {
        repo.write("docs/screenshots/not-showable.conf", entry);
        let (code, report) = coverage(&repo);
        assert_eq!(code, 1, "{entry}: {report}");
        assert!(report.starts_with("ERRORS"), "{entry}: {report}");
        assert!(report.contains(error), "{entry}: {report}");
    }
}

// spec: DEV-175
#[test]
fn dev_175_a_section_that_only_groups_is_covered_through_its_children_and_a_child_does_not_cover_a_parent_with_text() {
    let repo = Repo::new("grouping");
    // Groups has no text of its own: all its children covered or not showable (and one covered) cover it; Tools has text
    repo.write("docs/screenshots/videos.conf", "[a]\nfeature = Alpha\n[b]\nfeature = Replace\n");
    repo.write("docs/screenshots/not-showable.conf", "feature Beta | cannot be shown\n");
    let (code, report) = coverage(&repo);
    assert_eq!(code, 0, "{report}");
    // Alpha, Replace and Groups are covered; Beta is not showable; Notes, Tools and Search are open
    assert!(report.contains("FEATURES.md sections (## and ###): 3/6 covered"), "{report}");
    assert!(report.contains("## Tools") && report.contains("## Notes") && report.contains("### Search"), "{report}");
    assert!(!report.contains("## Groups"), "{report}");
    // naming Replace did not cover Tools, which has text of its own, and Search is still open
    assert!(!report.contains("### Replace"), "{report}");
}

// spec: DEV-175
#[test]
fn dev_175_recipe_keys_it_does_not_know_are_ignored() {
    let repo = Repo::new("keys");
    repo.write("docs/screenshots/videos.conf", "[x]\nstacks = mail caldav\nconfig = a=b\nfence = on\naddons = tex\nsecrets = k\nfuture = 1\nspec = AAA-001\nfeature = Notes\n");
    let (code, report) = coverage(&repo);
    assert_eq!(code, 0, "{report}");
    assert!(report.contains("1 recipe(s)"), "{report}");
    assert!(report.contains("Totals: spec rows 4: 1 covered"), "{report}");
}

// spec: DEV-175
#[test]
fn dev_175_the_real_repository_has_no_error_and_the_hook_in_guide_video_hands_over() {
    for script in ["guide-video-report.sh", "guide-video.sh"] {
        let out = Command::new("bash").arg(root().join("scripts").join(script)).arg("--coverage").env("PATH", std::env::var("PATH").unwrap_or_default()).env_remove("SHALE").output().expect("bash runs");
        let report = text(&out);
        assert_eq!(out.status.code(), Some(0), "{report}");
        assert!(report.contains("Totals: spec rows"), "{report}");
        assert!(!report.contains("ERRORS"), "{report}");
    }
}

/// A take of `show-a` (rows AAA-001 and AAA-002) made at the current commit.
fn fresh_take(repo: &Repo, name: &str, stamp: &str, specs: &[&str]) -> String {
    let commit = repo.git(&["rev-parse", "HEAD"]);
    repo.take(name, stamp, Some(&manifest(name, specs, &commit)));
    commit
}

// spec: DEV-176
#[test]
fn dev_176_a_take_whose_rows_and_recipe_did_not_change_is_fresh() {
    let repo = Repo::new("fresh");
    fresh_take(&repo, "show-a", "20261201-100000", &["AAA-001", "AAA-002"]);
    let report = stale(&repo);
    assert!(report.contains("fresh"), "{report}");
    assert!(report.contains("1 fresh, 0 stale, 0 cannot tell, 0 damaged"), "{report}");
    assert!(report.contains("Record again: nothing"), "{report}");
}

// spec: DEV-176
#[test]
fn dev_176_a_row_whose_rule_text_changed_makes_the_take_stale_but_its_other_columns_do_not() {
    let repo = Repo::new("changed");
    fresh_take(&repo, "show-a", "20261201-100000", &["AAA-001", "AAA-002"]);
    // the test column of AAA-001, the status of AAA-002 and an unrelated row change: still fresh
    repo.write(
        "docs/spec/aaa.md",
        &spec_table(&[("AAA-001", "**First** rule", "IS NOW", "`t.rs::renamed`"), ("AAA-002", "**Second** rule with `a\\|b`", "IS NOW (#9)", "`t.rs::b`"), ("AAA-003", "**Third** rule, reworded", "IS NOW", "`t.rs::c`")]),
    );
    let report = stale(&repo);
    assert!(report.contains("1 fresh, 0 stale"), "{report}");
    // a word of the rule text of AAA-002 (which holds an escaped pipe) changes
    repo.write("docs/spec/aaa.md", &spec_table(&[("AAA-001", "**First** rule", "IS NOW", "`t.rs::a`"), ("AAA-002", "**Second** rule with `a\\|c`", "IS NOW (#5)", "`t.rs::b`"), ("AAA-003", "**Third** rule", "IS NOW", "`t.rs::c`")]));
    let report = stale(&repo);
    assert!(report.contains("STALE: spec row AAA-002 changed its rule text"), "{report}");
    assert!(!report.contains("AAA-001 changed"), "{report}");
    assert!(report.contains("Record again: scripts/guide-video.sh show-a"), "{report}");
}

// spec: DEV-176
#[test]
fn dev_176_a_row_that_moved_is_not_changed_and_a_removed_row_is_reported() {
    let repo = Repo::new("moved");
    fresh_take(&repo, "show-a", "20261201-100000", &["AAA-001", "AAA-002"]);
    // AAA-001 moves to bbb.md with the same text, and gets another test column there; AAA-002 is removed
    repo.write("docs/spec/aaa.md", &spec_table(&[("AAA-003", "**Third** rule", "IS NOW", "`t.rs::c`")]));
    repo.write("docs/spec/bbb.md", &spec_table(&[("BBB-001", "**Bee** rule", "IS NOW", "untested"), ("AAA-001", "**First** rule", "IS NOW", "`t.rs::other`")]));
    let report = stale(&repo);
    assert!(report.contains("STALE: spec row AAA-002 is removed"), "{report}");
    assert!(!report.contains("AAA-001"), "{report}");
}

// spec: DEV-176
#[test]
fn dev_176_a_recipe_that_changed_or_is_gone_makes_the_take_stale() {
    let repo = Repo::new("recipe");
    fresh_take(&repo, "show-a", "20261201-100000", &["AAA-001"]);
    fresh_take(&repo, "show-b", "20261201-100000", &["BBB-001"]);
    // blank lines and comments are not a change; a new line in [show-a] is
    repo.write("docs/screenshots/videos.conf", &RECIPES.replace("[show-b]", "# a comment\n\n[show-b]"));
    assert!(stale(&repo).contains("2 fresh, 0 stale"));
    repo.write("docs/screenshots/videos.conf", &RECIPES.replace("size = 800x600", "size = 800x601"));
    let report = stale(&repo);
    assert!(report.contains("STALE: the recipe changed in videos.conf"), "{report}");
    assert!(report.contains("1 fresh, 1 stale"), "{report}");
    assert!(report.contains("Record again: scripts/guide-video.sh show-a"), "{report}");
    // show-b is gone: stale, but there is nothing to record
    repo.write("docs/screenshots/videos.conf", &RECIPES.replace("[show-b]\ntitle = B\nfeature = Search\nspec = BBB-001\n", ""));
    let report = stale(&repo);
    assert!(report.contains("STALE: the recipe is gone from videos.conf"), "{report}");
    assert!(report.contains("Stale, but the recipe is gone (nothing to record): show-b"), "{report}");
    assert!(!report.contains("Record again: scripts/guide-video.sh show-a show-b"), "{report}");
}

// spec: DEV-176
#[test]
fn dev_176_an_unknown_commit_is_cannot_tell_and_a_dirty_one_is_mentioned() {
    let repo = Repo::new("unknown-commit");
    repo.take("show-a", "20261201-100000", Some(&manifest("show-a", &["AAA-001"], "0123456789abcdef0123456789abcdef01234567")));
    let head = repo.git(&["rev-parse", "HEAD"]);
    repo.take("show-b", "20261201-100000", Some(&manifest("show-b", &["BBB-001"], &format!("{head}-dirty"))));
    let report = stale(&repo);
    assert!(report.contains("cannot tell: the commit is not known to this repository"), "{report}");
    assert!(report.contains("1 fresh, 0 stale, 1 cannot tell"), "{report}");
    assert!(report.contains("recorded with uncommitted changes"), "{report}");
    assert!(report.contains("Cannot tell (commit unknown here; fetch it, or record again to be sure): show-a"), "{report}");
    assert!(report.contains("Record again: nothing"), "{report}");
}

// spec: DEV-176
#[test]
fn dev_176_only_the_newest_take_of_a_recipe_counts() {
    let repo = Repo::new("newest");
    let old = repo.git(&["rev-parse", "HEAD"]);
    repo.write("docs/spec/aaa.md", &spec_table(&[("AAA-001", "**First** rule, longer", "IS NOW", "`t.rs::a`")]));
    let new = repo.commit("reword");
    repo.take("show-a", "20261201-100000", Some(&manifest("show-a", &["AAA-001"], &old)));
    repo.take("show-a", "20261202-090000", Some(&manifest("show-a", &["AAA-001"], &new)));
    repo.take("show-a", "20261201-100000-2", Some(&manifest("show-a", &["AAA-001"], &old)));
    repo.take("show-a", "20261203-090000", None);
    let report = stale(&repo);
    assert!(report.contains("1 counted (the newest of each recipe), 2 older skipped, 1 without manifest"), "{report}");
    assert!(report.contains("show-a-20261202-090000"), "{report}");
    assert!(!report.contains("STALE"), "{report}");
}

// spec: DEV-176
#[test]
fn dev_176_a_damaged_manifest_is_named_and_does_not_stop_the_report() {
    let repo = Repo::new("damaged");
    fresh_take(&repo, "show-a", "20261201-100000", &["AAA-001"]);
    repo.take("show-b", "20261201-100000", Some("{\"name\": \"show-b\", \"commit\": "));
    repo.take("show-b", "20261202-100000", Some("{\"version\":1,\"name\":\"show-b\",\"spec\":[\"BBB-001\"]}"));
    let report = stale(&repo);
    assert!(report.contains("DAMAGED manifest: show-b-20261201-100000"), "{report}");
    assert!(report.contains("DAMAGED manifest: show-b-20261202-100000"), "{report}");
    assert!(report.contains("1 counted") && report.contains("2 damaged"), "{report}");
    assert!(report.contains("1 fresh"), "{report}");
}
