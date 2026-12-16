use super::boot::{same, TOLERANCE_SECS};
use super::*;

/// A run of its own: its own mark in its own folder.
fn start_in(folder: &Path, boot: &str, started: u64, version: &str, reports: &[u64]) -> Result<RunMark, String> {
    let mut mark = RunMark::default();
    mark.start(folder, boot, started, version, reports)?;
    Ok(mark)
}

const BOOT: &str = "id:2f6a-first-boot";

fn mark_file(folder: &Path) -> PathBuf {
    folder.join(MARK_FILE)
}

fn put(folder: &Path, name: &str, bytes: &[u8]) {
    std::fs::create_dir_all(folder).unwrap();
    fsutil::write_atomic(&folder.join(name), bytes).unwrap();
}

/// A mark of an earlier run, as the file of the data folder holds it.
fn old_mark(started: u64, boot: &str) -> Mark {
    Mark { format: FORMAT, version: "0.9.0".into(), started, boot: boot.into() }
}

fn write_old(folder: &Path, mark: &Mark) {
    put(folder, MARK_FILE, &serde_json::to_vec(mark).unwrap());
}

// spec: CRASH-010
#[test]
fn crash_010_the_start_of_the_computer_is_compared_by_its_id_or_by_its_time_with_a_tolerance_and_otherwise_not_at_all() {
    assert_eq!(same("id:a", "id:a", TOLERANCE_SECS), Some(true));
    assert_eq!(same("id:a", "id:b", TOLERANCE_SECS), Some(false), "another run of the computer");
    // times: the clock can be set, so a little apart is the same boot
    assert_eq!(same("time:1000", "time:1000", TOLERANCE_SECS), Some(true));
    assert_eq!(same("time:1000", "time:1299", TOLERANCE_SECS), Some(true));
    assert_eq!(same("time:1299", "time:1000", TOLERANCE_SECS), Some(true));
    assert_eq!(same("time:1000", "time:1301", TOLERANCE_SECS), Some(false));
    assert_eq!(same("time:1000", "time:5000", TOLERANCE_SECS), Some(false), "a restart of the computer");
    // what cannot be told gives no answer
    for (a, b) in [("", "id:a"), ("id:a", ""), ("", ""), ("id:a", "time:1000"), ("time:1", "id:a"), ("time:x", "time:1"), ("id:", "id:"), ("weird", "weird")] {
        assert_eq!(same(a, b, TOLERANCE_SECS), None, "{a:?} {b:?}");
    }
    // and this computer tells a start of its own on the systems that can, in a shape that compares with itself
    let now = boot::current();
    assert!(now.is_empty() || same(&now, &now, TOLERANCE_SECS) == Some(true), "{now:?}");
}

// spec: CRASH-009
#[test]
fn crash_009_an_old_mark_of_the_same_run_of_the_computer_that_no_report_explains_is_an_end_that_was_not_proper() {
    let old = old_mark(500, BOOT);
    assert_eq!(verdict(&old, BOOT, &[]), Verdict::DidNotEnd);
    assert_eq!(verdict(&old, BOOT, &[1, 2]), Verdict::DidNotEnd, "a report of another run explains nothing");
    assert_eq!(verdict(&old, BOOT, &[1, 500]), Verdict::Explained, "a report of the same start of the run: the crash window or its notice has it");
    // after a restart of the computer, nothing is said (CRASH-010), with or without a report
    assert_eq!(verdict(&old, "id:other-boot", &[]), Verdict::Silent);
    assert_eq!(verdict(&old, "id:other-boot", &[500]), Verdict::Silent);
    // when the computer's start cannot be told, nothing is said
    assert_eq!(verdict(&old, "", &[]), Verdict::Silent);
    assert_eq!(verdict(&old_mark(500, ""), BOOT, &[]), Verdict::Silent);
    assert_eq!(verdict(&old_mark(500, "id:x"), "time:1100", &[]), Verdict::Silent, "an id and a time are not compared");
    // a boot time is the same boot within the tolerance, and another one beyond it
    assert_eq!(verdict(&old_mark(500, "time:1000"), "time:1100", &[]), Verdict::DidNotEnd);
    assert_eq!(verdict(&old_mark(500, "time:1000"), "time:1100", &[500]), Verdict::Explained);
    assert_eq!(verdict(&old_mark(500, "time:1000"), "time:9000", &[]), Verdict::Silent);
}

