use super::*;
use serde_json::json;
use shale_fsio::fault::{arm, Fault, Step};
use shale_source_protocol::StateKind;
use test_dir::TestDir;

fn decls() -> Vec<StateDecl> {
    let decl = |id: &str, kind, max_size| StateDecl { id: id.into(), kind, max_size };
    vec![decl("people", StateKind::Data, 4096), decl("cursors", StateKind::Cache, 4096), decl("big", StateKind::Cache, 16 * 1024 * 1024)]
}

fn store(d: &TestDir) -> DeviceStore {
    DeviceStore::new(d, "zammad", &decls())
}

fn write(s: &DeviceStore, document: &str, set: Value) -> Result<Value, RpcError> {
    s.handle(&json!({"op": "write", "account": "a/b", "vault": "v1", "document": document, "set": set}))
}

fn read(s: &DeviceStore, document: &str) -> Result<Value, RpcError> {
    s.handle(&json!({"op": "read", "account": "a/b", "vault": "v1", "document": document}))
}

fn entries(s: &DeviceStore, document: &str) -> Value {
    read(s, document).unwrap().get("entries").cloned().unwrap_or_else(|| json!({}))
}

fn folder(d: &TestDir) -> PathBuf {
    d.join("shale").join("addon-state").join("zammad").join(folder_name(Some("a/b"), Some("v1")))
}

fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    out.sort();
    out
}

#[test]
fn ext_485_a_write_sets_and_removes_keys_and_read_gives_them_back_in_pages() {
    let d = TestDir::new("state-rw");
    let s = store(&d);
    assert_eq!(entries(&s, "people"), json!({}), "nothing yet");
    write(&s, "people", json!({"1": {"n": "a"}, "2": 2})).unwrap();
    s.handle(&json!({"op": "write", "account": "a/b", "vault": "v1", "document": "people", "set": {"3": true}, "remove": ["1"]})).unwrap();
    assert_eq!(entries(&s, "people"), json!({"2": 2, "3": true}));
    let other = s.handle(&json!({"op": "read", "account": "a-b", "vault": "v1", "document": "people"})).unwrap();
    assert_eq!(other, json!({}), "an account that is only made portable alike has its own folder");
    let elsewhere = s.handle(&json!({"op": "read", "account": "a/b", "document": "people"})).unwrap();
    assert_eq!(elsewhere, json!({}), "another vault (none) is another document");

    let value = "x".repeat(300 * 1024);
    write(&s, "big", json!({"a": value, "b": value, "c": value})).unwrap();
    let first = read(&s, "big").unwrap();
    assert_eq!(first["next"], "b");
    assert_eq!(first["entries"].as_object().unwrap().len(), 2);
    let rest = s.handle(&json!({"op": "read", "account": "a/b", "vault": "v1", "document": "big", "after": "b"})).unwrap();
    assert!(rest.get("next").is_none() && rest["entries"].as_object().unwrap().len() == 1);
}

// spec: EXT-485
#[test]
fn ext_485_a_page_of_a_large_entry_and_many_small_ones_fits_one_message_line() {
    let d = TestDir::new("state-pages");
    let s = store(&d);
    let mut set = serde_json::Map::from_iter([("z".to_string(), json!("x".repeat(shale_source_protocol::STATE_PAGE - 2)))]);
    // one byte under a page of small ones (5637 of 93 bytes and one of 46), then an entry as large as one may be: together more than a line
    for i in 0..5637 {
        set.insert(format!("k{i:05}-{}", "y".repeat(40)), json!("z".repeat(40)));
    }
    set.insert("l".to_string(), json!("z".repeat(39)));
    write(&s, "big", Value::Object(set.clone())).unwrap();
    let (mut got, mut after) = (serde_json::Map::new(), None::<String>);
    for _ in 0..20 {
        let reply = s.handle(&json!({"op": "read", "account": "a/b", "vault": "v1", "document": "big", "after": after})).unwrap();
        assert!(reply.to_string().len() < shale_source_protocol::framing::MAX_LINE, "one reply is one line");
        got.extend(reply["entries"].as_object().unwrap().clone());
        after = reply.get("next").and_then(|v| v.as_str()).map(str::to_string);
        if after.is_none() {
            break;
        }
    }
    assert_eq!(got, set, "every entry comes once");
}

#[test]
fn ext_486_an_undeclared_document_and_one_over_its_size_are_refused_and_nothing_is_written() {
    let d = TestDir::new("state-declared");
    let s = store(&d);
    assert_eq!(write(&s, "other", json!({"k": 1})).unwrap_err().code, INVALID_PARAMS);
    write(&s, "people", json!({"k": "old"})).unwrap();
    assert_eq!(write(&s, "people", json!({"l": "x".repeat(5000)})).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(entries(&s, "people"), json!({"k": "old"}));
}

#[test]
fn ext_487_the_file_is_the_owners_and_holds_the_format() {
    let d = TestDir::new("state-file");
    let s = store(&d);
    write(&s, "people", json!({"k": 1})).unwrap();
    let file = folder(&d).join("people.json");
    let held: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(held, json!({"format": 1, "entries": {"k": 1}}));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&file), mode(&folder(&d))), (0o600, 0o700));
    }
}

