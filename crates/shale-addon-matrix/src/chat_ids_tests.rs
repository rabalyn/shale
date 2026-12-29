use super::*;
use futures_util::FutureExt;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Mutex;

fn current_thread() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

fn id(n: usize) -> String {
    format!("{n:032x}")
}

/// A store in memory with the faults a test switches on.
#[derive(Default)]
struct Mem {
    value: Mutex<Option<Vec<u8>>>,
    fail_get: bool,
    fail_set: bool,
    /// the add-on stops in the read: the call never ends
    stop_in_get: bool,
    /// the add-on stops in the write: the call never ends
    stop_in_set: bool,
    sets: AtomicUsize,
}

impl Mem {
    fn holding(bytes: &[u8]) -> Mem {
        Mem { value: Mutex::new(Some(bytes.to_vec())), ..Mem::default() }
    }
}

impl Kv for Mem {
    async fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, String> {
        assert_eq!(key, KEY);
        if self.stop_in_get {
            std::future::pending::<()>().await;
        }
        if self.fail_get {
            return Err("the store could not be read".into());
        }
        Ok(self.value.lock().unwrap().clone())
    }

    async fn set(&self, key: &[u8], value: Vec<u8>) -> Result<(), String> {
        assert_eq!(key, KEY);
        if self.stop_in_set {
            std::future::pending::<()>().await;
        }
        if self.fail_set {
            return Err("the store could not be written".into());
        }
        self.sets.fetch_add(1, Ordering::SeqCst);
        *self.value.lock().unwrap() = Some(value);
        Ok(())
    }
}

fn book() -> IdBook {
    IdBook::new()
}

async fn stored(book: &IdBook, kv: &Mem, ids: &[String]) -> Vec<String> {
    book.answer(kv, ids, &[]).await.unwrap()
}

// spec: EXT-414
#[test]
fn ext_414_an_id_is_written_down_after_the_sdk_stored_the_request_and_is_asked_for_after_a_stop() {
    // to fail: take the `record` out of `stored_then`
    let kv = Mem::default();
    let book = book();
    let a = id(1);
    let done = current_thread().block_on(async {
        let sent = book.stored_then(&kv, Some(&a), async { Ok::<_, String>(7) }).await;
        (sent, stored(&book, &kv, &[a.clone(), id(2)]).await)
    });
    assert_eq!(done, (Ok(7), vec![a]), "the ID is known, another is not");
}

// spec: EXT-414
#[test]
fn ext_414_a_stop_before_the_sdks_write_leaves_no_id_and_an_error_of_the_sdk_writes_none() {
    // to fail: move the `send.await?` of `stored_then` after the `record`
    let kv = Mem::default();
    let book = book();
    let a = id(1);
    let rt = current_thread();
    // the add-on stops while the SDK writes: the future is dropped, nothing is written
    let mut waiting = Box::pin(book.stored_then(&kv, Some(&a), std::future::pending::<Result<(), String>>()));
    assert!(waiting.as_mut().now_or_never().is_none());
    drop(waiting);
    // the SDK refuses: the error is the result and nothing is written
    let refused = rt.block_on(book.stored_then(&kv, Some(&a), async { Err::<(), _>("the room is gone".to_string()) }));
    assert_eq!(refused, Err("the room is gone".to_string()));
    assert_eq!((rt.block_on(stored(&book, &kv, &[a])), kv.sets.load(Ordering::SeqCst)), (vec![], 0));
}

// spec: EXT-414
#[test]
fn ext_414_a_stop_between_the_sdks_write_and_the_id_leaves_no_id() {
    // to fail: write the ID before the SDK's call in `stored_then`
    for stop_in_get in [true, false] {
        let kv = Mem { stop_in_get, stop_in_set: !stop_in_get, ..Mem::default() };
        let book = book();
        let a = id(1);
        let mut waiting = Box::pin(book.stored_then(&kv, Some(&a), async { Ok::<_, String>(()) }));
        assert!(waiting.as_mut().now_or_never().is_none(), "the SDK's call is through and the ID's write is not");
        drop(waiting);
        let kv = Mem { value: Mutex::new(kv.value.lock().unwrap().clone()), ..Mem::default() };
        assert_eq!(current_thread().block_on(stored(&book, &kv, &[a])), Vec::<String>::new(), "stop_in_get: {stop_in_get}");
    }
}