// spec: CRASH-009
#[test]
fn crash_009_a_run_writes_its_mark_and_an_old_one_of_the_same_boot_leaves_a_notice_that_is_kept_until_it_is_closed() {
    let tmp = test_dir::TestDir::new("run-mark-start");
    let folder = tmp.join("shale");
    // the first start of all: a mark, no notice
    start_in(&folder, BOOT, 100, "0.9.0", &[]).unwrap();
    assert_eq!(read(&mark_file(&folder)), Read::Mark(old_mark(100, BOOT)));
    assert_eq!(notice(&folder), None);
    // that run was killed (the mark is still there): the next start says so, and writes its own mark after it
    start_in(&folder, BOOT, 200, "0.9.0", &[]).unwrap();
    assert_eq!(notice(&folder), Some(old_mark(100, BOOT)), "the run that did not end");
    assert_eq!(read(&mark_file(&folder)), Read::Mark(old_mark(200, BOOT)));
    // the second run dies too: the notice of the first is not lost, and it is not said twice
    start_in(&folder, BOOT, 300, "0.9.0", &[]).unwrap();
    assert_eq!(notice(&folder), Some(old_mark(100, BOOT)));
    // the person closes it: it does not come back for the same ends
    dismiss_notice(&folder);
    assert_eq!(notice(&folder), None);
    // (and the mark of the last run is what the next start reads)
    start_in(&folder, BOOT, 400, "0.9.0", &[]).unwrap();
    assert_eq!(notice(&folder), Some(old_mark(300, BOOT)));
}

// spec: CRASH-010
#[test]
fn crash_010_after_a_restart_of_the_computer_or_with_an_unknown_start_nothing_is_said_and_the_mark_is_replaced() {
    let tmp = test_dir::TestDir::new("run-mark-other-boot");
    let folder = tmp.join("shale");
    write_old(&folder, &old_mark(100, "id:the-boot-before"));
    start_in(&folder, BOOT, 200, "0.9.0", &[]).unwrap();
    assert_eq!(notice(&folder), None, "a power cut or a restart of the computer is not said");
    assert_eq!(read(&mark_file(&folder)), Read::Mark(old_mark(200, BOOT)));
    // the start of the computer cannot be told now
    start_in(&folder, "", 300, "0.9.0", &[]).unwrap();
    assert_eq!(notice(&folder), None);
    start_in(&folder, BOOT, 400, "0.9.0", &[]).unwrap();
    assert_eq!(notice(&folder), None, "and an old mark without a start of the computer says nothing either");
}

