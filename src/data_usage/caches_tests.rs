//! The registry of caches (EXT-045): the built-in caches under `shale/` keys in the order of the
//! dialog, the refusals of a registration, and the stored forms that must keep loading.

use super::caches::{builtin, register, CacheDesc};
use super::{CacheId, Freed};
use crate::registry::{Error, Key};

fn extra(addon: &str, name: &str, label: &'static str) -> CacheDesc {
    CacheDesc {
        key: Key::new(addon, name).unwrap(),
        name: label,
        clear_label: "Clear",
        confirm_text: None,
        kept_current: true,
        clear_is_prune: false,
        task: None,
        location: |_| std::path::PathBuf::from("(held by the extension)"),
        stats: |_| Ok(super::CacheStats { bytes: 1_234, entries: 2, oldest: None, due: 0 }),
        clear: |_, _| Ok(Freed { bytes: 1_234, entries: 2 }),
        prune: |_, _, _| Ok(Freed::default()),
        addon: None,
        retention: false,
    }
}

/// A cache of an add-on that holds nothing, for the tests that only look at the descriptor.
struct NoAddon;

impl super::caches::AddonCache for NoAddon {
    fn stats(&self) -> Result<super::CacheStats, String> {
        Ok(super::CacheStats::default())
    }
    fn clear(&self) -> Result<Freed, String> {
        Ok(Freed::default())
    }
}

static NO_ADDON: NoAddon = NoAddon;

// spec: EXT-045
#[test]
fn ext_045_the_caches_are_registered_from_inside_the_binary_under_core_keys_in_the_order_of_the_dialog() {
    let keys: Vec<String> = CacheId::all().iter().map(|c| c.registry_key().to_string()).collect();
    assert_eq!(
        keys,
        [
            "shale/social_pictures",
            "shale/web_pictures",
            "shale/post_index",
            "shale/mail_index",
            "shale/mail_backups",
            "shale/mail_broken",
            "shale/tag_words",
            "shale/undo_histories",
            "shale/debug_log",
            "shale/typst_packages",
            "shale/mermaid_fonts",
            "shale/media_hashes",
            "shale/crash_reports",
            "shale/person_colours",
        ]
    );
    let consts = [
        CacheId::SOCIAL_PICTURES,
        CacheId::WEB_PICTURES,
        CacheId::POST_INDEX,
        CacheId::MAIL_INDEX,
        CacheId::MAIL_BACKUPS,
        CacheId::MAIL_BROKEN,
        CacheId::TAG_WORDS,
        CacheId::UNDO_HISTORIES,
        CacheId::DEBUG_LOG,
        CacheId::TYPST_PACKAGES,
        CacheId::MERMAID_FONTS,
        CacheId::MEDIA_HASHES,
        CacheId::CRASH_REPORTS,
        CacheId::PERSON_COLOURS,
    ];
    assert_eq!(CacheId::all(), consts);
    assert_eq!(CacheId::of_key(&Key::core("mail_index").unwrap()), Some(CacheId::MAIL_INDEX));
    assert_eq!(CacheId::of_key(&Key::new("other", "mail_index").unwrap()), None);
    assert_eq!(format!("{:?}", CacheId::DEBUG_LOG), "CacheId(shale/debug_log)");
    // what the dialog shows of a cache is its entry
    assert_eq!((CacheId::MAIL_INDEX.name(), CacheId::MAIL_INDEX.clear_label()), ("Mail index", "Rebuild"));
    // (the cache of an add-on that reports a retention is a prune: "Clean up now", never kept current, EXT-102)
    let live = super::caches::addon_cache(Key::new("retdesc", "tickets").unwrap(), "Retdesc: tickets", &NO_ADDON, true);
    assert_eq!((live.clear_label, live.clear_is_prune, live.kept_current, live.retention), ("Clean up now", true, false, true));
    assert!(!super::caches::addon_cache(Key::new("retdesc", "plain").unwrap(), "Retdesc: plain", &NO_ADDON, false).retention);
    assert!(CacheId::MAIL_BROKEN.confirm_text().is_some() && CacheId::SOCIAL_PICTURES.confirm_text().is_none());
    assert!(CacheId::TAG_WORDS.kept_current() && !CacheId::DEBUG_LOG.kept_current());
    let places = super::Places::in_folder(std::path::Path::new("somewhere"));
    assert_eq!(places.location(CacheId::DEBUG_LOG), places.debug_log.display().to_string());
    assert_eq!(CacheId::MAIL_INDEX.key(), crate::mail::ui::MAIL_REBUILD);
    assert_ne!(CacheId::SOCIAL_PICTURES.key(), CacheId::WEB_PICTURES.key());
}