// spec: EXT-414
#[test]
fn ext_414_a_stop_after_the_id_keeps_it_and_a_new_book_still_knows_it() {
    // to fail: keep the list in the book instead of the store
    let kv = Mem::default();
    let a = id(5);
    let rt = current_thread();
    rt.block_on(book().record(&kv, &a)).unwrap();
    assert_eq!(rt.block_on(stored(&book(), &kv, std::slice::from_ref(&a))), vec![a], "the add-on started again: a new book, the same store");
}

// spec: EXT-414
#[test]
fn ext_414_a_write_of_the_id_that_fails_still_gives_the_result_of_the_send_so_that_queued_comes() {
    // to fail: put `?` after the `record` call of `stored_then`
    for kv in [Mem { fail_set: true, ..Mem::default() }, Mem { fail_get: true, ..Mem::default() }] {
        let sent = current_thread().block_on(book().stored_then(&kv, Some(&id(1)), async { Ok::<_, String>("queued") }));
        assert_eq!(sent, Ok("queued"));
    }
}

// spec: EXT-414
#[test]
fn ext_414_a_store_that_cannot_be_read_is_never_written_over_and_knows_nothing() {
    // to fail: ignore the error of `read` in `record` (`unwrap_or_default`)
    let kv = Mem { fail_get: true, ..Mem::holding(&IdList(vec![Record { id: id(1), at: Some(1) }]).to_bytes()) };
    let rt = current_thread();
    assert!(rt.block_on(book().record(&kv, &id(2))).is_err());
    assert_eq!(kv.sets.load(Ordering::SeqCst), 0);
    assert!(rt.block_on(book().answer(&kv, &[id(1)], &[])).is_err(), "an unreadable store is an error of the question, not an empty list");
}

// spec: EXT-414
#[test]
fn ext_414_a_store_that_cannot_be_read_is_an_error_of_the_request_and_nothing_is_forgotten() {
    // to fail: return an empty list from `answer` when `read` fails, or forget before the read
    let held = IdList(vec![Record { id: id(1), at: Some(1) }]).to_bytes();
    let kv = Mem { fail_get: true, ..Mem::holding(&held) };
    let rt = current_thread();
    assert!(rt.block_on(book().answer(&kv, &[id(1)], &[id(1)])).is_err());
    assert_eq!((kv.sets.load(Ordering::SeqCst), kv.value.lock().unwrap().clone()), (0, Some(held)));
}

// spec: EXT-414
#[test]
fn ext_414_a_damaged_or_oversized_list_counts_as_empty_and_never_breaks_sending() {
    // to fail: let `parse` return an error or panic on a value that is not the shape
    let big = vec![b'x'; MAX_BYTES + 1];
    let too_many: Vec<serde_json::Value> = (0..KEPT + 5).map(|n| serde_json::json!({"id": id(n)})).collect();
    let damaged: [&[u8]; 6] = [b"", b"not json", b"[1,2]", b"{\"ids\": 4}", b"{\"ids\": [1, null, {\"id\": 3}, {\"id\": \"short\"}]}", &big];
    for bytes in damaged {
        assert_eq!(IdList::parse(bytes), IdList::default(), "{}", String::from_utf8_lossy(&bytes[..bytes.len().min(30)]));
        let kv = Mem::holding(bytes);
        let sent = current_thread().block_on(book().stored_then(&kv, Some(&id(9)), async { Ok::<_, String>(()) }));
        assert_eq!(sent, Ok(()));
        assert_eq!(current_thread().block_on(stored(&book(), &kv, &[id(9)])), vec![id(9)], "the damaged value is written over");
    }
    let list = IdList::parse(&serde_json::to_vec(&serde_json::json!({ "ids": too_many })).unwrap());
    assert_eq!((list.0.len(), list.0[0].id.clone()), (KEPT, id(5)), "the newest are kept");
}

