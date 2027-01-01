//! The lines per feature of the lines-of-code report (DEV-245). The commits between two neighbouring points (or tags) are
//! counted once and kept in `loc-features.tsv` by their issue numbers; which feature an issue belongs to
//! (`tools/loc-report/issue-features.toml`) is applied when the report is written.

use super::crates::{crate_sources, is_test_path};
use super::points::{checked_id, reference_of, PointDef};
use super::{analyze, extract_tree, git, src_sources, TagCount, TempDir, RULES_VERSION};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

/// The row the table of features starts at.
const FEATURES_FROM: &str = "v0.9.0";
/// The file of the feature list, below the root.
const LIST_REL: &str = "tools/loc-report/issue-features.toml";
/// The file of the collective commits that are left out, below the root.
const REPEATS_REL: &str = "tools/loc-report/repeats.toml";
const NOT_ASSIGNED: &str = "Not assigned yet";
const NO_ISSUE: &str = "Small changes without an issue";
/// The features a point shows at most, and the fewest lines one needs to be shown.
const TOP: usize = 4;
const TOP_LINES: i64 = 300;

// ---- the list of features ----

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FeatureDef {
    name: String,
    issues: Vec<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FeatureFile {
    #[serde(default)]
    feature: Vec<FeatureDef>,
}

/// The feature of every listed issue.
pub(super) fn parse_feature_list(text: &str) -> Result<BTreeMap<u32, String>, String> {
    let file: FeatureFile = toml::from_str(text).map_err(|e| format!("{LIST_REL} is wrong: {e}"))?;
    let mut out = BTreeMap::new();
    for def in file.feature {
        if def.name.trim().is_empty() {
            return Err(format!("{LIST_REL} has a feature with an empty name"));
        }
        for issue in def.issues {
            if let Some(first) = out.insert(issue, def.name.clone()) {
                return Err(format!("{LIST_REL} lists the issue #{issue} twice: in `{first}` and `{}`", def.name));
            }
        }
    }
    Ok(out)
}

/// The list below `root`; a missing file means an empty one.
pub(super) fn load_feature_list(root: &Path) -> Result<BTreeMap<u32, String>, String> {
    match fs::read_to_string(root.join(LIST_REL)) {
        Ok(text) => parse_feature_list(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("cannot read {LIST_REL}: {e}")),
    }
}

// ---- the commits that are left out ----

/// A commit that holds work the history has a second time as single commits: it is not counted.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Repeat {
    /// The full commit id.
    pub(super) commit: String,
    pub(super) why: String,
}

