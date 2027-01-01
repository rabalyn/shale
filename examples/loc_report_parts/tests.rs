//! Tests of the points, the add-on crates and the lines per feature (DEV-244 to DEV-246).

use super::crates::{is_test_path, scan_crates};
use super::features::{count_missing, features_section, features_tsv, issues_of, load_feature_list, load_repeats, parse_feature_list, parse_features_tsv, parse_repeats, Kept};
use super::points::{load_points, parse_points, PointDef};
use super::tests::{git_at, Tmp};
use super::{collect_history, count_tree, execute, git, TagCount};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use test_dir::TestDir;

const BASE_DATE: &str = "2026-12-08T10:00:00Z";
const LATER: &str = "2026-12-09T10:00:00Z";

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Writes the files, removes `gone` and commits with `message`.
fn commit(dir: &Path, date: &str, message: &str, files: &[(&str, &str)], gone: &[&str]) {
    for (rel, text) in files {
        write(dir, rel, text);
    }
    for rel in gone {
        fs::remove_file(dir.join(rel)).unwrap();
    }
    git_at(dir, date, &["add", "-A"]);
    git_at(dir, date, &["commit", "-q", "--allow-empty", "-m", message]);
}

fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string()
}

/// A repository tagged `v0.9.0` with 4 lines of code.
fn repo() -> TestDir {
    let dir = TestDir::new("loc-features");
    git_at(&dir, BASE_DATE, &["init", "-q"]);
    commit(&dir, BASE_DATE, "base", &[("src/main.rs", "mod a;\nfn main() {}\n"), ("src/a.rs", "fn a1() {}\nfn a2() {}\n")], &[]);
    git_at(&dir, BASE_DATE, &["tag", "v0.9.0"]);
    dir
}

fn point(id: &str, date: &str) -> PointDef {
    PointDef { date: date.into(), id: id.into() }
}

fn tag_row(name: &str, date: &str, code: usize, test: usize) -> TagCount {
    TagCount { tag: name.into(), date: date.into(), time: String::new(), code, test, crate_code: 0, crate_test: 0, added: Vec::new() }
}

/// The history and the counted ranges of a repository with these points.
fn counted(dir: &Path, points: &[PointDef], kept: &mut Vec<Kept>) -> (Vec<TagCount>, usize) {
    let rows = collect_history(dir, &[], points).unwrap().rows;
    let (n, _) = count_missing(dir, &rows, points, &[], kept).unwrap();
    (rows, n)
}

fn list(text: &str) -> BTreeMap<u32, String> {
    parse_feature_list(text).unwrap()
}

/// The row of the section whose first cell is `name`.
fn line<'a>(section: &'a str, name: &str) -> &'a str {
    section.lines().find(|l| l.starts_with(&format!("| {name} |"))).unwrap_or_else(|| panic!("{name} in\n{section}"))
}

// spec: DEV-244
#[test]
fn dev_244_a_commit_as_point_is_counted_once_and_then_read_from_the_cache() {
    // the break: take the `if let Some(row) = cached(&name)` branch of the points out of collect_history
    let dir = repo();
    commit(&dir, LATER, "more (Refs #10)", &[("src/a.rs", "fn a1() {}\nfn a2() {}\nfn a3() {}\n")], &[]);
    let points = [point(&head(&dir), "2026-12-09")];
    let rows = collect_history(&dir, &[], &points).unwrap().rows;
    assert_eq!(rows.iter().map(|r| (r.tag.clone(), r.date.clone(), r.code)).collect::<Vec<_>>(), [("v0.9.0".to_string(), "2026-12-08".to_string(), 4), (points[0].name(), "2026-12-09".to_string(), 5)]);
    let mut wrong = rows.clone();
    wrong[1].code = 999;
    assert_eq!(collect_history(&dir, &wrong, &points).unwrap().rows[1].code, 999, "a kept point is not counted again");
}

// spec: DEV-244
#[test]
fn dev_244_a_missing_commit_is_read_from_the_cache_or_named() {
    // the break: count a point before looking into the cache (the cached row would be skipped, not used)
    let dir = repo();
    let points = [point(&"1".repeat(40), "2026-12-09")];
    let without = collect_history(&dir, &[], &points).unwrap();
    assert_eq!(without.rows.len(), 1);
    assert_eq!(without.skipped[0].0, "111111111");
    let cached = [tag_row("111111111", "2026-12-09", 7, 8)];
    let with = collect_history(&dir, &cached, &points).unwrap();
    assert!(with.skipped.is_empty() && with.rows.len() == 2 && with.rows[1].code == 7);
}