// spec: EXT-045, EXT-016
#[test]
fn ext_045_the_cache_of_an_extension_registers_without_a_core_enum_and_a_taken_key_or_name_is_refused() {
    let mut reg = builtin();
    let n = reg.len();
    assert_eq!(register(&mut reg, extra("photo-sync", "thumbs", "Photo thumbnails")), Ok(()));
    assert_eq!(reg.len(), n + 1);
    let (key, desc) = reg.iter().last().unwrap();
    assert_eq!(key.to_string(), "photo-sync/thumbs");
    // it is measured and cleared through its entry, like a built-in one
    let places = super::Places::in_folder(std::path::Path::new("somewhere"));
    assert_eq!((desc.stats)(&places).unwrap().bytes, 1_234);
    assert_eq!((desc.clear)(&places, None).unwrap(), Freed { bytes: 1_234, entries: 2 });
    assert_eq!(register(&mut reg, extra("photo-sync", "thumbs", "Other")), Err(Error::Duplicate(Key::new("photo-sync", "thumbs").unwrap())));
    let name = register(&mut reg, extra("photo-sync", "more", "Photo thumbnails")).unwrap_err().to_string();
    assert!(name.contains("photo-sync/more") && name.contains("photo-sync/thumbs"), "{name}");
    assert!(register(&mut reg, extra("photo-sync", "empty", "")).is_err());
    assert_eq!(reg.len(), n + 1, "nothing refused was added");
}

// spec: EXT-045, USE-024
#[test]
fn ext_045_a_cache_is_stored_as_its_bare_name_and_both_forms_are_read() {
    assert_eq!(serde_json::to_string(&CacheId::MAIL_INDEX).unwrap(), "\"mail_index\"", "the form of the cleanup record before the registry");
    for (text, id) in [("\"social_pictures\"", CacheId::SOCIAL_PICTURES), ("\"mermaid_fonts\"", CacheId::MERMAID_FONTS), ("\"shale/media_hashes\"", CacheId::MEDIA_HASHES)] {
        assert_eq!(serde_json::from_str::<CacheId>(text).unwrap(), id, "{text}");
    }
    for bad in ["\"nope\"", "\"other/mail_index\"", "\"MailIndex\"", "\"shale/\"", "3"] {
        assert!(serde_json::from_str::<CacheId>(bad).is_err(), "{bad}");
    }
    // a record written before the registry loads with its caches
    let old = r#"{"version": 1, "last_run": 5, "caches": {"mail_backups": {"kind": "prune", "at": 9}, "undo_histories": {"kind": "clear", "at": 7}}}"#;
    let record: super::cleanup::Record = serde_json::from_str(old).unwrap();
    assert_eq!(record.caches.keys().copied().collect::<Vec<_>>(), vec![CacheId::MAIL_BACKUPS, CacheId::UNDO_HISTORIES]);
    assert_eq!(record.caches[&CacheId::MAIL_BACKUPS].at, 9);
    let back = serde_json::to_value(&record).unwrap();
    assert_eq!(back["caches"]["undo_histories"]["kind"], "clear");
}