impl Repeat {
    fn short(&self) -> String {
        self.commit.chars().take(9).collect()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RepeatFile {
    #[serde(default)]
    repeat: Vec<Repeat>,
}

/// The entries of a `repeats.toml`, in its order: every id once, 40 hex digits, a reason.
pub(super) fn parse_repeats(text: &str) -> Result<Vec<Repeat>, String> {
    let mut file: RepeatFile = toml::from_str(text).map_err(|e| format!("{REPEATS_REL} is wrong: {e}"))?;
    let mut seen = BTreeSet::new();
    for entry in &mut file.repeat {
        checked_id(REPEATS_REL, &mut entry.commit, &mut seen)?;
        if entry.why.trim().is_empty() {
            return Err(format!("{REPEATS_REL}: `{}` has an empty `why`", entry.commit));
        }
    }
    Ok(file.repeat)
}

/// The list below `root`; a missing file means an empty one.
pub(super) fn load_repeats(root: &Path) -> Result<Vec<Repeat>, String> {
    match fs::read_to_string(root.join(REPEATS_REL)) {
        Ok(text) => parse_repeats(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("cannot read {REPEATS_REL}: {e}")),
    }
}

// ---- the issue of a commit ----

/// The `#N` numbers (2 to 5 digits) of a text.
fn numbers(text: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for piece in text.split('#').skip(1) {
        let digits: String = piece.chars().take_while(char::is_ascii_digit).collect();
        let ends = !piece[digits.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
        if (2..=5).contains(&digits.len()) && ends {
            out.extend(digits.parse::<u32>());
        }
    }
    out
}

/// The issues a commit names, in order and each once: those on the lines from `refs`, `closes`, `fixes` or `part of` on,
/// else every number of the message.
pub(super) fn issues_of(subject: &str, body: &str) -> Vec<u32> {
    let message = format!("{subject}\n{body}");
    let mut tagged = Vec::new();
    for line in message.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(at) = ["refs", "closes", "fixes", "part of"].iter().filter_map(|k| lower.find(k)).min() {
            tagged.extend(numbers(&line[at..]));
        }
    }
    let mut found = if tagged.is_empty() { numbers(&format!("{subject} {body}")) } else { tagged };
    let mut seen = BTreeSet::new();
    found.retain(|n| seen.insert(*n));
    found
}

// ---- the kept counts ----

/// What the commits of one range with the same issue numbers changed. A range without any commit keeps one row with 0
/// commits, so that it is not counted again.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Kept {
    /// The name of the row the range ends at.
    pub(super) end: String,
    pub(super) issues: Vec<u32>,
    pub(super) commits: usize,
    pub(super) code: i64,
    pub(super) test: i64,
    pub(super) first: String,
    pub(super) last: String,
}

const TSV_HEAD: &str = "range\tissues\tcommits\tcode\ttest\tfirst\tlast";

/// The first line of `loc-features.tsv`: the rules and the commits that were left out of the counts.
fn tsv_rules(repeats: &[Repeat]) -> String {
    let left_out: Vec<String> = repeats.iter().map(Repeat::short).collect();
    format!("# loc-features rules={RULES_VERSION} repeats={}", left_out.join(","))
}

/// The text of `loc-features.tsv`.
pub(super) fn features_tsv(kept: &[Kept], repeats: &[Repeat]) -> String {
    let mut out = format!("{}\n{TSV_HEAD}\n", tsv_rules(repeats));
    for k in kept {
        let issues: Vec<String> = k.issues.iter().map(u32::to_string).collect();
        let issues = if issues.is_empty() { "0".to_string() } else { issues.join(",") };
        let _ = writeln!(out, "{}\t{issues}\t{}\t{}\t{}\t{}\t{}", k.end, k.commits, k.code, k.test, k.first, k.last);
    }
    out
}

/// The rows of a `loc-features.tsv`; none when it was counted by other rules or with another list of left out commits, or is
/// malformed.
pub(super) fn parse_features_tsv(text: &str, repeats: &[Repeat]) -> Option<Vec<Kept>> {
    let mut lines = text.lines();
    if lines.next()? != tsv_rules(repeats) || lines.next()? != TSV_HEAD {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        let [end, issues, commits, code, test, first, last] = line.split('\t').collect::<Vec<_>>()[..] else { return None };
        let mut numbers = Vec::new();
        for n in issues.split(',') {
            numbers.push(n.parse::<u32>().ok()?);
        }
        numbers.retain(|&n| n != 0);
        out.push(Kept { end: end.into(), issues: numbers, commits: commits.parse().ok()?, code: code.parse().ok()?, test: test.parse().ok()?, first: first.into(), last: last.into() });
    }
    Some(out)
}

// ---- counting a range ----

/// One changed `.rs` file of a commit; an id of zeros is a file that is not there.
struct Change {
    old: String,
    new: String,
    path: String,
}

struct Commit {
    id: String,
    date: String,
    issues: Vec<u32>,
    changes: Vec<Change>,
}

fn is_counted_path(path: &str) -> bool {
    path.ends_with(".rs") && ["src/", "tests/", "crates/"].iter().any(|d| path.starts_with(d))
}

/// Reads the output of `git log -z --raw` with the format of `range_commits`: the commits that change a `.rs` file.
fn parse_log(out: &str) -> Vec<Commit> {
    let mut tokens = out.split('\0');
    let mut commits: Vec<Commit> = Vec::new();
    while let Some(token) = tokens.next() {
        if let Some(id) = token.strip_prefix('\x02') {
            let date = tokens.next().unwrap_or_default().to_string();
            let subject = tokens.next().unwrap_or_default();
            let body = tokens.next().unwrap_or_default();
            commits.push(Commit { id: id.to_string(), date, issues: issues_of(subject, body), changes: Vec::new() });
        } else if let Some(meta) = token.trim_start_matches('\n').strip_prefix(':') {
            let path = tokens.next().unwrap_or_default();
            let fields: Vec<&str> = meta.split(' ').collect();
            if let (Some(commit), [_, _, old, new, _]) = (commits.last_mut(), &fields[..]) {
                if is_counted_path(path) {
                    commit.changes.push(Change { old: old.to_string(), new: new.to_string(), path: path.to_string() });
                }
            }
        }
    }
    commits.retain(|c| !c.changes.is_empty());
    commits
}

/// The commits without merges that are reachable from `end` and from none of `earlier`.
fn range_commits(root: &Path, end: &str, earlier: &[String]) -> Result<Vec<Commit>, String> {
    let mut args = vec!["log", "-z", "--raw", "--no-renames", "--no-abbrev", "--no-merges", "--no-show-signature", "--date=short", "--format=%x02%H%x00%ad%x00%s%x00%b%x00", end];
    if !earlier.is_empty() {
        args.push("--not");
        args.extend(earlier.iter().map(String::as_str));
    }
    Ok(parse_log(&git(root, &args)?))
}

/// The production and test lines of every blob, read through one `git cat-file --batch`.
fn count_blobs(root: &Path, ids: &BTreeSet<&str>) -> Result<BTreeMap<String, (i64, i64)>, String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["cat-file", "--batch"])
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run git cat-file: {e}"))?;
    let mut input = child.stdin.take().ok_or("git cat-file has no input")?;
    let list: String = ids.iter().map(|id| format!("{id}\n")).collect();
    // written from a thread of its own: git answers while it still reads
    let writer = std::thread::spawn(move || input.write_all(list.as_bytes()));
    let out = child.wait_with_output().map_err(|e| format!("git cat-file: {e}"))?;
    writer.join().map_err(|_| "cannot write to git cat-file".to_string())?.map_err(|e| format!("cannot write to git cat-file: {e}"))?;
    if !out.status.success() {
        return Err("git cat-file failed".to_string());
    }
    parse_blobs(&out.stdout)
}