// spec: DEV-244
#[test]
fn dev_244_a_wrong_points_file_is_an_error() {
    // the break: drop any one of the checks of parse_points
    let id = "a".repeat(40);
    let entry = |date: &str, id: &str| format!("[[commit]]\ndate = \"{date}\"\nid = \"{id}\"\n");
    assert_eq!(parse_points(&entry("2026-12-09", &id)).unwrap(), [point(&id, "2026-12-09")]);
    assert!(parse_points("").unwrap().is_empty());
    for bad in
        [entry("2026-12-09", "abc"), entry("2026-12-09", &"g".repeat(40)), entry("2026-13-01", &id), entry("2026-02-29", &id), entry("9.12.2026", &id), entry("2026-12-09", &id).repeat(2), format!("{}note = 1\n", entry("2026-12-09", &id))]
    {
        assert!(parse_points(&bad).unwrap_err().contains("points.toml"), "{bad}");
    }
}

// spec: DEV-246
#[test]
fn dev_246_a_crate_is_counted_by_its_module_trees_and_the_name_rule() {
    // the break: walk no crate root (the `#[cfg(test)]` module would count as production code by its name)
    let tmp = Tmp::new(&[
        ("src/main.rs", "fn main() {}\n"),
        ("crates/x/src/lib.rs", "#[cfg(test)]\nmod helpers;\npub fn p() {}\n"),
        ("crates/x/src/helpers.rs", "fn h() {}\n"),
        ("crates/x/src/stray.rs", "fn s() {}\n"),
        ("crates/x/src/stray_tests.rs", "fn t() {}\n"),
        ("crates/x/build.rs", "fn main() {}\n"),
        ("crates/x/tests/t.rs", "fn t() {}\n"),
    ]);
    let rows = scan_crates(&tmp.0).unwrap();
    assert_eq!((rows["x"].prod, rows["x"].test), (3, 5));
    let n = count_tree(&tmp.0).unwrap();
    assert_eq!((n.code, n.test, n.crate_code, n.crate_test), (1, 0, 3, 5), "src/ is not changed by the crates");
}

// spec: DEV-245
#[test]
fn dev_245_test_or_production_is_decided_by_the_tree_then_by_the_name() {
    // the break: ask the name rule before the tree in is_test_path
    let kinds: BTreeMap<String, bool> = [("src/fake.rs".to_string(), true), ("src/x_tests.rs".to_string(), false)].into();
    assert!(is_test_path(&kinds, "src/fake.rs"));
    assert!(!is_test_path(&kinds, "src/x_tests.rs"));
    for test in ["tests/a.rs", "crates/x/tests/a.rs", "src/a_tests.rs", "src/tests/b.rs", "src/test_support.rs", "src/testdata/c.rs"] {
        assert!(is_test_path(&kinds, test), "{test}");
    }
    for production in ["src/attest.rs", "src/testkit.rs", "crates/test-dir/src/lib.rs", "src/a.rs"] {
        assert!(!is_test_path(&kinds, production), "{production}");
    }
}

// spec: DEV-245
#[test]
fn dev_245_the_issue_of_a_commit_is_the_first_named_one() {
    // the break: always take all numbers of the message in issues_of (the subject would win over the refs line)
    assert_eq!(issues_of("About #99", "Refs #12, #13\nCloses #12"), [12, 13]);
    assert_eq!(issues_of("Fix raba/shale#215 (#215)", ""), [215]);
    assert_eq!(issues_of("#1 #123456 #12a", "nothing"), Vec::<u32>::new());
    let names = list("[[feature]]\nname = \"A\"\nissues = [13]\n");
    let kept = |issues: Vec<u32>, code: i64| Kept { end: "p".into(), issues, commits: 1, code, test: 0, first: "2026-12-09".into(), last: "2026-12-09".into() };
    let rows = [tag_row("v0.9.0", "2026-12-08", 0, 0), tag_row("p", "2026-12-09", 7, 0)];
    let section = features_section(&rows, &[kept(vec![12, 13], 4), kept(vec![50], 2), kept(vec![], 1)], &names, &[], &[]);
    assert!(line(&section, "A").starts_with("| A | 4 |"), "{section}");
    assert!(line(&section, "Not assigned yet").starts_with("| Not assigned yet | 2 |") && section.contains("Not assigned yet: #50."));
    assert!(line(&section, "Small changes without an issue").contains("| 1 | 0 |"));
}