// spec: CRASH-009
#[test]
fn crash_009_a_damaged_too_big_or_newer_mark_is_removed_without_a_notice() {
    let tmp = test_dir::TestDir::new("run-mark-damaged");
    let folder = tmp.join("shale");
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("garbage", b"not json at all".to_vec()),
        ("empty", vec![]),
        ("too big", vec![b'x'; MAX_BYTES + 1]),
        ("newer", br#"{"format":2,"version":"9.9.9","started":1,"boot":"id:2f6a-first-boot"}"#.to_vec()),
        ("a field of the wrong kind", br#"{"format":1,"version":7,"started":"1","boot":"x"}"#.to_vec()),
        ("a text too long", serde_json::to_vec(&old_mark(1, &"b".repeat(MAX_FIELD + 1))).unwrap()),
        ("not utf-8", vec![0xff, 0xfe, 0x00]),
    ];
    for (what, bytes) in cases {
        put(&folder, MARK_FILE, &bytes);
        assert_eq!(read(&mark_file(&folder)), Read::Unusable, "{what}");
        start_in(&folder, BOOT, 50, "0.9.0", &[]).unwrap();
        assert_eq!(notice(&folder), None, "{what}: no notice");
        assert_eq!(read(&mark_file(&folder)), Read::Mark(old_mark(50, BOOT)), "{what}: the new mark is written");
    }
    // a notice file that is damaged is removed, and says nothing
    put(&folder, NOTICE_FILE, b"{broken");
    assert_eq!(notice(&folder), None);
    assert!(!folder.join(NOTICE_FILE).exists());
    // a mark that is a folder is no mark
    std::fs::remove_file(mark_file(&folder)).unwrap();
    std::fs::create_dir_all(mark_file(&folder)).unwrap();
    assert_eq!(read(&mark_file(&folder)), Read::Unusable);
}

// spec: CRASH-010
#[test]
fn crash_010_a_crash_that_has_a_report_of_the_same_run_leaves_one_notice_and_not_two() {
    let tmp = test_dir::TestDir::new("run-mark-reported");
    let folder = tmp.join("shale");
    write_old(&folder, &old_mark(500, BOOT));
    // the report of that run (its `started` is the start of the run) is in the crash folder: the crash window or its notice has it
    start_in(&folder, BOOT, 600, "0.9.0", &[500]).unwrap();
    assert_eq!(notice(&folder), None, "the mark goes without a second notice");
    assert_eq!(read(&mark_file(&folder)), Read::Mark(old_mark(600, BOOT)));
    // the report of another run does not explain it
    start_in(&folder, BOOT, 700, "0.9.0", &[500]).unwrap();
    assert_eq!(notice(&folder), Some(old_mark(600, BOOT)));
}

// spec: CRASH-010
#[test]
fn crash_010_the_mark_of_a_run_is_read_from_the_folder_of_the_reports_by_the_start_of_the_run() {
    use crate::crash_report::{started_times, write, Parts, Report};
    let tmp = test_dir::TestDir::new("run-mark-report-starts");
    let reports = tmp.join("crashes");
    assert!(started_times(&reports).is_empty());
    for (started, crashed) in [(500, 520), (900, 950)] {
        write(&reports, &Report::new(&Parts { version: "0.9.0", build: "b", started, crashed, place: "src/a.rs:1:1", view: "note", facts: "{}", message: "m" }, None)).unwrap();
    }
    let mut starts = started_times(&reports);
    starts.sort();
    assert_eq!(starts, [500, 900]);
}

// spec: CRASH-010
#[test]
fn crash_010_each_end_that_is_no_crash_takes_the_mark_away_and_a_cancelled_session_end_puts_it_back() {
    let tmp = test_dir::TestDir::new("run-mark-ends");
    let folder = tmp.join("shale");
    let there = || mark_file(&folder).exists();
    // the normal end: closed, saved, the restart of an update
    let mut run = start_in(&folder, BOOT, 10, "0.9.0", &[]).unwrap();
    assert!(there() && run.on_disk());
    run.end();
    assert!(!there(), "end");
    run.end();
    // the system ends the session: the mark goes the moment it is heard, whatever follows
    let mut run = start_in(&folder, BOOT, 10, "0.9.0", &[]).unwrap();
    run.settle();
    assert!(!there() && !run.on_disk(), "settle");
    run.settle();
    // ... and a session end that is cancelled puts it back, as it was
    run.restore();
    assert_eq!(read(&mark_file(&folder)), Read::Mark(old_mark(10, BOOT)), "restore");
    assert!(run.on_disk());
    // a restore of a run that has ended does nothing
    run.end();
    run.restore();
    assert!(!there());
    // only the normal window that holds the lock writes it
    assert!(writes(true, true));
    assert!(!writes(true, false), "a second Shale");
    assert!(!writes(false, true), "a command or a run of the testing aids");
    assert!(!writes(false, false));
}

// spec: CRASH-009
#[test]
fn crash_009_a_mark_that_cannot_be_replaced_removes_the_old_one_so_that_the_same_end_is_not_said_again() {
    let tmp = test_dir::TestDir::new("run-mark-not-replaced");
    let folder = tmp.join("shale");
    write_old(&folder, &old_mark(100, BOOT));
    let mut run = RunMark::default();
    let failed = run.start_with(&folder, BOOT, 200, "0.9.0", &[], |_, _| Err(std::io::Error::other("the disk is full")));
    assert!(failed.unwrap_err().contains("the disk is full"));
    assert_eq!(notice(&folder), Some(old_mark(100, BOOT)), "the end was said, once");
    assert_eq!(read(&mark_file(&folder)), Read::Missing, "the old mark is used up and is removed, as the new one cannot take its place");
    assert!(!run.on_disk());
    dismiss_notice(&folder);
    // the next start finds no mark and says nothing
    start_in(&folder, BOOT, 300, "0.9.0", &[]).unwrap();
    assert_eq!(notice(&folder), None, "not the same end again after the person closed the notice");
}

// spec: CRASH-009
#[test]
fn crash_009_a_mark_that_cannot_be_written_is_an_error_and_nothing_else() {
    let tmp = test_dir::TestDir::new("run-mark-blocked");
    let blocked = tmp.join("blocked");
    fsutil::write_atomic(&blocked, b"a file").unwrap();
    assert!(start_in(&blocked.join("shale"), BOOT, 1, "0.9.0", &[]).is_err());
    assert!(notice(&blocked.join("shale")).is_none());
}