fn parse_blobs(data: &[u8]) -> Result<BTreeMap<String, (i64, i64)>, String> {
    let mut counts = BTreeMap::new();
    let mut at = 0;
    while at < data.len() {
        let line = data[at..].iter().position(|&b| b == b'\n').ok_or("git cat-file: a header without an end")?;
        let header = String::from_utf8_lossy(&data[at..at + line]).into_owned();
        let fields: Vec<&str> = header.split(' ').collect();
        let [id, _, size] = fields[..] else { return Err(format!("git cat-file: {header}")) };
        let size: usize = size.parse().map_err(|_| format!("git cat-file: {header}"))?;
        let start = at + line + 1;
        let text = data.get(start..start + size).ok_or("git cat-file: a short answer")?;
        let c = analyze(&String::from_utf8_lossy(text), false).0;
        counts.insert(id.to_string(), (c.prod as i64, c.test as i64));
        at = start + size + 1;
    }
    Ok(counts)
}

/// Whether a file is test code, from the module trees of the points (a later one wins).
fn tree_kinds(root: &Path, references: &[String]) -> Result<BTreeMap<String, bool>, String> {
    let mut kinds = BTreeMap::new();
    for reference in references {
        let dir = TempDir::new()?;
        extract_tree(root, reference, &dir.0)?;
        for f in src_sources(&dir.0)?.into_iter().chain(crate_sources(&dir.0)?) {
            kinds.insert(f.rel, f.test);
        }
    }
    Ok(kinds)
}

/// The kept rows of one range.
fn tally(end: &str, commits: &[Commit], blobs: &BTreeMap<String, (i64, i64)>, kinds: &BTreeMap<String, bool>) -> Vec<Kept> {
    let mut rows: BTreeMap<&[u32], Kept> = BTreeMap::new();
    for c in commits {
        let row = rows.entry(&c.issues).or_insert_with(|| Kept { end: end.into(), issues: c.issues.clone(), commits: 0, code: 0, test: 0, first: c.date.clone(), last: c.date.clone() });
        row.commits += 1;
        row.first = row.first.clone().min(c.date.clone());
        row.last = row.last.clone().max(c.date.clone());
        for change in &c.changes {
            let test = is_test_path(kinds, &change.path);
            for (id, sign) in [(&change.old, -1), (&change.new, 1)] {
                let (prod, unit) = blobs.get(id).copied().unwrap_or_default();
                let (prod, unit) = if test { (0, prod + unit) } else { (prod, unit) };
                row.code += sign * prod;
                row.test += sign * unit;
            }
        }
    }
    if rows.is_empty() {
        return vec![Kept { end: end.into(), issues: Vec::new(), commits: 0, code: 0, test: 0, first: "-".into(), last: "-".into() }];
    }
    rows.into_values().collect()
}

fn has_commit(root: &Path, reference: &str) -> bool {
    git(root, &["rev-parse", "--verify", "-q", &format!("{reference}^{{commit}}")]).is_ok()
}