// spec: DEV-245
#[test]
fn dev_245_a_wrong_feature_list_is_an_error() {
    // the break: drop any one of the checks of parse_feature_list
    for bad in ["[[feature]]\nname = \"A\"\nissues = [1]\n[[feature]]\nname = \"B\"\nissues = [1]\n", "[[feature]]\nname = \" \"\nissues = [1]\n", "[[feature]]\nname = \"A\"\nissues = [1]\nnote = 1\n"] {
        assert!(parse_feature_list(bad).unwrap_err().contains("issue-features.toml"), "{bad}");
    }
}

// spec: DEV-245
#[test]
fn dev_245_a_merge_commits_own_change_is_in_the_merges_row_and_the_sum_is_the_growth() {
    // the break: drop `--no-merges` from range_commits, or take the growth from the commits
    let dir = repo();
    git_at(&dir, LATER, &["checkout", "-q", "-b", "side"]);
    commit(&dir, LATER, "side (Refs #10)", &[("src/b.rs", "fn b() {}\n")], &[]);
    git_at(&dir, LATER, &["checkout", "-q", "main"]);
    git_at(&dir, LATER, &["merge", "-q", "--no-ff", "--no-commit", "side"]);
    commit(&dir, LATER, "merge", &[("src/main.rs", "mod a;\nmod b;\nfn main() {}\nfn extra() {}\n")], &[]);
    let points = [point(&head(&dir), "2026-12-09")];
    let mut kept = Vec::new();
    let (rows, n) = counted(&dir, &points, &mut kept);
    assert_eq!(n, 1);
    assert_eq!(kept.iter().map(|k| (k.commits, k.code)).collect::<Vec<_>>(), [(1, 1)]);
    let section = features_section(&rows, &kept, &BTreeMap::new(), &[], &[]);
    let merges = "Merges (what the single commits don't explain)";
    assert!(line(&section, merges).starts_with(&format!("| {merges} | 2 | 0 |")), "{section}");
    assert!(line(&section, "**Together**").starts_with("| **Together** | **3** | **0** |"), "{section}");
}

// spec: DEV-245
#[test]
fn dev_245_a_commit_reachable_from_two_points_counts_once() {
    // the break: pass no earlier rows to range_commits
    let dir = repo();
    commit(&dir, LATER, "one (Refs #10)", &[("src/b.rs", "fn b() {}\n")], &[]);
    let first = head(&dir);
    commit(&dir, "2026-12-10T10:00:00Z", "two (Refs #11)", &[("src/c.rs", "fn c() {}\n")], &[]);
    let points = [point(&first, "2026-12-09"), point(&head(&dir), "2026-12-10")];
    let mut kept = Vec::new();
    counted(&dir, &points, &mut kept);
    assert_eq!(kept.iter().map(|k| (k.issues.clone(), k.commits, k.code)).collect::<Vec<_>>(), [(vec![10], 1, 1), (vec![11], 1, 1)]);
}

// spec: DEV-245, DEV-246
#[test]
fn dev_246_a_move_from_src_to_a_crate_is_nothing_together() {
    // the break: leave `crates/` out of is_counted_path
    let dir = repo();
    commit(&dir, LATER, "move (Refs #10)", &[("src/main.rs", "fn main() {}\nfn kept() {}\n"), ("crates/x/src/lib.rs", "fn a1() {}\nfn a2() {}\n")], &["src/a.rs"]);
    let points = [point(&head(&dir), "2026-12-09")];
    let mut kept = Vec::new();
    let (rows, _) = counted(&dir, &points, &mut kept);
    assert_eq!(kept.iter().map(|k| (k.code, k.test)).collect::<Vec<_>>(), [(0, 0)]);
    assert_eq!((rows[1].code, rows[1].crate_code), (2, 2));
}