// spec: EXT-050
#[test]
fn ext_050_the_record_keeps_the_cache_of_an_extension_that_is_not_installed_and_writes_it_back_unchanged() {
    use super::{cleanup, Finished, Kind};
    let dir = test_dir::TestDir::new("usage-kept");
    let file = dir.join("cache-cleanup.json");
    let ghost = serde_json::json!({"kind": "prune", "at": 11, "freed": {"bytes": 5, "entries": 1}, "extra_field": [1, 2]});
    let odd = serde_json::json!("not a record of a clear or a prune");
    let before = serde_json::json!({"version": 1, "last_run": 5, "future": {"a": 1},
        "caches": {"photo-sync/thumbs": ghost, "mail_backups": {"kind": "prune", "at": 9}, "shale/odd_one": odd}});
    crate::fsutil::write_atomic(&file, serde_json::to_string(&before).unwrap().as_bytes()).unwrap();

    let loaded = cleanup::load(&file);
    assert!(loaded.problem.is_none() && loaded.writable, "the cache of an extension that is not installed does not break the record: {:?}", loaded.problem);
    let mut record = loaded.value;
    assert_eq!(record.caches.keys().copied().collect::<Vec<_>>(), [CacheId::MAIL_BACKUPS], "the known cache is read");
    assert_eq!(record.last_run, Some(5));

    // a clear of a known cache is noted; the entries of the others are written back as they were
    record.note(&Finished { id: CacheId::DEBUG_LOG, kind: Kind::Clear, result: Ok(Freed { bytes: 3, entries: 1 }) }, 20);
    record.save(&file).unwrap();
    let after: serde_json::Value = serde_json::from_slice(&crate::fsutil::read(&file).unwrap()).unwrap();
    assert_eq!(after["caches"]["photo-sync/thumbs"], before["caches"]["photo-sync/thumbs"]);
    assert_eq!(after["caches"]["shale/odd_one"], before["caches"]["shale/odd_one"]);
    assert_eq!(after["caches"]["mail_backups"], before["caches"]["mail_backups"]);
    assert_eq!(after["caches"]["debug_log"]["at"], 20);
    assert_eq!(after["future"], before["future"], "fields of a newer Shale stay as before");
    assert_eq!(after["last_run"], 5);
    assert_eq!(after["caches"].as_object().unwrap().len(), 4);

    // read again: the same two are kept
    let again = cleanup::load(&file).value;
    assert_eq!(again.caches.len(), 2);
    assert_eq!(serde_json::to_value(&again).unwrap()["caches"], after["caches"]);
}

