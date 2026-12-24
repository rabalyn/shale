//! The cache of the index of diagrams and the first step (EXT-362, EXT-363, #1439): the key, the stamp, the file, and what the first step looks at and hashes. Counted, never timed (DEV-130).

use super::*;
use crate::ui_test_support::poll_until;
use test_dir::TestDir;

const GOOD: &str = "(P) see [[Plan]]";

/// The lines of a good text and the page of its one line.
fn good() -> Cached {
    Cached::Text(crate::diagram_links::PageLines { text: GOOD.to_string(), pages: vec!["p1".to_string()] })
}

fn digest_of(bytes: &[u8]) -> String {
    crate::digest::sha256_hex(bytes)
}

fn key(digest: &str, addon: &str, version: &str) -> TextKey {
    TextKey { digest: digest.to_string(), addon: addon.to_string(), version: version.to_string() }
}

fn want(dir: &Path, name: &str, usable: bool) -> Want {
    Want { rel: PathBuf::from(name), abs: dir.join(name), addon: "boxes-addon".to_string(), version: "1.0.0".to_string(), format: "boxes-addon/boxes".to_string(), suffix: ".boxes".to_string(), max_bytes: 1 << 20, usable }
}

/// A file whose time lies long ago, so that its stamp is trusted (the racy rule is for files changed a moment ago).
fn old_file(dir: &Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    crate::fsutil::write_atomic(&path, bytes).unwrap();
    let long_ago = SystemTime::now() - std::time::Duration::from_secs(7 * 24 * 3600);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(long_ago).unwrap();
}

/// What the first step says over `wants`, until it is done.
fn prepared(dir: &Path, wants: Vec<Want>, cache: &Shared) -> Vec<Prepared> {
    let keep = wants.iter().map(|w| w.rel.clone()).collect();
    let mut step = Prepare::start(PrepareInput { wants, keep, root: dir.to_path_buf() }, cache, Arc::new(|| {}));
    let mut all = Vec::new();
    let mut done = false;
    poll_until("the first step is done", || {
        while let Some(p) = step.poll() {
            done |= p == Prepared::Done;
            all.push(p);
        }
        done
    });
    all
}

fn runs(all: &[Prepared]) -> Vec<&Pending> {
    all.iter().filter_map(|p| if let Prepared::Run(list) = p { Some(list) } else { None }).flatten().collect()
}

fn known(all: &[Prepared]) -> Vec<(&PathBuf, &Cached)> {
    all.iter().filter_map(|p| if let Prepared::Known(list) = p { Some(list) } else { None }).flatten().map(|(p, c)| (p, c)).collect()
}

// spec: EXT-362, EXT-363, EXT-472
#[test]
fn ext_362_the_index_is_kept_by_the_digest_the_add_on_and_its_version() {
    let mut cache = Cache::default();
    cache.set_text(key("aa", "boxes-addon", "1.0.0"), good());
    assert_eq!(cache.text(&key("aa", "boxes-addon", "1.0.0")), Some(&good()));
    assert_eq!(cache.text(&key("aa", "boxes-addon", "1.0.1")), None, "another version asks again");
    assert_eq!(cache.text(&key("aa", "other-addon", "1.0.0")), None, "another add-on asks again");
    assert_eq!(cache.text(&key("bb", "boxes-addon", "1.0.0")), None, "other bytes ask again");
}

// spec: EXT-362, EXT-363, EXT-472
#[test]
fn ext_362_a_stamp_is_trusted_when_size_and_time_are_as_they_were_and_the_file_was_not_changed_a_moment_before() {
    let mut cache = Cache::default();
    let long_ago = (SystemTime::now() - std::time::Duration::from_secs(3600)).duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64;
    let just_now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64;
    cache.set_stamp(PathBuf::from("old.boxes"), 10, long_ago, "d1".to_string());
    cache.set_stamp(PathBuf::from("new.boxes"), 10, just_now, "d2".to_string());
    assert_eq!(cache.trusted_digest(Path::new("old.boxes"), 10, long_ago), Some("d1".to_string()));
    assert_eq!(cache.trusted_digest(Path::new("old.boxes"), 11, long_ago), None, "another size");
    assert_eq!(cache.trusted_digest(Path::new("old.boxes"), 10, long_ago + 1), None, "another time");
    assert_eq!(cache.trusted_digest(Path::new("new.boxes"), 10, just_now), None, "changed so close to its entry that a later change could have left both as they were");
    assert_eq!(cache.trusted_digest(Path::new("none.boxes"), 10, long_ago), None);
    cache.set_stamp(PathBuf::from("zero.boxes"), 10, 0, "d3".to_string());
    assert_eq!(cache.trusted_digest(Path::new("zero.boxes"), 10, 0), None, "a system that gives no time is no stamp");
}

