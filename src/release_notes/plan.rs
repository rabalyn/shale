//! Which versions the release notes show by themselves at the start (UPD-033), and the lines of
//! the overview with their marks (UPD-035): decisions that are functions of the stored version,
//! the running version and the versions of the changelog, so they are tested without a window.

use super::changelog::{Section, UNRELEASED};
use super::store::Saved;
use crate::update::check::Version;

/// The versions of the changelog newest first, as names (`0.8.2`), with [`UNRELEASED`] first when there is a section for it.
/// A section whose name is no version is not listed.
pub fn names(sections: &[Section]) -> Vec<String> {
    sections.iter().filter(|s| s.version == UNRELEASED || Version::parse(&s.version).is_some()).map(|s| s.version.clone()).collect()
}

/// Whether the changes of [`UNRELEASED`] belong to the running program (UPD-034): when the changelog has no section for the
/// running version itself, which is so in a check tag (`0.9.0-rc.1`) and in a build ahead of its last release. In a released
/// version the section is empty or only what came after the release, and is not shown.
pub fn unreleased_belongs(running: &Version, names: &[String]) -> bool {
    names.iter().any(|n| n == UNRELEASED) && !names.iter().any(|n| Version::parse(n).is_some_and(|v| &v == running))
}

/// The versions the first start of `running` shows, newest first (UPD-033): every version after the one that ran last, up
/// to the running one; [`UNRELEASED`] first when it belongs to the running program. `fresh`: a first start of a new
/// install (nothing is shown, there is nothing to catch up on). Without a stored version only the running version's
/// notes are shown. The same or an older version than the last one shows nothing.
pub fn to_show(saved: &Saved, running: &str, fresh: bool, names: &[String]) -> Vec<String> {
    let Some(run) = Version::parse(running) else { return vec![] };
    let own = |v: &str| Version::parse(v).is_some_and(|v| v == run);
    let unreleased: Vec<String> = unreleased_belongs(&run, names).then(|| UNRELEASED.to_string()).into_iter().collect();
    let in_range = |after: Option<&Version>| -> Vec<String> {
        names.iter().filter(|n| Version::parse(n).is_some_and(|v| v <= run && after.is_none_or(|a| &v > a))).cloned().collect()
    };
    match saved.last_version() {
        Some(last) if last >= run => vec![],
        Some(last) => unreleased.into_iter().chain(in_range(Some(&last))).collect(),
        None if fresh => vec![],
        None => unreleased.into_iter().chain(names.iter().filter(|n| own(n)).cloned()).collect(),
    }
}

/// Whether [`to_show`] can have an answer at all: not for the same or an older version than the last one, and not for a
/// fresh install. It is the cheap look before the changelog is unpacked for the decision.
pub fn may_show(saved: &Saved, running: &str, fresh: bool) -> bool {
    match (Version::parse(running), saved.last_version()) {
        (None, _) => false,
        (Some(run), Some(last)) => last < run,
        (Some(_), None) => !fresh,
    }
}

/// What the overview says of a version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The running version.
    Running { since: i64 },
    /// Ran here before, first on this day (unix seconds).
    Installed { since: i64 },
    /// Between versions that ran here, and never ran itself.
    Skipped,
    /// Before the first version this list knows of, or the changes of [`UNRELEASED`] of a program that has no section of its own.
    Unknown,
}

/// One line of the overview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub version: String,
    pub date: Option<String>,
    pub mark: Mark,
}