// spec: DEV-245
#[test]
fn dev_245_a_kept_range_is_not_counted_again_and_a_changed_list_moves_its_lines() {
    // the break: let open_ranges ignore `kept`, or keep the feature's name instead of the issue
    let dir = repo();
    commit(&dir, LATER, "secret subject (Refs #10)", &[("src/b.rs", "fn b() {}\n")], &[]);
    commit(&dir, LATER, "no number here", &[("src/c.rs", "fn c() {}\n")], &[]);
    let id = head(&dir);
    let points = [point(&id, "2026-12-09")];
    let mut kept = Vec::new();
    let (rows, n) = counted(&dir, &points, &mut kept);
    assert_eq!(n, 1);
    let mut read = parse_features_tsv(&features_tsv(&kept, &[]), &[]).unwrap();
    assert_eq!(read, kept);
    assert_eq!(count_missing(&dir, &rows, &points, &[], &mut read).unwrap().0, 0, "nothing is counted again");
    assert_eq!(read, kept);
    let a = features_section(&rows, &read, &list("[[feature]]\nname = \"A\"\nissues = [10]\n"), &[], &[]);
    let b = features_section(&rows, &read, &list("[[feature]]\nname = \"B\"\nissues = [10]\n"), &[], &[]);
    assert!(line(&a, "A").starts_with("| A | 1 |") && line(&b, "B").starts_with("| B | 1 |") && !b.contains("| A |"), "{a}{b}");
    let small = line(&a, "Small changes without an issue");
    assert!(!small.contains(&id[..9]) && !a.contains("no number here") && !a.contains("secret subject"), "{a}");
}

// spec: DEV-244, DEV-245
#[test]
fn dev_245_the_program_writes_the_counts_and_the_section() {
    // the break: do not add FEATURES_NAME to the files of history_for
    let dir = repo();
    commit(&dir, LATER, "more (Refs #10)", &[("src/b.rs", "fn b() {}\n"), ("src/main.rs", "mod a;\nmod b;\nfn main() {}\n")], &[]);
    let id = head(&dir);
    write(&dir, "tools/loc-report/featuresets.toml", "[[set]]\nname = \"All\"\nfeatures = [\"a\", \"b\", \"main\"]\n");
    write(&dir, "tools/loc-report/points.toml", &format!("[[commit]]\ndate = \"2026-12-09\"\nid = \"{id}\"\n"));
    write(&dir, "tools/loc-report/issue-features.toml", "[[feature]]\nname = \"Bees\"\nissues = [10]\n");
    fs::create_dir_all(dir.join("docs")).unwrap();
    let out = dir.join("docs").join("loc-report.md");
    let args = ["--root".to_string(), dir.display().to_string(), "--out".to_string(), out.display().to_string()];
    execute(&args, Path::new("unused")).unwrap();
    let report = fs::read_to_string(&out).unwrap();
    assert!(report.contains("## Lines per feature") && report.contains("| Bees |") && report.contains("### By point"), "{report}");
    let tsv = fs::read_to_string(dir.join("docs").join("loc-features.tsv")).unwrap();
    assert!(tsv.contains(&format!("{}\t10\t1\t2\t0\t", &id[..9])), "{tsv}");
}

/// A branch with two commits (#10, #11), their content as one commit on main (#12), and a merge of the branch that changes
/// nothing. Returns the repository, its points (after the one commit, after the merge) and the text that lists the one commit.
fn squashed_and_merged() -> (TestDir, [PointDef; 2], String) {
    let dir = repo();
    // every new file is named by a `mod` line: only those are in the counted tree
    let (one, both) = ("mod a;\nmod b;\nfn main() {}\n", "mod a;\nmod b;\nmod c;\nfn main() {}\n");
    git_at(&dir, LATER, &["checkout", "-q", "-b", "side"]);
    commit(&dir, LATER, "part one (Refs #10)", &[("src/main.rs", one), ("src/b.rs", "fn b() {}\n")], &[]);
    commit(&dir, LATER, "part two (Refs #11)", &[("src/main.rs", both), ("src/c.rs", "fn c() {}\n")], &[]);
    git_at(&dir, LATER, &["checkout", "-q", "main"]);
    commit(&dir, LATER, "both in one (Refs #12)", &[("src/main.rs", both), ("src/b.rs", "fn b() {}\n"), ("src/c.rs", "fn c() {}\n")], &[]);
    let squash = head(&dir);
    git_at(&dir, LATER, &["merge", "-q", "-s", "ours", "--no-ff", "-m", "merge", "side"]);
    let points = [point(&squash, "2026-12-09"), point(&head(&dir), "2026-12-10")];
    let repeats = format!("[[repeat]]\ncommit = \"{squash}\"\nwhy = \"Both parts as one commit.\"\n");
    (dir, points, repeats)
}

