//! Commits that are points of the history like tags (DEV-244): `tools/loc-report/points.toml`.

use super::timeline::row_seconds;
use super::{git, version_key, TagCount};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// The file of the points, below the root.
const POINTS_REL: &str = "tools/loc-report/points.toml";

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct PointDef {
    /// `YYYY-MM-DD`.
    pub(super) date: String,
    /// The full commit id.
    pub(super) id: String,
}

impl PointDef {
    /// The name of the point's row: the first 9 characters of its id.
    pub(super) fn name(&self) -> String {
        self.id.chars().take(9).collect()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PointFile {
    #[serde(default)]
    commit: Vec<PointDef>,
}

fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let [y, m, d] = parts[..] else { return false };
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    if !(digits(y, 4) && digits(m, 2) && digits(d, 2)) {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (y.parse::<u32>(), m.parse::<u32>(), d.parse::<u32>()) else { return false };
    let leap = y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(leap),
        _ => return false,
    };
    (1..=days).contains(&d)
}

/// Lowercases a commit id of a list file; it has 40 hex digits and no list holds it twice.
pub(super) fn checked_id(file: &str, id: &mut String, seen: &mut BTreeSet<String>) -> Result<(), String> {
    id.make_ascii_lowercase();
    if id.len() != 40 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{file}: `{id}` is no commit id of 40 hex digits"));
    }
    if !seen.insert(id.clone()) {
        return Err(format!("{file} has the commit `{id}` twice"));
    }
    Ok(())
}

/// The points of a `points.toml`: every id once, 40 hex digits, a real date.
pub(super) fn parse_points(text: &str) -> Result<Vec<PointDef>, String> {
    let mut file: PointFile = toml::from_str(text).map_err(|e| format!("{POINTS_REL} is wrong: {e}"))?;
    let mut seen = BTreeSet::new();
    for point in &mut file.commit {
        checked_id(POINTS_REL, &mut point.id, &mut seen)?;
        if !is_date(&point.date) {
            return Err(format!("{POINTS_REL}: `{}` is no date (YYYY-MM-DD)", point.date));
        }
    }
    Ok(file.commit)
}

/// The points below `root`; a missing file means none.
pub(super) fn load_points(root: &Path) -> Result<Vec<PointDef>, String> {
    match fs::read_to_string(root.join(POINTS_REL)) {
        Ok(text) => parse_points(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("cannot read {POINTS_REL}: {e}")),
    }
}

/// The git name of a row: its tag, or the full id of its point.
pub(super) fn reference_of(name: &str, points: &[PointDef]) -> String {
    points.iter().find(|p| p.name() == name).map_or_else(|| format!("refs/tags/{name}"), |p| p.id.clone())
}

/// The commit times (strict ISO) of the points that are in the repository, by row name.
pub(super) fn commit_times(root: &Path, points: &[PointDef]) -> Result<BTreeMap<String, String>, String> {
    let mut times = BTreeMap::new();
    // without an id git would list HEAD
    if !points.is_empty() {
        let mut args = vec!["log", "--no-walk", "--ignore-missing", "--no-show-signature", "--format=%H\t%cI"];
        args.extend(points.iter().map(|p| p.id.as_str()));
        for (id, time) in git(root, &args)?.lines().filter_map(|l| l.split_once('\t')) {
            times.insert(id.chars().take(9).collect(), time.to_string());
        }
    }
    Ok(times)
}

/// Tags and points in the order of their times, at one moment in that of their versions and names.
pub(super) fn sort_rows(rows: &mut [TagCount]) {
    rows.sort_by_cached_key(|r| (row_seconds(&r.time, &r.date), version_key(&r.tag), r.tag.clone()));
}
