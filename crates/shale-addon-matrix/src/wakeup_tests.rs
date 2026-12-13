//! The reasons to read the room list again (CHAT-325): events only, no timer.

use super::chat_rt::{list_wakeups, notified, Wakeups};
use futures_util::{FutureExt, StreamExt};
use std::sync::Arc;
use tokio::sync::Notify;

/// A channel as the stream of a source of wake-ups.
fn source() -> (tokio::sync::mpsc::UnboundedSender<()>, Wakeups<'static>) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    (tx, Box::pin(futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|()| ((), rx)) })))
}

// spec: CHAT-325
#[test]
fn the_room_list_is_read_again_only_for_a_reason_and_never_by_a_timer() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let keys = Arc::new(Notify::new());
        let (list, list_stream) = source();
        let stream = list_wakeups(vec![list_stream, Box::pin(notified(keys.clone()))]);
        futures_util::pin_mut!(stream);
        // nothing happened: the stream is pending, however often it is looked at and however long the wait is
        assert!(stream.next().now_or_never().is_none());
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(stream.next().now_or_never().is_none(), "no timer wakes the room list");
        // a change of the list
        list.send(()).unwrap();
        assert_eq!(stream.next().now_or_never(), Some(Some(())));
        assert!(stream.next().now_or_never().is_none());
        // keys that were saved while the list was being read are not lost
        keys.notify_one();
        assert_eq!(stream.next().now_or_never(), Some(Some(())));
        assert!(stream.next().now_or_never().is_none());
    });
}

// spec: PERF-026
#[test]
fn the_runtime_has_a_small_pool_for_blocking_work_that_starts_when_there_is_work() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let rt = super::runtime().unwrap();
    let (running, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    rt.block_on(async {
        let tasks: Vec<_> = (0..16)
            .map(|_| {
                let (running, most) = (running.clone(), most.clone());
                tokio::task::spawn_blocking(move || {
                    most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    running.fetch_sub(1, Ordering::SeqCst);
                })
            })
            .collect();
        for t in tasks {
            t.await.unwrap();
        }
    });
    let most = most.load(Ordering::SeqCst);
    assert!((1..=super::MAX_BLOCKING_THREADS).contains(&most), "at most {} blocking tasks run together, {most} did", super::MAX_BLOCKING_THREADS);
}