// spec: EXT-414
#[test]
fn ext_414_the_list_is_bounded_oldest_dropped_and_each_record_has_its_time_and_one_without_is_kept() {
    // to fail: leave out the `drain` in `push`, or write no `at`
    let time = Arc::new(AtomicI64::new(1_000));
    let clock = time.clone();
    let book = IdBook::with_clock(Arc::new(move || clock.load(Ordering::SeqCst)));
    let kv = Mem::holding(br#"{"ids": [{"id": "00000000000000000000000000000001"}, {"id": "00000000000000000000000000000002", "at": "later"}]}"#);
    let rt = current_thread();
    rt.block_on(book.record(&kv, &id(100))).unwrap();
    time.store(2_000, Ordering::SeqCst);
    rt.block_on(book.record(&kv, &id(101))).unwrap();
    let list = IdList::parse(&kv.value.lock().unwrap().clone().unwrap());
    let at: Vec<Option<i64>> = list.0.iter().map(|r| r.at).collect();
    assert_eq!(at, [None, None, Some(1_000), Some(2_000)], "the time is the clock's, and a record without a readable one is kept with none");
    let mut full = IdList::default();
    for n in 0..KEPT + 3 {
        full.push(&id(n), n as i64);
    }
    assert_eq!((full.0.len(), full.contains(&id(0)), full.contains(&id(KEPT + 2))), (KEPT, false, true));
    let text = String::from_utf8(list.to_bytes()).unwrap();
    assert!(!text.contains("room") && !text.contains("body"), "{text}: an ID record names nothing but the ID and its time");
}

// spec: EXT-414
#[test]
fn ext_414_forget_takes_the_ids_out_and_the_question_is_answered_first() {
    // to fail: remove before the question in `answer`, or leave `list.remove` out of `forget`
    let kv = Mem::default();
    let book = book();
    let rt = current_thread();
    let (a, b) = (id(1), id(2));
    rt.block_on(async {
        book.record(&kv, &a).await.unwrap();
        book.record(&kv, &b).await.unwrap();
    });
    let answered = rt.block_on(book.answer(&kv, &[a.clone(), b.clone()], std::slice::from_ref(&a)));
    assert_eq!(answered, Ok(vec![a.clone(), b.clone()]));
    assert_eq!(rt.block_on(stored(&book, &kv, &[a.clone(), b.clone()])), vec![b], "the forgotten one is gone");
    let sets = kv.sets.load(Ordering::SeqCst);
    rt.block_on(book.answer(&kv, &[], &[id(77)])).unwrap();
    assert_eq!(kv.sets.load(Ordering::SeqCst), sets, "an ID that was not there writes nothing");
}

// spec: EXT-414
#[test]
fn ext_414_two_writes_at_once_under_the_one_lock_lose_neither_id() {
    // to fail: take the `lock` out of `record`
    let kv = Mem::default();
    let book = book();
    let ids: Vec<String> = (0..20).map(id).collect();
    current_thread().block_on(async {
        futures_util::future::join_all(ids.iter().map(|i| book.record(&kv, i))).await;
    });
    assert_eq!(current_thread().block_on(stored(&book, &kv, &ids)), ids);
}

// spec: EXT-414
#[test]
fn ext_414_the_id_never_reaches_the_content_of_an_event_or_the_calls_that_write_to_the_sdk() {
    // to fail: pass `tag.send_id` (or the `Tag`) to a function of `chat_send.rs`, or add a field for it to `Outgoing`
    let writes_to_the_sdk = include_str!("chat_send.rs");
    assert!(!writes_to_the_sdk.contains("send_id") && !writes_to_the_sdk.contains("Tag"), "chat_send.rs, which holds every call that writes to the SDK, knows no ID");
    let message = crate::model::Outgoing { body: "hi".into(), html: Some("<b>hi</b>".into()) };
    let shown = format!("{message:?}");
    assert!(!shown.contains("send_id"), "{shown}");
    // the ID is handed to the book alone, which writes it into the account's store and nowhere else
    let book_only = include_str!("chat_rt.rs").matches("tag.send_id.as_deref()").count();
    assert_eq!(book_only, 4, "send, send_in, edit and send_file give it to `stored_then` and to nothing else");
}