const MERGES: &str = "Merges (what the single commits don't explain)";

// spec: DEV-245
#[test]
fn dev_245_a_collective_commit_on_the_list_is_left_out_and_the_total_still_fits() {
    // the break: drop the `retain` of the listed commits in count_missing
    let (dir, points, text) = squashed_and_merged();
    let repeats = parse_repeats(&text).unwrap();
    let rows = collect_history(&dir, &[], &points).unwrap().rows;
    let mut kept = Vec::new();
    count_missing(&dir, &rows, &points, &repeats, &mut kept).unwrap();
    let counted: Vec<_> = kept.iter().filter(|k| k.commits > 0).map(|k| (k.issues.clone(), k.code)).collect();
    assert_eq!(counted, [(vec![10], 2), (vec![11], 2)]);
    let section = features_section(&rows, &kept, &BTreeMap::new(), &repeats, &[]);
    assert!(line(&section, MERGES).starts_with(&format!("| {MERGES} | 0 | 0 |")), "{section}");
    let note = format!("a second time as single commits: `{}` (Both parts as one commit).", &points[0].id[..9]);
    assert!(section.contains(&note), "{section}");
}

// spec: DEV-245
#[test]
fn dev_245_a_changed_repeats_list_counts_the_ranges_again() {
    // the break: write and expect the first line of loc-features.tsv without the list
    let (dir, points, repeats) = squashed_and_merged();
    write(&dir, "tools/loc-report/featuresets.toml", "[[set]]\nname = \"All\"\nfeatures = [\"a\", \"b\", \"c\", \"main\"]\n");
    let listed: String = points.iter().map(|p| format!("[[commit]]\ndate = \"{}\"\nid = \"{}\"\n", p.date, p.id)).collect();
    write(&dir, "tools/loc-report/points.toml", &listed);
    fs::create_dir_all(dir.join("docs")).unwrap();
    let out = dir.join("docs").join("loc-report.md");
    let args = ["--root".to_string(), dir.display().to_string(), "--out".to_string(), out.display().to_string()];
    let counts = || {
        execute(&args, Path::new("unused")).unwrap();
        fs::read_to_string(dir.join("docs").join("loc-features.tsv")).unwrap()
    };
    let squash_row = format!("{}\t12\t1\t4\t0\t", &points[0].id[..9]);
    assert!(counts().contains(&squash_row));
    write(&dir, "tools/loc-report/repeats.toml", &repeats);
    let again = counts();
    assert!(!again.contains(&squash_row), "{again}");
    assert_eq!(again.lines().next().unwrap().split_once(" repeats=").unwrap().1, &points[0].id[..9]);
}

// spec: DEV-245
#[test]
fn dev_245_a_wrong_repeats_file_is_an_error() {
    // the break: drop any one of the checks of parse_repeats or checked_id
    let id = "0123456789abcdef0123456789abcdef01234567";
    let entry = |commit: &str, why: &str| format!("[[repeat]]\ncommit = \"{commit}\"\nwhy = \"{why}\"\n");
    let twice = entry(id, "a") + &entry(&id.to_uppercase(), "b");
    for bad in [entry("0123", "a"), entry(&"g".repeat(40), "a"), twice, entry(id, " "), entry(id, "a") + "note = 1\n"] {
        assert!(parse_repeats(&bad).unwrap_err().contains("repeats.toml"), "{bad}");
    }
    assert!(load_repeats(&repo()).unwrap().is_empty());
}

// spec: DEV-244, DEV-245
#[test]
fn dev_245_the_list_files_of_this_repository_are_valid() {
    // the break: put an issue into a second feature of issue-features.toml, or an id twice into points.toml
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(!load_points(root).unwrap().is_empty());
    assert!(!load_feature_list(root).unwrap().is_empty());
    assert!(!load_repeats(root).unwrap().is_empty());
}
