//! What the window tells of a job in the background that failed (CRASH-012, #1451): one notice for each kind of job, with how often and where the report is.

use super::idle_tests::W;
use super::*;
use crate::job_failure::{Job, Note};
use eframe::egui::PointerButton;

fn note(job: Job, times: u32, places: u32) -> Note {
    Note { job, times, places, report: Some(PathBuf::from("crashes").join("job-000000000001-1.txt")) }
}

// spec: CRASH-012
#[test]
fn crash_012_a_failed_job_is_one_notice_that_says_how_often_and_comes_back_only_for_a_new_place() {
    let mut w = W::new("job-notice");
    let said = "The search failed because of an error in Shale.";
    w.app.job_notes.set(vec![note(Job::Search, 1, 1)]);
    // (a notice is laid out unseen in the first frame it is shown, egui's sizing pass: the frame before the look)
    w.hl.frame(&mut w.app, vec![]);
    assert!(!w.hl.labels(&mut w.app, said).is_empty(), "the notice names the job");
    assert!(w.hl.labels(&mut w.app, "It happened 1 times.").is_empty(), "once is not counted");
    // a worker that fails again and again: the same one notice, with the count
    w.app.job_notes.set(vec![note(Job::Search, 40, 1)]);
    assert_eq!(w.hl.labels(&mut w.app, said).len(), 1, "one notice, not one for each failure");
    assert!(!w.hl.labels(&mut w.app, "It happened 40 times.").is_empty());
    // closed: it stays closed while the same place fails
    let dismiss = w.hl.find_label(&mut w.app, "Dismiss");
    w.hl.click(&mut w.app, dismiss.center(), PointerButton::Primary);
    assert!(w.hl.labels(&mut w.app, said).is_empty(), "the notice is gone");
    w.app.job_notes.set(vec![note(Job::Search, 90, 1)]);
    assert!(w.hl.labels(&mut w.app, said).is_empty(), "and the same place does not bring it back");
    // a place of the source that failed for the first time is news
    w.app.job_notes.set(vec![note(Job::Search, 91, 2)]);
    w.hl.frame(&mut w.app, vec![]);
    assert!(!w.hl.labels(&mut w.app, said).is_empty());
}

// spec: CRASH-012
#[test]
fn crash_012_a_job_whose_feature_shows_its_own_error_gets_no_second_notice() {
    let mut w = W::new("job-notice-own");
    w.app.job_notes.set(vec![note(Job::ChatAccounts, 1, 1), note(Job::MailSync, 2, 1)]);
    w.hl.frame(&mut w.app, vec![]);
    for job in [Job::ChatAccounts, Job::MailSync] {
        assert!(w.hl.labels(&mut w.app, &job.sentence()).is_empty(), "{job:?}");
    }
}