// spec: EXT-362, EXT-363, EXT-472
#[test]
fn ext_362_the_file_round_trips_leaves_out_what_no_path_refers_to_and_drops_every_bad_row_on_load() {
    let dir = TestDir::new("diagram-cache-file");
    let file = dir.join("cache.json");
    let (d1, d2) = (digest_of(b"one"), digest_of(b"two"));
    let mut cache = Cache::default();
    cache.set_stamp(PathBuf::from("a/one.boxes"), 3, 5, d1.clone());
    cache.set_text(key(&d1, "x", "1"), good());
    cache.set_text(key(&d1, "x", "2"), Cached::Failed("it is damaged".to_string()));
    cache.set_text(key(&d2, "x", "1"), good());
    let bytes = cache.take_bytes().expect("something changed");
    assert!(cache.take_bytes().is_none(), "nothing changed since");
    crate::fsutil::write_atomic(&file, &bytes).unwrap();
    let back = Cache::load(&file);
    assert_eq!(back.counts(), (1, 2), "the text of two (no path refers to it) is not kept");
    assert_eq!(back.text(&key(&d1, "x", "2")), Some(&Cached::Failed("it is damaged".to_string())));
    // a file that someone edited: nothing of it is believed
    let hostile = serde_json::json!({
        "version": 2,
        "paths": [["../../etc/passwd", 1, 1, d1, 1], ["ok.boxes", 1, 1, "not a digest", 1], ["fine.boxes", 1, 1, d1, 1]],
        "texts": [
            {"digest": d1, "addon": "x", "version": "1", "text": "no bracket first"},
            {"digest": d1, "addon": "x", "version": "2", "text": "(P) a\n- [ ] task"},
            {"digest": d1, "addon": "", "version": "1", "text": GOOD, "pages": ["p1"]},
            {"digest": d1, "addon": "x", "version": "3", "text": GOOD, "pages": ["p1"], "failed": "both"},
            {"digest": d1, "addon": "x", "version": "4"},
            {"digest": d1, "addon": "x", "version": "5", "text": GOOD, "pages": ["p1"]},
            {"digest": d1, "addon": "x", "version": "6", "text": GOOD}
        ]
    });
    crate::fsutil::write_atomic(&file, hostile.to_string().as_bytes()).unwrap();
    assert_eq!(Cache::load(&file).counts(), (1, 1), "one plain path and one text that passes the checks");
    for other in [br#"{"version": 3, "paths": [], "texts": []}"#.as_slice(), b"not json".as_slice(), b"[]".as_slice()] {
        crate::fsutil::write_atomic(&file, other).unwrap();
        assert_eq!(Cache::load(&file).counts(), (0, 0));
    }
    assert_eq!(Cache::load(&dir.join("missing.json")).counts(), (0, 0));
}

// spec: EXT-362, EXT-363, EXT-472
#[test]
fn ext_363_the_first_step_asks_for_a_new_file_knows_a_cached_one_and_never_reads_the_files_of_an_add_on_that_is_off() {
    let dir = TestDir::new("diagram-cache-prepare");
    old_file(&dir, "new.boxes", b"new");
    old_file(&dir, "off.boxes", b"off");
    let cache = new_shared();
    // nothing is known: the file that can be asked for is asked for, the other is not even read
    let all = prepared(&dir, vec![want(&dir, "new.boxes", true), want(&dir, "off.boxes", false)], &cache);
    let asked = runs(&all);
    assert_eq!(asked.len(), 1);
    assert_eq!((asked[0].rel.clone(), asked[0].key.clone(), asked[0].len), (PathBuf::from("new.boxes"), key(&digest_of(b"new"), "boxes-addon", "1.0.0"), 3));
    assert!(known(&all).is_empty());
    assert_eq!(lock(&cache).counts().0, 1, "only the file of the add-on that is on was hashed");
    // the answer is kept: the next step knows it, asks for nothing, and the stamp spares the hash
    store(&cache, asked[0].key.clone(), good());
    let all = prepared(&dir, vec![want(&dir, "new.boxes", true), want(&dir, "off.boxes", false)], &cache);
    assert!(runs(&all).is_empty());
    assert_eq!(known(&all), [(&PathBuf::from("new.boxes"), &good())]);
    // the same bytes under another name cost no run; another version of the add-on does
    old_file(&dir, "copy.boxes", b"new");
    let all = prepared(&dir, vec![want(&dir, "copy.boxes", true)], &cache);
    assert!(runs(&all).is_empty() && known(&all).len() == 1, "a rename, a move or a copy: the same digest");
    let mut newer = want(&dir, "copy.boxes", true);
    newer.version = "1.0.1".to_string();
    assert_eq!(runs(&prepared(&dir, vec![newer.clone()], &cache)).len(), 1, "an update of the add-on asks again");
    // an add-on that is off keeps what it was known of (for the rename message), when the version is the one that was indexed
    let mut off = want(&dir, "copy.boxes", false);
    assert_eq!(known(&prepared(&dir, vec![off.clone()], &cache)).len(), 1);
    off.version = "9".to_string();
    assert!(known(&prepared(&dir, vec![off], &cache)).is_empty());
}

