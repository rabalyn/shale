#![cfg(test)]

use super::*;
use crate::crash_report::{self, Parts, Report, KEEP};

fn facts() -> (String, String) {
    ("note".to_string(), r#"{"shale":"test"}"#.to_string())
}

fn setup(dir: &std::path::Path) -> Setup {
    Setup { dir: dir.to_path_buf(), version: "0.9.0", build: "b123".to_string(), started: 1_000, home: None, facts }
}

fn crash(crashed: u64) -> Report {
    Report::new(&Parts { version: "0.9.0", build: "b", started: crashed - 5, crashed, place: "src/app.rs:1:1", view: "note", facts: "{}", message: "boom" }, None)
}

// spec: CRASH-012
#[test]
fn crash_012_the_first_failure_at_a_place_writes_one_report_and_later_ones_only_count() {
    let tmp = test_dir::TestDir::new("job-failure-count");
    let failures = Failures::new(setup(&tmp));
    for n in 0..5 {
        let wrote = failures.record(Job::Search, Some("src/search_all/worker.rs:10:5"), "the lamp broke", 2_000 + n);
        assert_eq!(wrote, n == 0, "only the first one at a place writes a report");
    }
    assert_eq!(crash_report::list_jobs(&tmp).len(), 1, "a worker that fails on each request leaves one report for its place");
    assert!(failures.record(Job::Search, Some("src/search_all/worker.rs:99:5"), "another", 2_010), "another place is its own report");
    assert!(failures.record(Job::MailIndex, Some("src/search_all/worker.rs:10:5"), "another job at the same place", 2_011), "the place counts for each job");
    assert_eq!(crash_report::list_jobs(&tmp).len(), 3);
    let mut seen = 0;
    let notes = failures.changes(&mut seen).expect("something changed");
    let search = notes.iter().find(|n| n.job == Job::Search).unwrap();
    assert_eq!((search.times, search.places), (6, 2));
    assert!(search.report.as_ref().is_some_and(|p| p.is_file()), "the note names the first report");
    assert!(failures.changes(&mut seen).is_none(), "nothing changed since the window looked");
    failures.record(Job::Search, Some("src/search_all/worker.rs:10:5"), "again", 2_020);
    assert!(failures.changes(&mut seen).is_some(), "a failure that only counts is still a change: the number grows");
}

// spec: CRASH-012
#[test]
fn crash_012_the_report_of_a_job_is_marked_as_one_and_is_no_crash() {
    let tmp = test_dir::TestDir::new("job-failure-mark");
    let home = tmp.join("home");
    let failures = Failures::new(Setup { home: Some(home.clone()), ..setup(&tmp) });
    let message = format!("No such file: {}/Notes/x.md", home.display());
    failures.record(Job::Search, Some("src/search_all/worker.rs:10:5"), &message, 2_000);
    let files = crash_report::list_jobs(&tmp);
    assert_eq!(files.len(), 1);
    let name = files[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("job-") && name.ends_with(".txt"), "{name}");
    let text = std::fs::read_to_string(&files[0]).unwrap();
    assert!(text.starts_with("Shale job report\n") && text.contains("\njob: search\n"), "{text}");
    let report = crash_report::load(&tmp, &files[0]).expect("a job report reads back");
    assert_eq!(report.job.as_deref(), Some("search"));
    assert_eq!((report.place.as_str(), report.view.as_str(), report.started, report.crashed), ("src/search_all/worker.rs:10:5", "note", 1_000, 2_000));
    assert_eq!(report.message, "No such file: ~/Notes/x.md", "the cleaning of a crash report: the home folder is `~`");
    assert_eq!(Report::parse(&report.to_text()), Ok(report.clone()));
    assert!(text.contains("--- the program's own message (it can hold text of your notes) ---"), "the message is a part of its own");
    assert!(!report.render(false).contains("x.md"), "a copy leaves the message out as for a crash");
    // it is no crash
    assert!(crash_report::list(&tmp).is_empty(), "the list of crash reports does not have it");
    assert!(crash_report::started_times(&tmp).is_empty(), "it explains no run that did not end properly (CRASH-009)");
    assert!(crash_report::unseen(&tmp).is_empty(), "it is never a report that was not shown (CRASH-006)");
    let crash_file = crash_report::write(&tmp, &crash(3_000)).unwrap();
    assert_eq!(crash_report::previous_times(&tmp, &crash_file), None, "it is not the crash before another one (CRASH-008)");
    assert!(!crash_report::is_report_in(&tmp, &files[0]), "no mark is made for it");
}

// spec: CRASH-012
#[test]
fn crash_012_reports_of_jobs_are_kept_apart_and_never_push_out_a_crash_report() {
    let tmp = test_dir::TestDir::new("job-failure-keep");
    let crashes: Vec<_> = (0..KEEP as u64).map(|n| crash_report::write(&tmp, &crash(100 + n)).unwrap()).collect();
    let failures = Failures::new(setup(&tmp));
    for n in 0..(crash_report::JOB_KEEP as u32 + 8) {
        let place = format!("src/a.rs:{n}:1");
        failures.record(Job::Search, Some(place.as_str()), "m", 5_000 + u64::from(n));
    }
    assert_eq!(crash_report::list(&tmp), crashes, "the 10 crash reports are all still there");
    let kept = crash_report::list_jobs(&tmp);
    assert_eq!(kept.len(), crash_report::JOB_KEEP, "the reports of jobs have a limit of their own");
    let newest = crash_report::load(&tmp, kept.last().unwrap()).unwrap();
    assert_eq!(newest.place, format!("src/a.rs:{}:1", crash_report::JOB_KEEP as u32 + 7), "the newest ones stay");
    // a crash report that comes later does not remove a job's report either
    crash_report::write(&tmp, &crash(9_000)).unwrap();
    assert_eq!(crash_report::list_jobs(&tmp), kept);
}

// spec: CRASH-012
#[test]
fn crash_012_a_run_writes_reports_for_a_limited_number_of_places() {
    let tmp = test_dir::TestDir::new("job-failure-places");
    let failures = Failures::new(setup(&tmp));
    for n in 0..(MAX_PLACES as u32 + 10) {
        let place = format!("src/b.rs:{n}:1");
        failures.record(Job::Fonts, Some(place.as_str()), "m", 1);
    }
    let mut seen = 0;
    let notes = failures.changes(&mut seen).unwrap();
    assert_eq!((notes[0].times, notes[0].places), (MAX_PLACES as u32 + 10, MAX_PLACES as u32), "more places are counted and get no report of their own");
    assert!(crash_report::list_jobs(&tmp).len() <= crash_report::JOB_KEEP);
}

// spec: CRASH-012
#[test]
fn crash_012_a_report_that_cannot_be_written_still_counts_and_the_job_goes_on() {
    let tmp = test_dir::TestDir::new("job-failure-unwritable");
    // a plain file where the folder of the reports should be
    let blocked = tmp.join("crashes");
    std::fs::write(&blocked, b"not a folder").unwrap();
    let failures = Failures::new(setup(&blocked));
    assert!(failures.record(Job::Search, Some("src/a.rs:1:1"), "m", 1));
    let mut seen = 0;
    let notes = failures.changes(&mut seen).unwrap();
    assert_eq!((notes[0].times, notes[0].report.clone()), (1, None), "no report, but the failure is counted and the notice can still be drawn");
}

// spec: CRASH-012
#[test]
fn crash_012_every_job_has_a_plain_word_and_a_sentence_in_english_and_german() {
    let mut codes = std::collections::BTreeSet::new();
    for job in Job::ALL {
        assert!(job.code().chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{}", job.code());
        assert!(codes.insert(job.code()), "the words are different");
    }
    crate::i18n::select("en");
    let english: Vec<String> = Job::ALL.iter().map(|j| j.sentence()).collect();
    assert_eq!(english[0], "The search failed because of an error in Shale.");
    crate::i18n::select("de");
    let german: Vec<String> = Job::ALL.iter().map(|j| j.sentence()).collect();
    crate::i18n::select("en");
    for (en, de) in english.iter().zip(&german) {
        assert!(en.ends_with("because of an error in Shale."), "{en}");
        assert!(de.contains("Fehlers in Shale") && de != en, "{de}");
    }
    assert_eq!(Job::times_line(3), "It happened 3 times.");
    assert!(!Job::Search.tells_itself() && Job::ChatAccounts.tells_itself(), "the search gets a notice, the accounts of the chat show their own error");
    assert!(Job::ReadNote.tells_itself(), "a note that could not be read is named by the window itself (DATA-034)");
}