#[test]
fn ext_487_a_write_that_fails_is_answered_with_an_error_and_leaves_the_old_document() {
    let d = TestDir::new("state-full");
    let s = store(&d);
    write(&s, "people", json!({"k": "old"})).unwrap();
    {
        let _full = arm(Step::Write, 0, Fault::NoSpace);
        assert_eq!(write(&s, "people", json!({"k": "new"})).unwrap_err().code, INTERNAL_ERROR);
    }
    assert_eq!(entries(&s, "people"), json!({"k": "old"}));
    assert_eq!(names(&folder(&d)), [".lock", "people.json"], "no temporary file stays");
}

#[cfg(unix)]
#[test]
fn ext_487_a_link_in_the_place_of_the_folder_or_the_file_is_not_followed() {
    let d = TestDir::new("state-link");
    let s = store(&d);
    write(&s, "people", json!({"k": 1})).unwrap();
    let outside = d.join("outside.json");
    std::fs::write(&outside, b"{\"format\":1,\"entries\":{}}").unwrap();
    let file = folder(&d).join("people.json");
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&outside, &file).unwrap();
    assert_eq!(read(&s, "people").unwrap_err().code, STATE_DAMAGED);
    assert!(write(&s, "people", json!({"k": 2})).is_err());
    assert_eq!(std::fs::read(&outside).unwrap(), b"{\"format\":1,\"entries\":{}}");

    let away = d.join("away");
    std::fs::create_dir(&away).unwrap();
    std::fs::remove_dir_all(folder(&d)).unwrap();
    std::os::unix::fs::symlink(&away, folder(&d)).unwrap();
    assert!(write(&s, "people", json!({"k": 2})).is_err());
    assert_eq!(names(&away), Vec::<String>::new());
}

#[test]
fn ext_488_a_damaged_data_document_is_kept_and_answers_damaged_until_the_person_decides() {
    let d = TestDir::new("state-damaged-data");
    let s = store(&d);
    write(&s, "people", json!({"k": 1})).unwrap();
    let file = folder(&d).join("people.json");
    std::fs::write(&file, b"{\"format\":1,\"entr").unwrap();
    for _ in 0..2 {
        assert_eq!(read(&store(&d), "people").unwrap_err().code, STATE_DAMAGED, "also at the next start");
        assert_eq!(write(&store(&d), "people", json!({"k": 2})).unwrap_err().code, STATE_DAMAGED);
    }
    let kept = names(&folder(&d)).into_iter().find(|n| n.starts_with("people.json.broken-")).expect("kept");
    assert_eq!(std::fs::read(folder(&d).join(&kept)).unwrap(), b"{\"format\":1,\"entr");
    assert!(!file.exists());
    std::fs::remove_file(folder(&d).join(kept)).unwrap();
    assert_eq!(entries(&s, "people"), json!({}), "the person removed it");
}

#[test]
fn ext_488_a_damaged_cache_is_kept_and_starts_empty() {
    let d = TestDir::new("state-damaged-cache");
    let s = store(&d);
    write(&s, "cursors", json!({"k": 1})).unwrap();
    for text in ["", "[]", "{}", "{\"format\":1}", "{\"format\":1,\"entries\":[]}"] {
        std::fs::write(folder(&d).join("cursors.json"), text).unwrap();
        assert_eq!(entries(&s, "cursors"), json!({}), "{text:?}");
    }
    assert_eq!(names(&folder(&d)).iter().filter(|n| n.starts_with("cursors.json.broken-")).count(), 5, "each is kept, none over another");
}

#[test]
fn ext_488_a_document_of_a_newer_format_is_left_where_it_is() {
    let d = TestDir::new("state-newer");
    let s = store(&d);
    for document in ["people", "cursors"] {
        write(&s, document, json!({"k": 1})).unwrap();
        let file = folder(&d).join(format!("{document}.json"));
        let newer = b"{\"format\":2,\"records\":[1]}";
        std::fs::write(&file, newer).unwrap();
        assert_eq!(read(&s, document).unwrap_err().code, STATE_DAMAGED);
        assert_eq!(write(&s, document, json!({"k": 2})).unwrap_err().code, STATE_DAMAGED);
        assert_eq!(std::fs::read(&file).unwrap(), newer);
    }
}

#[test]
fn ext_487_two_programs_at_once_lose_no_key() {
    let d = TestDir::new("state-two");
    let writers: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|who| {
            let s = store(&d);
            std::thread::spawn(move || (0..40).for_each(|i| drop(write(&s, "big", json!({ format!("{who}{i}"): i })).unwrap())))
        })
        .collect();
    writers.into_iter().for_each(|w| w.join().unwrap());
    assert_eq!(entries(&store(&d), "big").as_object().unwrap().len(), 80);
}