/// The places of the rows whose range is to be counted: after `FEATURES_FROM` and after the last kept range.
/// A point put between two counted ones gets no range of its own: its commits are counted already.
fn open_ranges(rows: &[TagCount], start: usize, kept: &[Kept]) -> Vec<usize> {
    let done: BTreeSet<&str> = kept.iter().map(|k| k.end.as_str()).collect();
    let last = rows.iter().rposition(|r| done.contains(r.tag.as_str())).map_or(start, |i| i.max(start));
    (last + 1..rows.len()).collect()
}

/// Counts the ranges that `kept` does not hold and adds them. Returns how many were counted, and the ranges that could not be
/// (a shallow clone, or an end that is not in the repository).
pub(super) fn count_missing(root: &Path, rows: &[TagCount], points: &[PointDef], repeats: &[Repeat], kept: &mut Vec<Kept>) -> Result<(usize, Vec<String>), String> {
    let Some(start) = rows.iter().position(|r| r.tag == FEATURES_FROM) else { return Ok((0, Vec::new())) };
    let open = open_ranges(rows, start, kept);
    if open.is_empty() {
        return Ok((0, Vec::new()));
    }
    let shallow = git(root, &["rev-parse", "--is-shallow-repository"])?.trim() == "true";
    let references: Vec<String> = rows.iter().map(|r| reference_of(&r.tag, points)).collect();
    let present: Vec<bool> = references.iter().enumerate().map(|(i, r)| i >= start && has_commit(root, r)).collect();
    let (mut ranges, mut not_counted, mut trees) = (Vec::new(), Vec::new(), BTreeSet::new());
    for i in open {
        // without the first row the range would be the whole history
        if shallow || !present[start] || !present[i] {
            not_counted.push(rows[i].tag.clone());
            continue;
        }
        let earlier: Vec<usize> = (start..i).filter(|&j| present[j]).collect();
        let excluded: Vec<String> = earlier.iter().map(|&j| references[j].clone()).collect();
        let mut commits = range_commits(root, &references[i], &excluded)?;
        commits.retain(|c| repeats.iter().all(|r| r.commit != c.id));
        ranges.push((rows[i].tag.clone(), commits));
        trees.extend(earlier.last().copied());
        trees.insert(i);
    }
    if ranges.is_empty() {
        return Ok((0, not_counted));
    }
    let zero = |id: &str| id.bytes().all(|b| b == b'0');
    let changes = ranges.iter().flat_map(|(_, commits)| commits.iter().flat_map(|c| c.changes.iter()));
    let ids: BTreeSet<&str> = changes.flat_map(|c| [c.old.as_str(), c.new.as_str()]).filter(|id| !zero(id)).collect();
    let blobs = count_blobs(root, &ids)?;
    let kinds = tree_kinds(root, &trees.iter().map(|&i: &usize| references[i].clone()).collect::<Vec<_>>())?;
    for (end, commits) in &ranges {
        kept.extend(tally(end, commits, &blobs, &kinds));
    }
    Ok((ranges.len(), not_counted))
}

// ---- the section of the report ----

/// The lines and issues of one feature.
struct FeatureSum {
    code: i64,
    test: i64,
    issues: BTreeSet<u32>,
    first: String,
    last: String,
}

/// The feature of a kept row and the issue it counts for: the first listed one, else the first one.
fn assign<'a>(issues: &[u32], list: &'a BTreeMap<u32, String>) -> (&'a str, Option<u32>) {
    if let Some((name, issue)) = issues.iter().find_map(|n| list.get(n).map(|name| (name, *n))) {
        (name, Some(issue))
    } else {
        match issues.first() {
            Some(&first) => (NOT_ASSIGNED, Some(first)),
            None => (NO_ISSUE, None),
        }
    }
}

/// The features of the kept rows, the largest first.
fn by_feature<'a>(kept: impl Iterator<Item = &'a Kept>, list: &'a BTreeMap<u32, String>) -> Vec<(&'a str, FeatureSum)> {
    let mut sums: BTreeMap<&str, FeatureSum> = BTreeMap::new();
    for k in kept.filter(|k| k.commits > 0) {
        let (name, issue) = assign(&k.issues, list);
        let s = sums.entry(name).or_insert_with(|| FeatureSum { code: 0, test: 0, issues: BTreeSet::new(), first: k.first.clone(), last: k.last.clone() });
        s.code += k.code;
        s.test += k.test;
        s.issues.extend(issue);
        s.first = s.first.clone().min(k.first.clone());
        s.last = s.last.clone().max(k.last.clone());
    }
    let mut out: Vec<_> = sums.into_iter().collect();
    out.sort_by(|a, b| (b.1.code + b.1.test).cmp(&(a.1.code + a.1.test)).then_with(|| a.0.cmp(b.0)));
    out
}

