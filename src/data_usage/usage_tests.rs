//! Tests of the data usage module (USE): every clear and prune routine on temporary folders,
//! the retention settings, the schedule, the record and the counting.

use super::*;
use std::fs;
use std::path::Path;

fn temp(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(&format!("usage-{tag}"));
    d
}

fn write(p: &Path, bytes: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

/// Give a file a modification time `days` days ago.
fn age(p: &Path, days: u64) {
    let t = std::time::SystemTime::now() - Duration::from_secs(days * 86_400);
    fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
}

/// A folder with a bit of every cache, and saved data next to them that must stay.
fn places_with_caches(tag: &str) -> (Places, test_dir::TestDir) {
    let d = temp(tag);
    let mut p = Places::in_folder(&d);
    let vault = d.join("vault");
    write(&vault.join("Note.md"), b"# hi");
    write(&crate::import::tagwords::file_in(&vault), b"{}");
    p.vault = Some(vault);
    write(&p.pictures.join("0123456789abcdef.png"), &[1; 100]);
    write(&p.pictures.join("fedcba9876543210.jpg"), &[1; 50]);
    write(&p.pictures.join("readme.txt"), b"not a picture of the cache");
    write(&p.mail_root.join("acct1/INBOX/7/1.eml"), b"Subject: keep\r\n\r\nbody");
    write(&p.mail_root.join("index.backup-2026-11-01.sqlite"), &[0; 10]);
    write(&p.mail_root.join("index.backup-2026-11-02.sqlite"), &[0; 10]);
    write(&p.mail_root.join("index.sqlite.broken-2026-10-01"), &[0; 20]);
    write(&p.debug_log, &[b'k'; 30]);
    (p, d)
}

/// A history file with one step per entry of `times` (unix seconds), in the undo folder of the
/// vault of `p`; `version` is that of the file.
fn undo_file(p: &Places, name: &str, version: u32, times: &[i64]) -> PathBuf {
    let steps: Vec<String> = times.iter().map(|t| format!(r#"{{"at": 0, "removed": "", "inserted": "x", "time": {t}}}"#)).collect();
    let text = format!(r#"{{"version": {version}, "path": "{name}.md", "undo": [{}], "redo": [], "known": "x"}}"#, steps.join(","));
    let f = p.vault.as_ref().unwrap().join(".shale/undo").join(format!("{name}.json"));
    write(&f, text.as_bytes());
    f
}

fn undo_names(p: &Places) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(p.vault.as_ref().unwrap().join(".shale/undo")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

// spec: USE-017, USE-006
#[test]
fn the_undo_histories_are_counted_with_the_age_of_the_oldest_step() {
    let (p, _d) = places_with_caches("undo-stats");
    assert_eq!(stats(CacheId::UNDO_HISTORIES, &p), Ok(CacheStats::default()), "no folder, no entries");
    undo_file(&p, "a", 1, &[5_000, 9_000]);
    undo_file(&p, "b", 1, &[7_000]);
    write(&p.vault.as_ref().unwrap().join(".shale/undo/c.json.broken-2026-10-01-000000"), &[0; 7]);
    write(&p.vault.as_ref().unwrap().join(".shale/undo/other.txt"), b"not ours");
    let s = stats(CacheId::UNDO_HISTORIES, &p).unwrap();
    assert_eq!((s.entries, s.oldest), (3, Some(5_000)), "the files of the cache, the time of the oldest step");
    assert!(s.bytes > 7);
    assert!(std::path::Path::new(&p.location(CacheId::UNDO_HISTORIES)).ends_with(std::path::Path::new(".shale").join("undo")), "a folder, shown with the separators of the system");
    let mut none = p.clone();
    none.vault = None;
    assert_eq!(stats(CacheId::UNDO_HISTORIES, &none), Ok(CacheStats::default()));
    assert_eq!(none.location(CacheId::UNDO_HISTORIES), "(no vault open)");
}

// spec: USE-017, USE-022, EDIT-022
#[test]
fn the_undo_prune_drops_old_steps_empty_files_and_every_damaged_copy_and_spares_newer_files() {
    let (p, _d) = places_with_caches("undo-prune");
    let now = crate::time::now();
    let day = 86_400;
    let (fresh, old) = (now - day, now - 40 * day);
    undo_file(&p, "mixed", 1, &[old, fresh]);
    undo_file(&p, "fresh", 1, &[fresh]);
    undo_file(&p, "stale", 1, &[old]);
    let newer = undo_file(&p, "newer", 99, &[old]);
    let dir = p.vault.as_ref().unwrap().join(".shale/undo");
    write(&dir.join("x.json.broken-2026-11-15-120000"), b"{");
    write(&dir.join("y.json.broken-2020-01-01-000000-2"), b"{");
    write(&dir.join("other.txt"), b"not ours");
    let r = CacheRetention::default();
    let freed = prune(CacheId::UNDO_HISTORIES, &p, &r, now).unwrap();
    assert_eq!(freed.entries, 4, "one rewritten, one empty file and two damaged copies");
    assert_eq!(undo_names(&p), ["fresh.json", "mixed.json", "newer.json", "other.txt"]);
    let mixed = fs::read_to_string(dir.join("mixed.json")).unwrap();
    assert!(mixed.contains(&fresh.to_string()) && !mixed.contains(&old.to_string()), "only the old step went: {mixed}");
    assert!(newer.exists(), "a file from a newer Shale is left alone");
    // forever: no step goes, but the damaged copies still do
    write(&dir.join("z.json.broken-2026-11-16-000000"), b"{");
    undo_file(&p, "stale", 1, &[old]);
    let forever = CacheRetention { undo_days: None, ..Default::default() };
    assert_eq!(prune(CacheId::UNDO_HISTORIES, &p, &forever, now).map(|f| f.entries), Ok(1));
    assert!(undo_names(&p).contains(&"stale.json".to_string()));
    let mut none = p.clone();
    none.vault = None;
    assert_eq!(prune(CacheId::UNDO_HISTORIES, &none, &r, now), Ok(Freed::default()));
}

// spec: USE-017, USE-007
#[test]
fn the_undo_clear_deletes_histories_and_damaged_copies_only_and_the_live_ones_forget() {
    let (p, _d) = places_with_caches("undo-clear");
    let now = crate::time::now();
    let dir = p.vault.as_ref().unwrap().join(".shale/undo");
    undo_file(&p, "a", 1, &[now]);
    undo_file(&p, "b", 1, &[now]);
    let newer = undo_file(&p, "newer", 99, &[now]);
    write(&dir.join("c.json.broken-2026-11-15-120000"), b"{");
    write(&dir.join("d.json"), b"{ garbage");
    write(&dir.join("other.txt"), b"not ours");
    assert_eq!(clear(CacheId::UNDO_HISTORIES, &p, None).map(|f| f.entries), Ok(4));
    assert_eq!(undo_names(&p), ["newer.json", "other.txt"]);
    assert!(newer.exists() && p.vault.as_ref().unwrap().join("Note.md").exists() && p.vault.as_ref().unwrap().join(".shale/tag-words.json").exists());
    // the histories in memory are emptied by the window (app.rs); here: the helper
    let mut live = crate::undo::Histories::default();
    live.open_vault(p.vault.as_ref().unwrap(), now as u64);
    live.of(Path::new("n.md")).checkpoint("one");
    live.of(Path::new("n.md")).checkpoint("one two");
    live.clear_loaded();
    let mut t = "one two".to_string();
    assert_eq!(live.of(Path::new("n.md")).undo(&mut t), None, "u has nothing to undo");
    let mut none = p.clone();
    none.vault = None;
    assert_eq!(clear(CacheId::UNDO_HISTORIES, &none, None), Ok(Freed::default()));
}

// spec: USE-007, USE-010, USE-013, USE-014, USE-015, USE-016
#[test]
fn each_clear_removes_only_its_own_files_and_never_saved_data() {
    let (p, _d) = places_with_caches("clear");
    assert_eq!(clear(CacheId::SOCIAL_PICTURES, &p, None), Ok(Freed { bytes: 150, entries: 2 }));
    assert!(p.pictures.join("readme.txt").exists(), "a file that is not the cache's own stays");
    assert_eq!(clear(CacheId::MAIL_BACKUPS, &p, None), Ok(Freed { bytes: 20, entries: 2 }));
    assert_eq!(clear(CacheId::MAIL_BROKEN, &p, None), Ok(Freed { bytes: 20, entries: 1 }));
    assert_eq!(clear(CacheId::TAG_WORDS, &p, None), Ok(Freed { bytes: 2, entries: 1 }));
    assert_eq!(clear(CacheId::DEBUG_LOG, &p, None), Ok(Freed { bytes: 30, entries: 1 }));
    assert_eq!(fs::metadata(&p.debug_log).unwrap().len(), 0, "the log is emptied, not removed (a recording goes on)");
    assert!(clear(CacheId::MAIL_INDEX, &p, None).unwrap_err().contains("not open"), "the rebuild needs the open store");
    assert!(p.mail_root.join("acct1/INBOX/7/1.eml").exists() && p.vault.as_ref().unwrap().join("Note.md").exists(), "saved data stays");
    for id in CacheId::all().into_iter().filter(|id| *id != CacheId::MAIL_INDEX) {
        assert_eq!(clear(id, &p, None).map(|f| f.entries), Ok(0), "{id:?}: clearing an empty cache is fine");
    }
}

// spec: USE-012
#[test]
fn the_mail_index_is_rebuilt_through_the_open_store() {
    let (p, _d) = places_with_caches("rebuild");
    let store = crate::mail::store::MailStore::open(&p.mail_root).unwrap();
    assert_eq!(store.reader().unwrap().count_messages().unwrap(), 1, "the file was indexed at the start");
    let before = stats(CacheId::MAIL_INDEX, &p).unwrap();
    assert!(before.bytes > 0 && before.entries == 1, "{before:?}");
    assert_eq!(clear(CacheId::MAIL_INDEX, &p, Some((&store, &crate::busy::Cancel::default()))).map(|f| f.entries), Ok(1));
    drop(store);
}

// spec: USE-022, USE-014
#[test]
fn each_prune_follows_its_retention_settings() {
    let (p, _d) = places_with_caches("prune");
    let now = crate::time::now();
    age(&p.pictures.join("0123456789abcdef.png"), 40);
    let r = CacheRetention::default();
    assert_eq!(prune(CacheId::SOCIAL_PICTURES, &p, &r, now), Ok(Freed { bytes: 100, entries: 1 }), "older than 30 days");
    let tiny = CacheRetention { picture_mb: Some(0), debug_log_mb: Some(0), mail_backups: Some(1), broken_days: Some(30), ..Default::default() };
    assert_eq!(prune(CacheId::SOCIAL_PICTURES, &p, &tiny, now).map(|f| f.entries), Ok(1), "over the size: the oldest go");
    assert_eq!(prune(CacheId::MAIL_BACKUPS, &p, &tiny, now).map(|f| f.entries), Ok(1));
    assert!(p.mail_root.join("index.backup-2026-11-02.sqlite").exists(), "the newest stays");
    let late = crate::time::days_from_civil(2026, 11, 15) * 86_400;
    assert_eq!(prune(CacheId::MAIL_BROKEN, &p, &r, late).map(|f| f.entries), Ok(0), "damaged copies are kept forever by default");
    assert_eq!(prune(CacheId::MAIL_BROKEN, &p, &tiny, late).map(|f| f.entries), Ok(1), "older than 30 days by the date in the name");
    assert_eq!(prune(CacheId::DEBUG_LOG, &p, &r, now).map(|f| f.entries), Ok(0), "under 10 MB");
    assert_eq!(prune(CacheId::DEBUG_LOG, &p, &tiny, now).map(|f| f.entries), Ok(1), "over the limit: emptied");
    for id in [CacheId::MAIL_INDEX, CacheId::TAG_WORDS] {
        assert_eq!(prune(id, &p, &tiny, now), Ok(Freed::default()), "{id:?} is kept current");
    }
}

// spec: USE-020, USE-017
#[test]
fn the_retention_settings_have_defaults_and_take_forever() {
    let c: crate::config::Config = serde_json::from_str("{}").unwrap();
    assert_eq!(c.caches, CacheRetention::default());
    assert_eq!((c.caches.picture_days, c.caches.picture_mb, c.caches.post_days, c.caches.posts_per_account), (Some(30), Some(500), Some(365), Some(10_000)));
    assert_eq!((c.caches.mail_backups, c.caches.broken_days, c.caches.debug_log_mb, c.caches.undo_days), (Some(3), None, Some(10), Some(30)));
    let c: crate::config::Config = serde_json::from_str(r#"{"caches": {"undo_days": null}}"#).unwrap();
    assert_eq!(c.caches.undo_days, None, "forever");
    let c: crate::config::Config = serde_json::from_str(r#"{"caches": {"picture_days": null, "mail_backups": 5}}"#).unwrap();
    assert_eq!(c.caches.undo_days, Some(30), "a config file from before the setting gets the default");
    let c: crate::config::Config = serde_json::from_str(r#"{"caches": {"picture_days": null, "mail_backups": 5}}"#).unwrap();
    assert_eq!((c.caches.picture_days, c.caches.mail_backups, c.caches.picture_mb), (None, Some(5), Some(500)), "null is forever, missing is the default");
    let back: crate::config::Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(back.caches, c.caches);
    let c: crate::config::Config = serde_json::from_str(r#"{"caches": "oops"}"#).unwrap();
    assert_eq!(c.caches, CacheRetention::default(), "a value of the wrong shape loads as the default");
    for id in CacheId::all() {
        assert_eq!(dialog::fields(id).is_empty(), id.kept_current(), "{id:?}");
    }
}

// spec: USE-021
#[test]
fn values_out_of_range_are_brought_into_it() {
    let mut r = CacheRetention { picture_days: Some(0), picture_mb: Some(u32::MAX), mail_backups: Some(0), broken_days: None, ..Default::default() };
    dialog::sanitize(&mut r);
    assert_eq!((r.picture_days, r.picture_mb, r.mail_backups, r.broken_days), (Some(1), Some(100_000), Some(1), None));
}

// spec: USE-008, USE-017, CRASH-003
#[test]
fn clear_asks_first_only_for_the_mail_index_the_damaged_copies_the_undo_histories_and_the_typst_templates() {
    let d = temp("confirm");
    let mut u = DataUsage::new(Places::in_folder(&d));
    for id in CacheId::all() {
        u.confirm = None;
        let asked = dialog::clear_clicked(&mut u, id);
        let slow = matches!(id, CacheId::MAIL_INDEX | CacheId::MAIL_BROKEN | CacheId::UNDO_HISTORIES | CacheId::TYPST_PACKAGES | CacheId::MERMAID_FONTS | CacheId::CRASH_REPORTS);
        assert_eq!(asked.is_none(), slow, "{id:?}");
        assert_eq!(u.confirm == Some(id), slow);
        assert_eq!(id.confirm_text().is_some(), slow);
    }
}

// spec: USE-023, USE-024
#[test]
fn the_cleanup_runs_a_minute_after_the_start_then_daily_and_after_a_setting_settles() {
    let d = temp("schedule");
    let mut u = DataUsage::new(Places::in_folder(&d));
    let t0 = u.started;
    let wall = 1_000_000_000;
    assert!(u.due(t0 + Duration::from_secs(30), wall).is_empty(), "not right at the start");
    let all: Vec<CacheId> = CacheId::all().into_iter().filter(|id| !id.kept_current()).collect();
    assert_eq!(u.due(t0 + START_DELAY, wall), all);
    assert_eq!(u.record.last_run, Some(wall));
    assert!(u.due(t0 + START_DELAY + Duration::from_secs(5), wall).is_empty(), "once");
    assert_eq!(u.due(t0 + START_DELAY + EVERY, wall + 86_400), all, "and again a day later");
    u.setting_changed(CacheId::DEBUG_LOG);
    let now = Instant::now();
    assert!(u.due(now, wall).is_empty(), "not while the value is still being changed");
    assert_eq!(u.due(now + SETTLE, wall), [CacheId::DEBUG_LOG]);
    // a restart within the 24 hours: no cleanup at the start
    let mut again = DataUsage::new(Places::in_folder(&d));
    again.record.last_run = Some(wall);
    assert!(again.due(again.started + START_DELAY, wall + 3_600).is_empty());
    assert!(!again.due(again.started + START_DELAY, wall + 86_400).is_empty());
}

// spec: USE-007, USE-024
#[test]
fn a_clear_runs_in_the_background_once_and_is_recorded_across_restarts() {
    let (p, d) = places_with_caches("record");
    let mut u = DataUsage::new(p.clone());
    assert!(u.start(CacheId::SOCIAL_PICTURES, Kind::Clear, &CacheRetention::default(), None, || {}));
    assert!(!u.start(CacheId::SOCIAL_PICTURES, Kind::Clear, &CacheRetention::default(), None, || {}), "never twice at once");
    assert!(u.running(CacheId::SOCIAL_PICTURES));
    let mut done = vec![];
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        done.extend(u.poll(|| {}));
        if !done.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(done, [Finished { id: CacheId::SOCIAL_PICTURES, kind: Kind::Clear, result: Ok(Freed { bytes: 150, entries: 2 }) }]);
    assert!(finished_text(&done[0]).contains("150 bytes freed"), "{}", finished_text(&done[0]));
    assert!(!u.running(CacheId::SOCIAL_PICTURES));
    let again = DataUsage::new(p.clone());
    let last = &again.record.caches[&CacheId::SOCIAL_PICTURES];
    assert_eq!((last.kind, last.freed), (Kind::Clear, Some(Freed { bytes: 150, entries: 2 })));
    assert!(again.record.text(CacheId::SOCIAL_PICTURES, last.at + 7_200).starts_with("cleared 2 hours ago: 2 entries"), "{}", again.record.text(CacheId::SOCIAL_PICTURES, last.at + 7_200));
    assert_eq!(again.record.text(CacheId::DEBUG_LOG, 0), "never cleaned");
    // a broken record is kept aside and counts as "never"
    fs::write(&p.cleanup_file, b"{ nope").unwrap();
    let broken = DataUsage::new(p.clone());
    assert!(broken.record.caches.is_empty() && broken.record.due(0));
    assert!(broken.problem.is_some());
    assert!(fs::read_dir(&d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("cache-cleanup.json.broken-")));
}

// spec: USE-002, USE-003, USE-004, USE-005
#[test]
fn saved_counts_the_vault_by_kind_its_largest_parts_and_the_data_outside() {
    let (mut p, _d) = places_with_caches("scan");
    let v = p.vault.clone().unwrap();
    write(&v.join("Projects/Plan.excalidraw.md"), &[b'x'; 300]);
    write(&v.join("Projects/pic.PNG"), &[0; 2_000]);
    write(&v.join("paper.pdf"), &[0; 1_000]);
    write(&v.join("data.csv"), b"a,b");
    write(&v.join(".trash/old.md"), b"gone");
    write(&v.join(".git/HEAD"), b"ref");
    write(&v.join(".obsidian/app.json"), b"{}");
    write(&p.mail_root.join("drafts/acct1/x.json"), b"{}");
    write(&p.recovery.join("2026-11-15/Note.md"), b"saved");
    write(&p.mail_root.join(".trash/gone.eml"), b"Subject: gone\r\n\r\n");
    write(&p.calendars.join("Home.ics"), b"BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n");
    write(&p.calendar_trash.join("old.ics"), b"BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n");
    let s = scan::saved(&p);
    let line = |label: &str| s.vault.iter().find(|l| l.label.starts_with(label)).map(|l| (l.files, l.bytes));
    assert_eq!(line("Notes"), Some((1, 4)));
    assert_eq!(line("Drawings"), Some((1, 300)));
    assert_eq!(line("Pictures"), Some((1, 2_000)));
    assert_eq!(line("PDFs"), Some((1, 1_000)));
    assert_eq!(line("Other attachments"), Some((1, 3)));
    assert_eq!(line(".shale/"), Some((1, 2)));
    assert_eq!((line(".trash/"), line(".git/"), line("Other hidden")), (Some((1, 4)), Some((1, 3)), Some((1, 2))));
    assert_eq!(s.largest_files[0], (PathBuf::from("Projects/pic.PNG"), 2_000));
    assert_eq!(s.largest_folders[0], (PathBuf::from("Projects"), 2_300));
    let out = |label: &str| s.outside.iter().find(|l| l.label == label).map(|l| l.files);
    assert_eq!((out("Mail of acct1"), out("Mail drafts"), out("Recovered notes"), out("Mail outbox")), (Some(1), Some(1), Some(1), Some(0)));
    assert_eq!((out("Mail trash"), out("Local calendars"), out("Calendar trash")), (Some(1), Some(1), Some(1)), "the mail trash, the local calendars and the calendar trash are listed too");
    assert!(s.outside.iter().all(|l| l.problem.is_none()), "a folder that is not there yet is no problem");
    p.vault = None;
    assert!(scan::saved(&p).vault.is_empty());
    // the count runs in the background and arrives later
    let mut u = DataUsage::new(p);
    u.refresh(|| {});
    assert!(u.saved.is_none() && u.any_running());
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        u.poll(|| {});
        if u.saved.is_some() && u.stats.len() == CacheId::all().len() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(u.saved.as_ref().is_some_and(|s| s.is_ok()));
    assert_eq!(u.stats[&CacheId::SOCIAL_PICTURES], Ok(CacheStats { bytes: 150, entries: 2, oldest: u.stats[&CacheId::SOCIAL_PICTURES].as_ref().unwrap().oldest, due: 0 }));
    assert!(u.total().unwrap() >= 150 + 20 + 20 + 30);
}

// spec: USE-003
#[test]
fn use_003_only_the_ten_largest_files_and_the_ten_largest_folders_are_listed_largest_first() {
    let (p, _d) = places_with_caches("largest-ten");
    let v = p.vault.clone().unwrap();
    for i in 1..=12usize {
        write(&v.join(format!("dir{i:02}/file.md")), &vec![b'x'; i * 100]);
    }
    let s = scan::saved(&p);
    assert_eq!((s.largest_files.len(), s.largest_folders.len()), (10, 10));
    assert_eq!(s.largest_files[0], (PathBuf::from("dir12/file.md"), 1_200));
    assert_eq!(s.largest_folders[0], (PathBuf::from("dir12"), 1_200));
    for list in [&s.largest_files, &s.largest_folders] {
        assert!(list.windows(2).all(|w| w[0].1 >= w[1].1), "largest first: {list:?}");
    }
    assert!(!s.largest_files.iter().any(|f| f.0 == Path::new("dir01/file.md") || f.0 == Path::new("dir02/file.md")), "the two smallest are left out");
}

#[test]
fn sizes_and_ages_read_well() {
    assert_eq!(human_bytes(0), "0 bytes");
    assert_eq!(human_bytes(1536), "1.5 KB");
    assert_eq!(human_bytes(5 * 1024 * 1024 * 1024), "5.0 GB");
    assert_eq!(human_age(10), "just now");
    assert_eq!(human_age(3_600), "1 hour");
    assert_eq!(human_age(3 * 86_400), "3 days");
}

// spec: DEV-031
#[test]
fn dataflow_data_usage_scan() {
    let (p, _d) = places_with_caches("dataflow-scan");
    write(&p.vault.clone().unwrap().join("Projects/Plan.md"), b"# plan");
    write(&p.recovery.join("2026-11-15/Note.md"), b"saved");
    let flow = crate::dataflow::record(|| {
        assert!(!scan::saved(&p).vault.is_empty());
    });
    crate::dataflow::verify(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/data-usage.md"), "data_usage_scan", &crate::dataflow::render_mermaid(&flow));
}

// spec: DEV-031
#[test]
fn dataflow_data_usage_stats() {
    let (p, _d) = places_with_caches("dataflow-stats");
    let flow = crate::dataflow::record(|| {
        let all = measure_all(&p);
        assert_eq!(all.len(), CacheId::all().len());
        assert_eq!(all.iter().find(|(id, _)| *id == CacheId::SOCIAL_PICTURES).unwrap().1.as_ref().unwrap().entries, 2);
    });
    crate::dataflow::verify(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/data-usage.md"), "data_usage_stats", &crate::dataflow::render_mermaid(&flow));
}

// spec: DEV-031
#[test]
fn dataflow_data_usage_clear() {
    let (p, _d) = places_with_caches("dataflow-clear");
    let flow = crate::dataflow::record(|| {
        assert_eq!(clear(CacheId::SOCIAL_PICTURES, &p, None).map(|f| f.entries), Ok(2));
    });
    crate::dataflow::verify(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/data-usage.md"), "data_usage_clear", &crate::dataflow::render_mermaid(&flow));
}

// spec: DEV-031
#[test]
fn dataflow_data_usage_prune() {
    let (p, _d) = places_with_caches("dataflow-prune");
    let r = CacheRetention { picture_days: Some(30), ..CacheRetention::default() };
    age(&p.pictures.join("0123456789abcdef.png"), 90);
    let now = crate::time::now();
    let flow = crate::dataflow::record(|| {
        assert_eq!(prune(CacheId::SOCIAL_PICTURES, &p, &r, now).map(|f| f.entries), Ok(1));
    });
    crate::dataflow::verify(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/data-usage.md"), "data_usage_prune", &crate::dataflow::render_mermaid(&flow));
}

// spec: USE-025
#[test]
fn saved_lists_the_file_history_of_a_vault_without_git_and_not_of_one_with_git() {
    let (p, _d) = places_with_caches("history-line");
    let v = p.vault.clone().unwrap();
    let line = |p: &Places| scan::saved(p).outside.into_iter().find(|l| l.label == "File history of this vault");
    // no history yet: an empty line
    let empty = line(&p).expect("a line for a vault without .git");
    assert_eq!((empty.files, empty.bytes, empty.problem), (0, 0, None));
    // a history: the git directory of the vault's ID, counted
    let id = "0123456789abcdef0123456789abcdef";
    write(&v.join(".shale/history-id"), format!("{id}\n").as_bytes());
    write(&p.history.join(id).join("objects/aa/bb"), &[0; 700]);
    write(&p.history.join(id).join("HEAD"), b"ref: refs/heads/main\n");
    write(&p.history.join("fedcba9876543210fedcba9876543210/HEAD"), b"another vault's history");
    let l = line(&p).unwrap();
    assert_eq!((l.files, l.bytes), (2, 700 + 21));
    assert_eq!(l.path.as_deref(), Some(p.history.join(id).as_path()));
    // a vault with .git: its history is in .git, which the vault's own list counts (USE-002)
    write(&v.join(".git/HEAD"), b"ref");
    crate::git::known::trust(&v).unwrap();
    assert!(line(&p).is_none());
}

// spec: USE-026, MEDIA-022
#[test]
fn saved_counts_the_outside_media_the_vault_links_each_file_once_and_the_missing_apart() {
    let (mut p, d) = places_with_caches("linked-line");
    assert_eq!(scan::saved(&p).linked, None, "no outside links, no line");
    let videos = d.join("Videos");
    write(&videos.join("2024/a.mp4"), &[0; 3_000]);
    write(&videos.join("b.png"), &[0; 500]);
    let by_address = crate::media::testdata::file_address(&videos.join("2024/a.mp4"));
    p.linked = crate::media::linked::Links {
        links: [("A.md", "@Videos/2024/a.mp4"), ("B.md", "@Videos/2024/a.mp4"), ("B.md", by_address.as_str()), ("B.md", "@Videos/b.png"), ("B.md", "@Videos/gone.mp3"), ("B.md", "@Nowhere/x.png")]
            .iter()
            .map(|(n, t)| (PathBuf::from(n), t.to_string()))
            .collect(),
        libraries: vec![crate::media::outside::Library { name: "Videos".into(), path: videos }],
    };
    let line = scan::saved(&p).linked.expect("a line");
    assert_eq!(line.label, scan::LINKED_LABEL);
    assert_eq!((line.files, line.bytes), (2, 3_500), "a.mp4 once however it is linked, and b.png");
    assert_eq!(line.problem.as_deref(), Some("2 not found or not set up on this device"));
    assert!(scan::saved(&p).vault.iter().all(|l| l.bytes < 3_000), "the outside files are not counted as the vault's");
    // all of them there: no problem line
    p.linked.links.retain(|(_, t)| !t.contains("gone") && !t.contains("Nowhere"));
    assert_eq!(scan::saved(&p).linked.unwrap().problem, None);
}

/// Poll until every job of `u` has ended.
fn finish(u: &mut DataUsage) {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        u.poll(|| {});
        if !u.any_running() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the jobs of the data usage did not end");
}

// spec: USE-007, JOB-023
#[test]
fn a_clear_and_a_prune_are_tasks_with_a_text_each_and_a_prune_waits_to_be_listed() {
    let (p, _d) = places_with_caches("tasks");
    let busy = crate::busy::Busy::default();
    let mut u = DataUsage::new(p);
    u.busy = busy.clone();
    let retention = CacheRetention::default();
    assert!(u.start(CacheId::SOCIAL_PICTURES, Kind::Clear, &retention, None, || {}));
    assert!(u.start(CacheId::POST_INDEX, Kind::Prune, &retention, None, || {}), "another cache goes next to it");
    assert!(!u.start(CacheId::SOCIAL_PICTURES, Kind::Prune, &retention, None, || {}), "the same cache never twice, and a refused start leaves no task");
    let clear = busy.info(&CacheId::SOCIAL_PICTURES.key()).expect("a clear is a task");
    let prune = busy.info(&CacheId::POST_INDEX.key()).expect("a prune is a task");
    assert_eq!((clear.label.as_str(), clear.cancellable), ("Clearing the social pictures…", false));
    assert_eq!((prune.label.as_str(), prune.cancellable), ("Cleaning up the social post index…", false));
    // the clock is given: a clear is the person's own action and is listed at once, the cleanup that runs on its own after two seconds
    let at = clear.started.max(prune.started);
    assert_eq!(busy.list_at(at).iter().map(|t| t.label.as_str()).collect::<Vec<_>>(), ["Clearing the social pictures…"]);
    assert_eq!(busy.list_at(at + LISTED_AFTER).len(), 2);
    assert_eq!(CacheId::MAIL_INDEX.working_text(Kind::Clear), "Rebuilding the mail index…");
    finish(&mut u);
    assert!(busy.list_at(at + Duration::from_secs(60)).is_empty() && !busy.is_running(&CacheId::SOCIAL_PICTURES.key()), "the tasks end with their jobs");
    assert!(u.start(CacheId::SOCIAL_PICTURES, Kind::Clear, &retention, None, || {}), "free again");
    finish(&mut u);
}

// spec: USE-005, JOB-023
#[test]
fn counting_is_two_tasks_listed_after_two_seconds_and_a_new_count_replaces_the_old_one() {
    let (p, _d) = places_with_caches("count-tasks");
    let busy = crate::busy::Busy::default();
    let mut u = DataUsage::new(p);
    u.busy = busy.clone();
    u.refresh(|| {});
    u.refresh(|| {});
    let tasks = |at: Instant| busy.list_at(at).iter().map(|t| t.label.clone()).collect::<Vec<_>>();
    let now = Instant::now();
    assert!(tasks(now).is_empty(), "a count that has just begun is not listed");
    assert_eq!(tasks(now + LISTED_AFTER), ["Counting what Shale keeps on this computer…", "Measuring the caches…"], "one count of each kind, the second refresh took the place of the first");
    finish(&mut u);
    assert!(tasks(now + Duration::from_secs(60)).is_empty());
}

// spec: USE-027
#[test]
fn usage_027_the_pictures_from_the_web_are_a_cache_of_their_own_with_their_own_retention() {
    let (p, _d) = places_with_caches("web");
    assert_ne!(p.web_pictures, p.pictures, "a folder of its own");
    write(&p.web_pictures.join("00000000000000aa.png"), &[1; 70]);
    write(&p.web_pictures.join("00000000000000bb.jpg"), &[1; 30]);
    write(&p.web_pictures.join("notes.txt"), b"not of the cache");
    assert!(CacheId::all().contains(&CacheId::WEB_PICTURES) && CacheId::WEB_PICTURES.name() == "Pictures from the web");
    assert_eq!(stats(CacheId::WEB_PICTURES, &p).map(|s| (s.bytes, s.entries)), Ok((100, 2)), "only its own files");
    assert_eq!(stats(CacheId::SOCIAL_PICTURES, &p).map(|s| s.entries), Ok(2), "the pictures of the feed are not counted with them");
    assert_eq!(CacheRetention::default().web_picture_days, Some(30));
    assert_eq!(CacheRetention::default().web_picture_mb, Some(200));
    // a prune follows its own settings: 40 days old goes, and the size limit takes the oldest
    let now = crate::time::now();
    age(&p.web_pictures.join("00000000000000aa.png"), 40);
    assert_eq!(prune(CacheId::WEB_PICTURES, &p, &CacheRetention::default(), now), Ok(Freed { bytes: 70, entries: 1 }));
    let tiny = CacheRetention { web_picture_mb: Some(0), ..Default::default() };
    assert_eq!(prune(CacheId::WEB_PICTURES, &p, &tiny, now).map(|f| f.entries), Ok(1));
    write(&p.web_pictures.join("00000000000000cc.png"), &[1; 10]);
    assert_eq!(clear(CacheId::WEB_PICTURES, &p, None), Ok(Freed { bytes: 10, entries: 1 }));
    assert!(p.web_pictures.join("notes.txt").exists(), "a file that is not the cache's own stays");
    assert_eq!(stats(CacheId::SOCIAL_PICTURES, &p).map(|s| s.entries), Ok(2), "the feed's pictures stay");
    // the row has its two settings
    assert_eq!(super::dialog::fields(CacheId::WEB_PICTURES).len(), 2);
}

// spec: USE-028
#[test]
fn usage_028_the_typst_templates_are_a_cache_of_folders_that_asks_before_it_is_cleared_and_has_no_retention() {
    let d = temp("typst-packages");
    let p = Places::in_folder(&d);
    assert!(CacheId::all().contains(&CacheId::TYPST_PACKAGES) && CacheId::TYPST_PACKAGES.name() == "Typst templates");
    assert_eq!(stats(CacheId::TYPST_PACKAGES, &p).map(|s| (s.bytes, s.entries)), Ok((0, 0)), "nothing installed");
    assert_eq!(clear(CacheId::TYPST_PACKAGES, &p, None), Ok(Freed::default()), "nothing to clear");
    for (path, n) in [("preview/a/1.0.0/typst.toml", 10), ("preview/a/1.0.0/src/lib.typ", 20), ("preview/b/2.0.0/typst.toml", 5)] {
        let file = p.typst_packages.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, vec![b'x'; n]).unwrap();
    }
    assert_eq!(stats(CacheId::TYPST_PACKAGES, &p).map(|s| (s.bytes, s.entries)), Ok((35, 3)), "every file of every depth");
    assert!(p.location(CacheId::TYPST_PACKAGES).ends_with("typst-packages"));
    // downloaded on request: no retention, no scheduled prune, and a clear asks first
    assert!(CacheId::TYPST_PACKAGES.kept_current() && dialog::fields(CacheId::TYPST_PACKAGES).is_empty());
    assert_eq!(prune(CacheId::TYPST_PACKAGES, &p, &CacheRetention::default(), 0), Ok(Freed::default()));
    assert!(stats(CacheId::TYPST_PACKAGES, &p).unwrap().bytes == 35, "a prune keeps it");
    assert!(CacheId::TYPST_PACKAGES.confirm_text().is_some_and(|t| t.contains("Install")));
    assert_eq!(clear(CacheId::TYPST_PACKAGES, &p, None), Ok(Freed { bytes: 35, entries: 3 }));
    assert!(!p.typst_packages.exists());
}

// spec: USE-035
#[test]
fn usage_035_the_mermaid_fonts_are_a_cache_of_the_font_copies_that_is_made_again_and_has_no_retention() {
    let d = temp("mermaid-fonts");
    let p = Places::in_folder(&d);
    assert!(CacheId::all().contains(&CacheId::MERMAID_FONTS) && CacheId::MERMAID_FONTS.name() == "Mermaid fonts");
    assert_eq!(stats(CacheId::MERMAID_FONTS, &p).map(|s| (s.bytes, s.entries)), Ok((0, 0)), "nothing measured yet");
    for (name, n) in [("a.font", 100), ("a.meta", 1), ("b.font", 200), ("b.meta", 1)] {
        let file = crate::mermaid::fonts::font_cache(&p.mermaid).join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, vec![b'x'; n]).unwrap();
    }
    assert_eq!(stats(CacheId::MERMAID_FONTS, &p).map(|s| (s.bytes, s.entries)), Ok((302, 4)));
    assert_eq!(p.location(CacheId::MERMAID_FONTS), crate::mermaid::fonts::font_cache(&p.mermaid).display().to_string());
    assert!(CacheId::MERMAID_FONTS.kept_current() && dialog::fields(CacheId::MERMAID_FONTS).is_empty(), "no retention setting");
    assert_eq!(prune(CacheId::MERMAID_FONTS, &p, &CacheRetention::default(), 0), Ok(Freed::default()), "the scheduled cleanup keeps it");
    assert!(CacheId::MERMAID_FONTS.confirm_text().is_some_and(|t| t.contains("made again")));
    assert_eq!(clear(CacheId::MERMAID_FONTS, &p, None), Ok(Freed { bytes: 302, entries: 4 }));
    assert_eq!(stats(CacheId::MERMAID_FONTS, &p).map(|s| s.entries), Ok(0));
}

// spec: CHAT-427, CHAT-424
#[test]
fn chat_427_the_chat_archive_is_its_notes_and_the_media_files_they_link_each_counted_once() {
    let d = temp("chat-archive-line");
    let vault = d.join("vault");
    let note = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x.org\"\n---\n\n**Ada** · 2027-01-05 10:00 ^m-1\n![[z_media/2027/01/b.png|300]]\n[[z_media/2027/01/a.pdf]]\n[[z_media/2027/01/a.pdf#page=2|again]]\n[[z_media/2027/01/gone.pdf]]\n[[Other note]]\n";
    let thread = "---\ntype: chat-thread\naccount: \"@ada:x.org\"\n---\nbody [[z_media/2027/01/a.pdf]]\n";
    write(&vault.join("Chat/ada/Room/2027-01.md"), note.as_bytes());
    write(&vault.join("Chat/ada/Room/thread.md"), thread.as_bytes());
    // a day of the layout with headings (CHAT-432) links its files the same way
    let day = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x.org\"\ndate: 2027-01-06\n---\n\n# Room\n\n#### 10:00 · Ada\n\n*@ada:x.org*\n\n![[z_media/2027/01/b.png|300]]\n\n^m-0000000000000002\n";
    write(&vault.join("Chat/ada/Room/2027-01/Room 2027-01-06.md"), day.as_bytes());
    write(&vault.join("z_media/2027/01/a.pdf"), &[1; 1000]);
    write(&vault.join("z_media/2027/01/b.png"), &[2; 200]);
    // not the archive's: a note of another type that links a file, a file nobody links, a note with the type deep in its text
    write(&vault.join("Plain.md"), b"---\ntype: note\n---\n[[z_media/other.pdf]]\n");
    write(&vault.join("z_media/other.pdf"), &[3; 5000]);
    write(&vault.join("Late.md"), format!("{}\ntype: chat-archive\n", "x".repeat(700)).as_bytes());
    let mut p = Places::in_folder(&d);
    p.vault = Some(vault);
    let saved = scan::saved(&p);
    let line = saved.chat_archive.expect("the vault has archive notes");
    assert_eq!(line.label, scan::CHAT_ARCHIVE_LABEL);
    assert_eq!((line.files, line.bytes), (5, (note.len() + thread.len() + day.len()) as u64 + 1000 + 200), "three notes and the two files that exist, a file linked twice once: {line:?}");
    // the vault's lines count the same files as ever
    let notes = saved.vault.iter().find(|l| l.label == "Notes").unwrap();
    assert_eq!(notes.files, 5, "the archive line is part of them, not another count");
    // a vault without such a note has no line
    let mut other = Places::in_folder(&d.join("elsewhere"));
    let empty = d.join("empty-vault");
    write(&empty.join("A.md"), b"# a");
    other.vault = Some(empty);
    assert_eq!(scan::saved(&other).chat_archive, None);
}

// spec: VAULT-053, CHAT-424
#[test]
fn vault_053_the_media_files_are_those_of_the_chosen_folder_and_of_the_old_default() {
    let d = temp("media-folder-usage");
    let vault = d.join("vault");
    write(&vault.join(".shale/settings.json"), br#"{"media": {"folder": "Pics", "dated": false}}"#);
    let note = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x.org\"\n---\n\n![[Pics/a.png]]\n![[z_media/2027/01/old.png]]\n![[Elsewhere/b.png]]\n";
    write(&vault.join("Chat/Room.md"), note.as_bytes());
    write(&vault.join("Pics/a.png"), &[1; 100]);
    write(&vault.join("z_media/2027/01/old.png"), &[2; 10]);
    write(&vault.join("Elsewhere/b.png"), &[3; 1000]);
    let mut p = Places::in_folder(&d);
    p.vault = Some(vault);
    let line = scan::saved(&p).chat_archive.expect("an archive note");
    assert_eq!((line.files, line.bytes), (3, note.len() as u64 + 110), "the note and the two files of media folders, not the one elsewhere: {line:?}");
}

// spec: ADDON-019, VAULT-053, CHAT-424
#[test]
fn addon_019_the_chat_archive_line_counts_the_files_of_the_data_folder_next_to_those_of_a_chosen_media_folder() {
    let d = temp("chat-archive-data-line");
    let vault = d.join("vault");
    write(&vault.join(".shale/settings.json"), br#"{"media": {"folder": "Pics", "dated": false}}"#);
    let note = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x.org\"\n---\n\n![[Pics/a.png]]\n![[addons/Chat/data/2027/01/Room 2027-01-05 files/b.png]]\n![[addons/Chat/other/c.png]]\n";
    write(&vault.join("addons/Chat/a/Room/2027/01/Room 2027-01-05.md"), note.as_bytes());
    write(&vault.join("Pics/a.png"), &[1; 100]);
    write(&vault.join("addons/Chat/data/2027/01/Room 2027-01-05 files/b.png"), &[2; 20]);
    write(&vault.join("addons/Chat/other/c.png"), &[3; 1000]);
    let mut p = Places::in_folder(&d);
    p.vault = Some(vault);
    p.addons = vec!["addons/Chat".into()];
    let line = scan::saved(&p).chat_archive.expect("an archive note");
    assert_eq!((line.files, line.bytes), (3, note.len() as u64 + 120), "the note, the file of the media folder and the one of the data folder, not the one beside them: {line:?}");
}

// spec: ZAM-085
#[test]
fn zam_085_the_zammad_tickets_are_their_notes_and_the_files_of_their_attachment_folders_counted_once() {
    let d = temp("zammad-line");
    let vault = d.join("vault");
    let one = "---\ntype: zammad-ticket\nzammad-id: 1\nnumber: \"20260001\"\ntitle: A\n---\n\n# A\n";
    let two = "---\ntype: zammad-ticket\nnumber: \"20260002\"\n---\n";
    write(&vault.join("Zammad-Tickets/2026/11/20260001 A.md"), one.as_bytes());
    write(&vault.join("Zammad-Tickets/2026/11/20260002 B.md"), two.as_bytes());
    write(&vault.join("Zammad-Tickets/data/2026/11/20260001 files/1-2-log.txt"), &[1; 300]);
    write(&vault.join("Zammad-Tickets/data/2026/11/20260001 files/1-3-pic.png"), &[2; 700]);
    // not theirs: a note of another type, a folder of another ticket number, a file nobody's
    write(&vault.join("Plain.md"), b"---\ntype: note\nnumber: \"20260001\"\n---\n");
    write(&vault.join("Zammad-Tickets/data/2026/11/20260003 files/x.txt"), &[3; 5000]);
    // a note that the person moved, with its folder of files next to it
    let three = "---\ntype: zammad-ticket\nnumber: \"20260004\"\n---\n";
    write(&vault.join("Mine/20260004 C.md"), three.as_bytes());
    write(&vault.join("Mine/20260004 files/1-1-a.txt"), &[4; 40]);
    let mut p = Places::in_folder(&d);
    p.vault = Some(vault);
    let saved = scan::saved(&p);
    let line = saved.zammad.expect("the vault has ticket notes");
    assert_eq!(line.label, scan::ZAMMAD_LABEL);
    assert_eq!((line.files, line.bytes), (6, (one.len() + two.len() + three.len()) as u64 + 300 + 700 + 40), "three notes and the files of their folders: {line:?}");
    assert_eq!(saved.vault.iter().find(|l| l.label == "Notes").unwrap().files, 4, "part of the vault's own lines, not another count");
    // a vault without such a note has no line
    let mut other = Places::in_folder(&d.join("elsewhere"));
    let empty = d.join("empty-vault");
    write(&empty.join("A.md"), b"# a");
    other.vault = Some(empty);
    assert_eq!(scan::saved(&other).zammad, None);
}

// spec: USE-033, SOC-081
#[test]
fn use_033_the_saved_social_posts_are_their_notes_and_the_files_they_link_counted_once() {
    let d = temp("social-line");
    let vault = d.join("vault");
    let one = "---\ntype: social-post\nsource: social\nnetwork: mastodon\n---\n\n![[z_media/2026/11/a.png]]\n";
    let two = "---\ntype: social-post\nsource: social\n---\n\n![[z_media/2026/11/a.png]] and ![[z_media/2026/11/b.png]]\n";
    write(&vault.join("Social/2026/11/One.md"), one.as_bytes());
    // a note that the person moved
    write(&vault.join("Mine/Two.md"), two.as_bytes());
    write(&vault.join("z_media/2026/11/a.png"), &[1; 300]);
    write(&vault.join("z_media/2026/11/b.png"), &[2; 50]);
    // not theirs: a note of another type that links a picture, and a picture nobody links
    write(&vault.join("Plain.md"), b"---\ntype: note\n---\n![[z_media/2026/11/c.png]]\n");
    write(&vault.join("z_media/2026/11/c.png"), &[3; 5000]);
    let mut p = Places::in_folder(&d);
    p.vault = Some(vault);
    let saved = scan::saved(&p);
    let line = saved.social.expect("the vault has saved posts");
    assert_eq!(line.label, scan::SOCIAL_LABEL);
    assert_eq!((line.files, line.bytes), (4, (one.len() + two.len()) as u64 + 300 + 50), "two notes and the two files they link, the shared one once: {line:?}");
    assert_eq!(saved.vault.iter().find(|l| l.label == "Notes").unwrap().files, 3, "part of the vault's own lines, not another count");
    // a vault without such a note has no line
    let mut other = Places::in_folder(&d.join("elsewhere"));
    let empty = d.join("empty-vault");
    write(&empty.join("A.md"), b"# a");
    other.vault = Some(empty);
    assert_eq!(scan::saved(&other).social, None);
}

// spec: USE-034, CLIP-089
#[test]
fn use_034_the_web_clips_are_their_notes_and_the_files_they_link_counted_once() {
    let d = temp("clips-line");
    let vault = d.join("vault");
    let one = "---\ntype: web-clip\nurl: \"https://example.test/a\"\n---\n\n![[z_media/2026/11/a.png]]\n";
    let two = "---\ntype: web-clip\n---\n\n![[z_media/2026/11/a.png|40x20]] ![[z_media/2026/11/b.png]]\n";
    write(&vault.join("webclipper/2026/11/One.md"), one.as_bytes());
    // a clip that the person moved
    write(&vault.join("Mine/Two.md"), two.as_bytes());
    write(&vault.join("z_media/2026/11/a.png"), &[1; 300]);
    write(&vault.join("z_media/2026/11/b.png"), &[2; 50]);
    // not theirs: a social post that links a picture, a note of no type, and a picture nobody links
    write(&vault.join("Post.md"), b"---\ntype: social-post\n---\n![[z_media/2026/11/c.png]]\n");
    write(&vault.join("Plain.md"), b"# plain\n");
    write(&vault.join("z_media/2026/11/c.png"), &[3; 5000]);
    let mut p = Places::in_folder(&d);
    p.vault = Some(vault);
    let saved = scan::saved(&p);
    let line = saved.clips.expect("the vault has web clips");
    assert_eq!(line.label, scan::CLIPS_LABEL);
    assert_eq!((line.files, line.bytes), (4, (one.len() + two.len()) as u64 + 300 + 50), "two notes and the two files they link, the shared one once: {line:?}");
    assert_eq!(saved.social.map(|l| l.files), Some(2), "a post and its picture are not a clip");
    // a vault without such a note has no line
    let mut other = Places::in_folder(&d.join("elsewhere"));
    let empty = d.join("empty-vault");
    write(&empty.join("A.md"), b"# a");
    other.vault = Some(empty);
    assert_eq!(scan::saved(&other).clips, None);
    // the clipper has no cache row (CLIP-089)
    let source = crate::data_usage::sources::SOURCES.iter().find(|s| s.name == "Web clipper").unwrap();
    assert!(matches!(source.caches, crate::data_usage::sources::Point::NotApplicable(_)) && source.gaps().is_empty());
}

// spec: CHAT-427, CHAT-426
#[test]
fn chat_427_the_stores_of_the_matrix_accounts_are_lines_outside_the_vault_and_a_clear_is_one_task_per_account() {
    let d = temp("matrix-stores");
    let p = Places::in_folder(&d);
    let accounts = serde_json::json!({"accounts": [{"id": "a1", "user_id": "@ada:x.org"}, {"id": "b2", "user_id": "@ben:x.org"}]});
    write(&p.matrix_root.join("accounts.json"), accounts.to_string().as_bytes());
    write(&p.matrix_root.join("a1/matrix-sdk-state.sqlite3"), &[0; 400]);
    write(&p.matrix_root.join("a1/matrix-sdk-media.sqlite3"), &[0; 600]);
    let saved = scan::saved(&p);
    let line = |label: &str| saved.outside.iter().find(|l| l.label == label).map(|l| (l.files, l.bytes));
    assert_eq!(line("Matrix store of @ada:x.org"), Some((2, 1000)));
    assert_eq!(line("Matrix store of @ben:x.org"), Some((0, 0)), "an account whose store is not there yet");
    assert_eq!(saved.matrix.iter().map(|m| (m.account.as_str(), m.media_bytes)).collect::<Vec<_>>(), [("a1", 600), ("b2", 0)]);
    // a damaged list of accounts is told on a line of its own
    write(&p.matrix_root.join("accounts.json"), b"{ not json");
    let broken = scan::saved(&p);
    assert!(broken.matrix.is_empty() && broken.outside.iter().any(|l| l.label == "Matrix accounts" && l.problem.as_deref().is_some_and(|t| t.contains("damaged"))), "{:?}", broken.outside);
    // emptying the media cache is one task per account, listed until the client answers
    let mut u = DataUsage::new(p);
    u.saved = Some(Ok(saved));
    let busy = crate::busy::Busy::default();
    u.busy = busy.clone();
    assert!(u.matrix_clear_start("a1"));
    assert!(!u.matrix_clear_start("a1"), "not twice");
    assert!(u.matrix_clear_start("b2"), "another account is its own task");
    assert!(busy.info(&DataUsage::matrix_key("a1")).is_some());
    let said = u.matrix_cleared("a1", Ok(3 * 1024 * 1024), || {});
    assert_eq!(said, "Matrix media cache of @ada:x.org cleared: 3.0 MB freed.");
    assert!(busy.info(&DataUsage::matrix_key("a1")).is_none() && busy.info(&DataUsage::matrix_key("b2")).is_some());
    assert!(u.saved.is_none(), "the numbers are counted again");
    assert_eq!(u.matrix_cleared("b2", Err("the store is locked".into()), || {}), "Matrix media cache of b2: could not clear it: the store is locked", "an account the count does not know is named by its id");
}

/// A cache that holds nothing, which an add-on of the tests reports with a retention.
struct Held;

impl super::caches::AddonCache for Held {
    fn stats(&self) -> Result<CacheStats, String> {
        Ok(CacheStats { bytes: 10, ..CacheStats::default() })
    }
    fn clear(&self) -> Result<Freed, String> {
        Ok(Freed::default())
    }
}

static HELD: Held = Held;

fn wait_poll(u: &mut DataUsage) -> Vec<Finished> {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        let done = u.poll(|| {});
        if !done.is_empty() {
            return done;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Vec::new()
}

// spec: USE-029, EXT-102
#[test]
fn usage_029_the_cache_of_an_add_on_with_a_retention_has_its_table_in_the_settings_and_clear_runs_the_retention_of_its_accounts() {
    use super::caches::{addon_cache, register_live};
    let key = crate::registry::Key::new("usagezam", "tickets").unwrap();
    let id = register_live(addon_cache(key.clone(), "Usagezam: tickets", &HELD, true)).unwrap();
    assert!(id.has_retention() && !id.kept_current() && id.clear_is_prune() && id.confirm_text().is_some());
    assert_eq!(id.retention_key(), Some("usagezam/tickets"));
    assert!(CacheId::all().iter().filter(|c| !c.kept_current()).any(|c| *c == id), "the scheduled cleanup prunes it");
    assert!(!CacheId::MAIL_INDEX.has_retention() && CacheId::MAIL_INDEX.retention_key().is_none());
    // the fields of a cache with a retention are its table, not the closed list of the built-in ones
    assert!(dialog::fields(id).is_empty());
    // the settings: range and the defaults (a table that is not installed is kept as it is, EXT-050)
    let mut r = CacheRetention::default();
    r.addons.insert("usagezam/tickets".into(), crate::config::AddonRetention { months: Some(9999), fetch_months: Some(0), ..Default::default() });
    r.addons.insert("gone/other".into(), crate::config::AddonRetention { months: Some(0), ..Default::default() });
    dialog::sanitize(&mut r);
    assert_eq!((r.addons["usagezam/tickets"].months, r.addons["usagezam/tickets"].fetch_months), (Some(120), Some(1)));
    assert_eq!(r.addons["gone/other"].months, Some(1));
    // a Clear is the retention of every account: the job is listed until the last one answered, and what they retired adds up
    let d = temp("usage-retention");
    let mut u = DataUsage::new(Places::in_folder(&d));
    assert!(!u.start_external(id, Kind::Clear, 0), "no account, no job");
    assert!(u.start_external(id, Kind::Clear, 3));
    assert!(u.running(id) && !u.start_external(id, Kind::Prune, 1), "one at a time");
    u.external_answer(id, Ok(2));
    u.external_answer(id, Err("a sync of this account is running".into()));
    assert!(u.poll(|| {}).is_empty(), "the last account has not answered");
    u.external_answer(id, Ok(1));
    let done = wait_poll(&mut u);
    assert_eq!(done, [Finished { id, kind: Kind::Clear, result: Ok(Freed { bytes: 0, entries: 3 }) }], "the notes of the accounts that ran count");
    assert!(!u.running(id));
    // a run that retired nothing and failed says why
    assert!(u.start_external(id, Kind::Prune, 2));
    u.external_answer(id, Err("the add-on is not running".into()));
    u.external_answer(id, Err("another reason".into()));
    let failed = wait_poll(&mut u);
    assert_eq!(failed[0].result, Err("the add-on is not running".to_string()));
    assert_eq!(finished_text(&failed[0]), "Usagezam: tickets: the cleanup failed: the add-on is not running");
    assert_eq!(finished_text(&done[0]), "Usagezam: tickets: the retention handled 3 items (0 bytes).");
    assert_eq!(finished_text(&Finished { id, kind: Kind::Clear, result: Err("x".into()) }), "Usagezam: tickets: the retention failed: x");
}

// spec: USE-030
#[test]
fn usage_030_the_zammad_state_is_no_row_of_the_data_usage_and_the_add_on_counts_it_in_its_own_cache() {
    // no built-in cache or line is the sync state of Zammad any more: the add-on reports its own cache, with its files counted in it
    assert!(CacheId::all().iter().all(|id| !id.registry_key().name().starts_with("zammad")), "{:?}", CacheId::all());
    let d = temp("zammad-state-gone");
    let p = Places::in_folder(&d);
    write(&crate::extension::launch::work_dir(&d, "zammad").join("Work-aaaaaaaa-0123456789.retired.json"), &[2; 20]);
    assert!(scan::outside(&p).iter().all(|l| !l.label.contains("Zammad")), "no line of the retired tickets in Saved outside the vault");
    // the retention of that cache is never a clear of the files: Clear is the prune (USE-029)
    assert!(crate::data_usage::caches::addon_cache(crate::registry::Key::new("zammad", "tickets").unwrap(), "Zammad: tickets", &HELD, true).clear_is_prune);
}

// spec: USE-029, ZAM-049
#[test]
fn usage_029_the_age_limit_of_the_fetch_is_the_narrower_of_the_window_and_a_confirmed_retention() {
    use crate::config::AddonRetention;
    assert_eq!(AddonRetention::default().horizon(), None);
    assert_eq!(AddonRetention { fetch_months: Some(6), ..Default::default() }.horizon(), Some(6));
    assert_eq!(AddonRetention { months: Some(3), ..Default::default() }.horizon(), None, "unconfirmed: no effect");
    assert_eq!(AddonRetention { months: Some(3), confirmed: true, fetch_months: Some(6), ..Default::default() }.horizon(), Some(3));
}

// spec: ZAM-085, ADDON-019
#[test]
fn zam_085_each_addon_is_a_line_by_its_folder_with_its_data_folder_counted_with_its_notes() {
    let d = temp("addon-lines");
    let vault = d.join("vault");
    write(&vault.join("addons/Zammad-Tickets/2026/12/1 A.md"), &[1; 100]);
    write(&vault.join("addons/Zammad-Tickets/data/2026/12/1 files/a.pdf"), &[2; 1000]);
    write(&vault.join("addons/Chat/a/room/2026-12-01.md"), &[3; 50]);
    write(&vault.join("Social/Old.md"), &[4; 7]);
    write(&vault.join("Own.md"), &[5; 9]);
    let mut p = Places::in_folder(&d);
    p.vault = Some(vault);
    // a folder with no file has no line; a folder below another of the list is counted with it only
    p.addons = ["addons/Zammad-Tickets", "addons/Chat", "addons/Clips", "addons/Chat/a", "Social"].map(String::from).to_vec();
    let saved = scan::saved(&p);
    let got: Vec<(&str, u64, u64)> = saved.addons.iter().map(|l| (l.label.as_str(), l.files, l.bytes)).collect();
    let (tickets, chat, social) = (scan::addon_label("addons/Zammad-Tickets"), scan::addon_label("addons/Chat"), scan::addon_label("Social"));
    assert_eq!(got, [(tickets.as_str(), 2, 1100), (chat.as_str(), 1, 50), (social.as_str(), 1, 7)]);
    // the vault's own lines count the same files as ever
    assert_eq!(saved.vault.iter().find(|l| l.label == "Notes").unwrap().files, 4);
    // no folder in the list: no line
    p.addons.clear();
    assert!(scan::saved(&p).addons.is_empty());
}