#[test]
fn ext_485_an_account_is_forgotten_a_cache_cleared_and_the_size_counted() {
    let d = TestDir::new("state-forget");
    let s = store(&d);
    write(&s, "people", json!({"k": 1})).unwrap();
    write(&s, "cursors", json!({"k": 1})).unwrap();
    s.handle(&json!({"op": "write", "account": "a", "document": "people", "set": {"k": 1}})).unwrap();
    let size = s.handle(&json!({"op": "size"})).unwrap()["bytes"].as_u64().unwrap();
    assert_eq!(size, 3 * std::fs::metadata(folder(&d).join("people.json")).unwrap().len());
    s.handle(&json!({"op": "clear_cache"})).unwrap();
    assert_eq!(names(&folder(&d)), [".lock", "people.json"]);
    s.handle(&json!({"op": "forget", "account": "a/b"})).unwrap();
    assert_eq!(names(&folder(&d)), [".lock"]);
    let other = s.handle(&json!({"op": "read", "account": "a", "document": "people"})).unwrap();
    assert_eq!(other["entries"], json!({"k": 1}), "an account whose name begins alike stays");
}

/// `big` with `n` entries that each fill a page.
fn write_pages(s: &DeviceStore, n: usize) {
    let value = "x".repeat(shale_source_protocol::STATE_PAGE - 2);
    for i in 0..n {
        write(s, "big", json!({ format!("k{i:02}"): value })).unwrap();
    }
}

fn read_after(s: &DeviceStore, after: &str) -> Value {
    s.handle(&json!({"op": "read", "account": "a/b", "vault": "v1", "document": "big", "after": after})).unwrap()
}

/// All pages of `big`: how many, and the keys.
fn read_all(s: &DeviceStore) -> (usize, Vec<String>) {
    let mut reply = read(s, "big").unwrap();
    let mut keys: Vec<String> = Vec::new();
    for pages in 1..=20 {
        keys.extend(reply["entries"].as_object().unwrap().keys().cloned());
        let Some(next) = reply.get("next").and_then(Value::as_str).map(str::to_string) else { return (pages, keys) };
        reply = read_after(s, &next);
    }
    panic!("more than 20 pages");
}

// spec: EXT-621
#[test]
fn ext_621_a_document_read_in_pages_is_parsed_once() {
    // the break: in `pages::DeviceStore::read` put `sorted(load(&dir, decl)?.0, after)` in the place of the `match kept`
    let d = TestDir::new("state-parse-once");
    let s = store(&d);
    for n in [3, 6] {
        write_pages(&s, n);
        PARSES.set(0);
        let (pages, keys) = read_all(&s);
        assert_eq!((pages, keys.len()), (n, n));
        assert_eq!(PARSES.get(), 1, "{n} pages, one parse");
        assert!(s.kept().is_none(), "nothing is kept after the last page");
    }
}

// spec: EXT-621
#[test]
fn ext_621_a_write_of_another_program_between_two_pages_is_seen() {
    // the break: in `pages::DeviceStore::read` take `&& stamp == Some(k.stamp)` out of the filter
    let d = TestDir::new("state-pages-changed");
    let s = store(&d);
    write_pages(&s, 3);
    assert_eq!(read(&s, "big").unwrap()["next"], "k00");
    write(&store(&d), "big", json!({"k01": "new"})).unwrap();
    assert_eq!(read_after(&s, "k00")["entries"]["k01"], "new");
}

// spec: EXT-621
#[test]
fn ext_621_a_read_that_stops_half_way_is_let_go_by_the_next_operation() {
    // the break: in `handle` take out `*self.kept() = None;`
    let d = TestDir::new("state-pages-let-go");
    let s = store(&d);
    write_pages(&s, 3);
    for other in [json!({"op": "size"}), json!({"op": "write", "account": "a/b", "vault": "v1", "document": "people", "set": {"k": 1}})] {
        read(&s, "big").unwrap();
        assert!(s.kept().is_some());
        s.handle(&other).unwrap();
        assert!(s.kept().is_none(), "{other}");
    }
    read(&s, "big").unwrap();
    read(&s, "people").unwrap();
    assert!(s.kept().is_none(), "another read ends it too");
}

// spec: EXT-621
#[test]
fn ext_621_a_document_damaged_between_two_pages_is_set_aside_as_before() {
    // the break: as for another program's write: `&& stamp == Some(k.stamp)` out of the filter
    let d = TestDir::new("state-pages-damaged");
    let s = store(&d);
    write_pages(&s, 3);
    assert_eq!(read(&s, "big").unwrap()["next"], "k00");
    std::fs::write(folder(&d).join("big.json"), b"{broken").unwrap();
    assert_eq!(read_after(&s, "k00"), json!({}), "a cache starts empty");
    assert!(names(&folder(&d)).iter().any(|n| n.starts_with("big.json.broken-")));
}