/// The overview: every version of the changelog newest first, each with its mark (UPD-035). A version is skipped
/// when versions before and after it ran here and it did not; one older than the first that ran here, or newer than the
/// last, is not marked, because nothing is known of it. [`UNRELEASED`] is listed only where it belongs to the running program.
pub fn overview(sections: &[Section], saved: &Saved, running: &str) -> Vec<Line> {
    let all = names(sections);
    let run = Version::parse(running);
    let ran: Vec<(Version, i64)> = saved.installed.iter().filter_map(|e| Version::parse(&e.version).map(|v| (v, e.since))).collect();
    let (first, last) = (ran.iter().map(|(v, _)| v).min().cloned(), ran.iter().map(|(v, _)| v).max().cloned());
    let unreleased = run.as_ref().is_some_and(|r| unreleased_belongs(r, &all));
    sections
        .iter()
        .filter(|s| all.contains(&s.version) && (s.version != UNRELEASED || unreleased))
        .map(|s| {
            let mark = match Version::parse(&s.version) {
                None => Mark::Unknown,
                Some(v) => match ran.iter().find(|(r, _)| *r == v) {
                    Some((_, since)) if run.as_ref() == Some(&v) => Mark::Running { since: *since },
                    Some((_, since)) => Mark::Installed { since: *since },
                    None if first.as_ref().is_some_and(|f| &v > f) && last.as_ref().is_some_and(|l| &v < l) => Mark::Skipped,
                    None => Mark::Unknown,
                },
            };
            Line { version: s.version.clone(), date: s.date.clone(), mark }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::store::Entry;
    use super::*;

    fn names_of(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn saved(last: &str, ran: &[&str]) -> Saved {
        Saved { version: 1, last: last.into(), installed: ran.iter().enumerate().map(|(i, v)| Entry { version: v.to_string(), since: 1_000_000 * (i as i64 + 1) }).collect() }
    }

    const RELEASES: [&str; 5] = ["0.9.0", "0.8.2", "0.8.1", "0.8.0", "0.7.6"];

    fn with_unreleased() -> Vec<String> {
        names_of(&[&[UNRELEASED][..], &RELEASES[..]].concat())
    }

    // spec: UPD-033
    #[test]
    fn upd_033_one_version_after_the_last_shows_its_notes_alone() {
        assert_eq!(to_show(&saved("0.8.2", &["0.8.2"]), "0.9.0", false, &with_unreleased()), names_of(&["0.9.0"]));
    }

    // spec: UPD-033
    #[test]
    fn upd_033_skipped_versions_show_too_newest_first() {
        assert_eq!(to_show(&saved("0.8.0", &["0.8.0"]), "0.9.0", false, &with_unreleased()), names_of(&["0.9.0", "0.8.2", "0.8.1"]));
    }

    // spec: UPD-033
    #[test]
    fn upd_033_a_fresh_install_shows_nothing() {
        assert!(to_show(&Saved::default(), "0.9.0", true, &with_unreleased()).is_empty());
    }

    // spec: UPD-033
    #[test]
    fn upd_033_the_same_version_and_a_downgrade_show_nothing() {
        let n = with_unreleased();
        assert!(to_show(&saved("0.9.0", &["0.9.0"]), "0.9.0", false, &n).is_empty());
        assert!(to_show(&saved("0.9.0", &["0.8.2", "0.9.0"]), "0.8.2", false, &n).is_empty(), "going back is not announced");
        assert!(to_show(&saved("0.9.0", &["0.9.0"]), "0.8.1", false, &n).is_empty());
    }

    // spec: UPD-033, UPD-034
    #[test]
    fn upd_033_a_pre_release_shows_what_is_not_released_yet_and_the_versions_after_the_last() {
        let n = with_unreleased();
        // 0.9.0-rc.1 is before 0.9.0: the section of 0.9.0 is not a change of this program yet
        assert_eq!(to_show(&saved("0.8.2", &["0.8.2"]), "0.9.0-rc.1", false, &n), names_of(&[UNRELEASED]));
        assert_eq!(to_show(&saved("0.8.0", &["0.8.0"]), "0.9.0-rc.1", false, &n), names_of(&[UNRELEASED, "0.8.2", "0.8.1"]));
        // the next check tag: shown again, it is a new version
        assert_eq!(to_show(&saved("0.9.0-rc.1", &["0.9.0-rc.1"]), "0.9.0-rc.2", false, &n), names_of(&[UNRELEASED]));
        // the release after the pre-release: its own section, no Unreleased
        assert_eq!(to_show(&saved("0.9.0-rc.2", &["0.9.0-rc.2"]), "0.9.0", false, &n), names_of(&["0.9.0"]));
    }

    // spec: UPD-033
    #[test]
    fn upd_033_without_a_stored_version_only_the_running_versions_notes_show() {
        assert_eq!(to_show(&Saved::default(), "0.9.0", false, &with_unreleased()), names_of(&["0.9.0"]));
        assert_eq!(to_show(&Saved::default(), "0.9.0-rc.1", false, &with_unreleased()), names_of(&[UNRELEASED]));
        // a stored last that is no version is no stored version
        assert_eq!(to_show(&saved("garbage", &[]), "0.8.1", false, &with_unreleased()), names_of(&["0.8.1"]));
    }

    // spec: UPD-034
    #[test]
    fn upd_034_unreleased_belongs_only_to_a_program_without_a_section_of_its_own() {
        let n = with_unreleased();
        assert!(unreleased_belongs(&Version::parse("0.9.0-rc.1").unwrap(), &n));
        assert!(unreleased_belongs(&Version::parse("0.9.1").unwrap(), &n), "a build ahead of its last release");
        assert!(!unreleased_belongs(&Version::parse("0.9.0").unwrap(), &n), "a released version has its own section");
        assert!(!unreleased_belongs(&Version::parse("0.9.0-rc.1").unwrap(), &names_of(&RELEASES)), "no Unreleased section, nothing to show");
        assert!(to_show(&saved("0.8.2", &["0.8.2"]), "0.9.0", false, &n).iter().all(|n| n != UNRELEASED));
    }

    fn sections_of(list: &[&str]) -> Vec<Section> {
        list.iter().map(|v| Section { version: v.to_string(), date: (*v != UNRELEASED).then(|| "2026-11-01".to_string()), body: "- x".into() }).collect()
    }

    // spec: UPD-035
    #[test]
    fn upd_035_the_overview_marks_installed_running_and_skipped_versions() {
        let s = sections_of(&[UNRELEASED, "0.9.0", "0.8.2", "0.8.1", "0.8.0", "0.7.6"]);
        let lines = overview(&s, &saved("0.9.0", &["0.8.0", "0.8.2", "0.9.0"]), "0.9.0");
        let marks: Vec<_> = lines.iter().map(|l| (l.version.as_str(), l.mark.clone())).collect();
        assert_eq!(
            marks,
            [
                ("0.9.0", Mark::Running { since: 3_000_000 }),
                ("0.8.2", Mark::Installed { since: 2_000_000 }),
                ("0.8.1", Mark::Skipped),
                ("0.8.0", Mark::Installed { since: 1_000_000 }),
                ("0.7.6", Mark::Unknown),
            ],
            "Unreleased is not listed in a released version"
        );
        assert_eq!(lines[0].date.as_deref(), Some("2026-11-01"));
    }

    // spec: UPD-035
    #[test]
    fn upd_035_the_overview_of_a_pre_release_lists_the_unreleased_changes_first() {
        let s = sections_of(&[UNRELEASED, "0.8.2", "0.8.1"]);
        let lines = overview(&s, &saved("0.9.0-rc.1", &["0.8.2", "0.9.0-rc.1"]), "0.9.0-rc.1");
        assert_eq!(lines[0].version, UNRELEASED);
        assert_eq!(lines[1].mark, Mark::Installed { since: 1_000_000 });
        assert_eq!(lines[2].mark, Mark::Unknown, "older than the first version that ran here");
    }

    // spec: UPD-035
    #[test]
    fn upd_035_with_nothing_stored_no_version_is_called_skipped() {
        let s = sections_of(&["0.8.2", "0.8.1"]);
        assert!(overview(&s, &Saved::default(), "0.8.2").iter().all(|l| l.mark == Mark::Unknown));
    }
}