// spec: EXT-091, EXT-016, EXT-050
#[test]
fn ext_091_the_cache_of_an_add_on_registers_and_unregisters_while_the_app_runs_and_its_record_is_kept() {
    use super::caches::{addon_cache, register_live, unregister_live, AddonCache};
    use super::{cleanup, CacheStats, Finished, Kind};
    struct Fake;
    impl AddonCache for Fake {
        fn stats(&self) -> Result<CacheStats, String> {
            Ok(CacheStats { bytes: 4_096, ..CacheStats::default() })
        }
        fn clear(&self) -> Result<Freed, String> {
            Ok(Freed { bytes: 4_096, entries: 0 })
        }
    }
    static FAKE: Fake = Fake;
    let before = CacheId::all();
    let key = Key::new("livecache", "thumbs").unwrap();
    let id = register_live(addon_cache(key.clone(), "Live: Thumbnails", &FAKE, false)).unwrap();
    assert_eq!(CacheId::all(), [before.clone(), vec![id]].concat(), "the built-ins keep their places and the dialog lists it last");
    assert_eq!((CacheId::of_key(&key), id.name(), id.kept_current(), id.clear_label()), (Some(id), "Live: Thumbnails", true, "Clear"));
    let places = super::Places::in_folder(std::path::Path::new("somewhere"));
    assert_eq!(super::stats(id, &places).unwrap().bytes, 4_096, "the add-on's handle is asked, not the descriptor's functions");
    assert_eq!(super::clear(id, &places, None).unwrap(), Freed { bytes: 4_096, entries: 0 });
    assert_eq!(register_live(addon_cache(key.clone(), "Other", &FAKE, false)), Err(Error::Duplicate(key.clone())));
    assert!(register_live(addon_cache(Key::new("livecache", "more").unwrap(), "Live: Thumbnails", &FAKE, false)).is_err(), "a name is another's");
    assert_eq!(serde_json::to_string(&id).unwrap(), "\"livecache/thumbs\"");

    // a clear of it is recorded; the add-on is switched off: the record keeps it and writes it back unchanged
    let dir = test_dir::TestDir::new("usage-live");
    let file = dir.join("cache-cleanup.json");
    let mut record = cleanup::Record::default();
    record.note(&Finished { id, kind: Kind::Clear, result: Ok(Freed { bytes: 4_096, entries: 0 }) }, 30);
    record.save(&file).unwrap();
    let written: serde_json::Value = serde_json::from_slice(&crate::fsutil::read(&file).unwrap()).unwrap();
    assert_eq!(written["caches"]["livecache/thumbs"]["at"], 30);
    assert!(unregister_live(&key) && !unregister_live(&key));
    assert_eq!(CacheId::all(), before);
    assert_eq!(CacheId::of_key(&key), None);
    assert!(serde_json::from_str::<CacheId>("\"livecache/thumbs\"").is_err());
    assert_eq!(id.name(), "Live: Thumbnails", "a handle made earlier still gives its cache");
    let loaded = cleanup::load(&file);
    assert!(loaded.problem.is_none() && loaded.writable);
    let mut record = loaded.value;
    assert!(record.caches.is_empty(), "not listed while the add-on is off");
    record.note(&Finished { id: CacheId::DEBUG_LOG, kind: Kind::Clear, result: Ok(Freed { bytes: 3, entries: 1 }) }, 40);
    record.save(&file).unwrap();
    let after: serde_json::Value = serde_json::from_slice(&crate::fsutil::read(&file).unwrap()).unwrap();
    assert_eq!(after["caches"]["livecache/thumbs"], written["caches"]["livecache/thumbs"]);
    // switched on again: the same place, and the record reads it again
    assert_eq!(register_live(addon_cache(key.clone(), "Live: Thumbnails", &FAKE, false)), Ok(id));
    assert_eq!(cleanup::load(&file).value.caches.keys().copied().collect::<Vec<_>>(), [CacheId::DEBUG_LOG, id]);
    assert!(unregister_live(&key));
}

// spec: CRASH-003
#[test]
fn crash_003_data_usage_lists_the_crash_reports_and_clears_them() {
    use crate::crash_report::{write, Parts, Report};
    let tmp = test_dir::TestDir::new("usage-crash");
    let places = super::Places::in_folder(&tmp);
    assert_eq!(places.location(CacheId::CRASH_REPORTS), places.crashes.display().to_string());
    assert_eq!(CacheId::CRASH_REPORTS.name(), "Crash reports");
    assert!(CacheId::CRASH_REPORTS.kept_current(), "the writer keeps the 10 newest: there is no retention setting");
    assert!(CacheId::CRASH_REPORTS.confirm_text().is_some(), "a clear is asked first: a report cannot be made again");
    assert_eq!(super::stats(CacheId::CRASH_REPORTS, &places).unwrap().entries, 0);
    let report = |crashed| Report::new(&Parts { version: "0.9.0", build: "b", started: crashed - 5, crashed, place: "src/app.rs:1:1", view: "note", facts: "", message: "boom" }, None);
    for crashed in [100, 200] {
        write(&places.crashes, &report(crashed)).unwrap();
    }
    let held = super::stats(CacheId::CRASH_REPORTS, &places).unwrap();
    assert_eq!(held.entries, 2);
    assert!(held.bytes > 0);
    let freed = super::clear(CacheId::CRASH_REPORTS, &places, None).unwrap();
    assert_eq!((freed.entries, freed.bytes), (2, held.bytes));
    assert!(crate::crash_report::list(&places.crashes).is_empty());
    write(&places.crashes, &report(300)).expect("a report can be written again after a clear");
}