// spec: EXT-362, EXT-363, EXT-472
#[test]
fn ext_363_the_first_step_fails_a_file_over_the_limit_without_reading_it_and_follows_no_link() {
    let dir = TestDir::new("diagram-cache-limits");
    crate::fsutil::write_atomic(&dir.join("big.boxes"), &[b'x'; 2000]).unwrap();
    let cache = new_shared();
    let mut small = want(&dir, "big.boxes", true);
    small.max_bytes = 1000;
    let all = prepared(&dir, vec![small], &cache);
    assert!(matches!(known(&all)[0].1, Cached::Failed(why) if why.contains("limit")), "{all:?}");
    assert_eq!(lock(&cache).counts().0, 0, "it was not hashed");
    #[cfg(unix)]
    {
        crate::fsutil::write_atomic(&dir.join("real.txt"), b"x").unwrap();
        std::os::unix::fs::symlink(dir.join("real.txt"), dir.join("link.boxes")).unwrap();
        let all = prepared(&dir, vec![want(&dir, "link.boxes", true), want(&dir, "gone.boxes", true)], &cache);
        assert!(runs(&all).is_empty() && known(&all).is_empty(), "a link is no file, and a file that is gone is nothing");
    }
}

// spec: EXT-362, EXT-363, EXT-472
#[test]
fn ext_362_what_a_run_learned_is_written_from_a_thread_and_a_second_start_reads_it() {
    let dir = TestDir::new("diagram-cache-flush");
    old_file(&dir, "a.boxes", b"alpha");
    let cache = new_shared();
    let all = prepared(&dir, vec![want(&dir, "a.boxes", true)], &cache);
    store(&cache, runs(&all)[0].key.clone(), good());
    assert!(flush(&cache), "written");
    let file = file_for(&dir);
    assert!(file.exists() && !file.starts_with(&*dir), "the cache lies in Shale's cache folder, never in the vault: {}", file.display());
    // a new window: an empty cache that reads the file in the first step, and nothing is asked
    let again = new_shared();
    let all = prepared(&dir, vec![want(&dir, "a.boxes", true)], &again);
    assert!(runs(&all).is_empty() && known(&all).len() == 1);
    // forgotten paths and what only they referred to go at the next write
    lock(&again).retain_paths(&HashSet::new());
    assert!(flush(&again));
    assert_eq!(Cache::load(&file).counts(), (0, 0));
    // nothing changed: nothing is written
    assert!(flush(&again));
}

// spec: EXT-362, EXT-472
#[test]
fn ext_362_page_ids_the_protocol_allows_survive_the_write_and_the_load_of_the_cache_file() {
    let dir = TestDir::new("diagram-cache-ids");
    let file = dir.join("cache.json");
    let d = digest_of(b"ids");
    let ids = vec!["page 1".to_string(), "zero\u{200b}width".to_string(), "i".repeat(256)];
    let lines = crate::diagram_links::PageLines { text: "(A) one\n(B) two\n(C) three".to_string(), pages: ids };
    let mut cache = Cache::default();
    cache.set_stamp(PathBuf::from("a.boxes"), 3, 5, d.clone());
    cache.set_text(key(&d, "x", "1"), Cached::Text(lines.clone()));
    crate::fsutil::write_atomic(&file, &cache.take_bytes().unwrap()).unwrap();
    assert_eq!(Cache::load(&file).text(&key(&d, "x", "1")), Some(&Cached::Text(lines)), "not refused at every start");
}

// spec: EXT-363
#[test]
fn ext_363_a_step_that_is_over_says_done_once_and_then_nothing() {
    for said in [true, false] {
        let (tx, events) = std::sync::mpsc::channel();
        let mut step = Prepare { events, cancel: Default::default(), over: false };
        assert_eq!(step.poll(), None, "at work");
        if said {
            tx.send(Prepared::Done).unwrap();
        } else {
            // a thread that ended without saying so
            drop(tx);
        }
        assert_eq!(step.poll(), Some(Prepared::Done), "said: {said}");
        assert_eq!((step.poll(), step.poll()), (None, None), "said: {said}");
    }
}