/// Production and test code of a row's whole tree.
fn totals(r: &TagCount) -> (i64, i64) {
    ((r.code + r.crate_code) as i64, (r.test + r.crate_test) as i64)
}

fn feature_table(sums: &[(&str, FeatureSum)], growth: (i64, i64)) -> String {
    let mut out = String::from("| Feature | Code | Test code | Tests per line of code | Issues | From | To |\n|---|---:|---:|---:|---:|---|---|\n");
    let ratio = |code: i64, test: i64| format!("{:.1}", test as f64 / code.max(1) as f64);
    let (mut code, mut test) = (0, 0);
    for (name, s) in sums {
        code += s.code;
        test += s.test;
        let issues = if s.issues.is_empty() { String::new() } else { s.issues.len().to_string() };
        let _ = writeln!(out, "| {} | {} | {} | {} | {issues} | {} | {} |", name.replace('|', "\\|"), s.code, s.test, ratio(s.code, s.test), s.first, s.last);
    }
    let _ = writeln!(out, "| Merges (what the single commits don't explain) | {} | {} | | | | |", growth.0 - code, growth.1 - test);
    let _ = writeln!(out, "| **Together** | **{}** | **{}** | **{}** | | | |", growth.0, growth.1, ratio(growth.0, growth.1));
    out
}

fn point_table(rows: &[TagCount], kept: &[Kept], list: &BTreeMap<u32, String>) -> String {
    let mut out = String::from("| Date | Commit | Code | Test code | Most lines came from |\n|---|---|---:|---:|---|\n");
    for r in rows {
        let sums = by_feature(kept.iter().filter(|k| k.end == r.tag), list);
        let top: Vec<String> = sums.iter().filter(|(_, s)| s.code + s.test >= TOP_LINES).take(TOP).map(|(name, s)| format!("{} {:+} / {:+}", name.replace('|', "\\|"), s.code, s.test)).collect();
        let (code, test) = totals(r);
        let _ = writeln!(out, "| {} | `{}` | {code} | {test} | {} |", r.date, r.tag, top.join("; "));
    }
    out
}

/// The section "Lines per feature": empty while there is nothing after `FEATURES_FROM`.
pub(super) fn features_section(rows: &[TagCount], kept: &[Kept], list: &BTreeMap<u32, String>, repeats: &[Repeat], not_counted: &[String]) -> String {
    let Some(start) = rows.iter().position(|r| r.tag == FEATURES_FROM) else { return String::new() };
    let rows = &rows[start..];
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return String::new() };
    if rows.len() < 2 {
        return String::new();
    }
    let growth = (totals(last).0 - totals(first).0, totals(last).1 - totals(first).1);
    let sums = by_feature(kept.iter(), list);
    let mut out = format!(
        "\n## Lines per feature\n\nThe numbers are net (lines added minus lines removed, code and test code apart) from `{}` to `{}`, add-on crates included; a commit counts for the first issue it names that `{LIST_REL}` lists (DEV-245).\n\n",
        first.tag, last.tag
    );
    out += &feature_table(&sums, growth);
    if !repeats.is_empty() {
        let named: Vec<String> = repeats.iter().map(|r| format!("`{}` ({})", r.short(), r.why.trim().trim_end_matches('.'))).collect();
        let _ = writeln!(out, "\nLeft out, because their work is in the history a second time as single commits: {}. The growth of a point which got such a commit first shows under \"Merges\" there.", named.join("; "));
    }
    let unlisted: BTreeSet<u32> = kept.iter().filter(|k| k.commits > 0 && assign(&k.issues, list).0 == NOT_ASSIGNED).filter_map(|k| k.issues.first().copied()).collect();
    if !unlisted.is_empty() {
        let named: Vec<String> = unlisted.iter().map(|n| format!("#{n}")).collect();
        let _ = writeln!(out, "\nNot assigned yet: {}. Add them to `{LIST_REL}`.", named.join(", "));
    }
    if !not_counted.is_empty() {
        let named: Vec<String> = not_counted.iter().map(|n| format!("`{n}`")).collect();
        let _ = writeln!(out, "\nThe commits up to {} could not be counted here (a shallow clone, or a commit that is missing).", named.join(", "));
    }
    let _ = write!(out, "\n### By point\n\nThe {TOP} features with the most lines at each point (at least {TOP_LINES}), as code / test code.\n\n{}", point_table(rows, kept, list));
    out
}
