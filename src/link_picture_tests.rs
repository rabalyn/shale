use super::*;
use std::sync::mpsc;
use std::time::Duration;

fn key(n: usize) -> Key {
    Key { addon: "shop".into(), account: "a1".into(), url: format!("https://box.example.org/p/{n}") }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::new_rgb8(width, height).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

/// Draws `key` once and takes what is due.
fn ask(store: &Pictures, ctx: &egui::Context, key: &Key) -> Vec<(Key, u64)> {
    store.want(ctx, key, At::Row, 1000);
    store.take_due(|_, _| true)
}

/// Hands an answer over and waits until it is there.
fn answer(store: &Pictures, key: &Key, number: u64, result: Result<Vec<u8>, Refused>) {
    let (tx, rx) = mpsc::channel();
    let asked = store.lock().awaited(key, number).is_some();
    store.answered(key, number, result, 1000, move || {
        let _ = tx.send(());
    });
    if asked {
        rx.recv_timeout(Duration::from_secs(60)).expect("the answer is taken in");
    }
}

fn here(store: &Pictures, ctx: &egui::Context, key: &Key) -> Option<[usize; 2]> {
    match store.want(ctx, key, At::Row, 1000) {
        Shown::Here(texture) => Some(texture.size()),
        _ => None,
    }
}

fn nothing(store: &Pictures, ctx: &egui::Context, key: &Key, now: i64) -> bool {
    matches!(store.want(ctx, key, At::Row, now), Shown::Nothing)
}

// spec: EXT-458
#[test]
fn ext_458_at_most_two_are_out_for_one_add_on_and_one_that_is_there_is_not_asked_again() {
    let (store, ctx) = (Pictures::default(), egui::Context::default());
    for n in 0..5 {
        assert!(matches!(store.want(&ctx, &key(n), At::Row, 1000), Shown::Space));
    }
    let due = store.take_due(|_, _| true);
    assert_eq!(due.iter().map(|d| d.0.clone()).collect::<Vec<_>>(), [key(0), key(1)]);
    for n in 0..5 {
        store.want(&ctx, &key(n), At::Row, 1000);
    }
    assert!(store.take_due(|_, _| true).is_empty(), "two are out");
    answer(&store, &key(0), due[0].1, Ok(png(8, 8)));
    for n in 0..5 {
        store.want(&ctx, &key(n), At::Row, 1000);
    }
    let next = store.take_due(|_, _| true);
    assert_eq!(next.iter().map(|d| d.0.clone()).collect::<Vec<_>>(), [key(2)]);
    assert_eq!(here(&store, &ctx, &key(0)), Some([8, 8]));
    assert!(store.take_due(|_, _| true).is_empty());
}

// spec: EXT-458
#[test]
fn ext_458_a_wish_that_the_window_does_not_allow_is_dropped_until_it_is_drawn_again() {
    let (store, ctx) = (Pictures::default(), egui::Context::default());
    store.want(&ctx, &key(1), At::Row, 1000);
    store.want(&ctx, &key(2), At::Card, 1000);
    let due = store.take_due(|_, at| at == At::Card);
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].0, key(2));
    assert!(store.take_due(|_, _| true).is_empty(), "the row is not wished for any more");
}

// spec: EXT-458
#[test]
fn ext_458_a_failed_picture_is_asked_again_after_five_minutes_at_the_earliest() {
    let (store, ctx) = (Pictures::default(), egui::Context::default());
    let due = ask(&store, &ctx, &key(1));
    answer(&store, &key(1), due[0].1, Err(Refused::Failed));
    assert!(nothing(&store, &ctx, &key(1), 1000 + RETRY_SECS - 1));
    assert!(store.take_due(|_, _| true).is_empty());
    assert!(nothing(&store, &ctx, &key(1), 1000 + RETRY_SECS));
    assert_eq!(store.take_due(|_, _| true).len(), 1);
}

// spec: EXT-458
#[test]
fn ext_458_a_key_that_may_not_ends_the_requests_of_its_account_until_it_is_forgotten() {
    let (store, ctx) = (Pictures::default(), egui::Context::default());
    let due = ask(&store, &ctx, &key(1));
    answer(&store, &key(1), due[0].1, Err(Refused::Forbidden));
    let other = Key { account: "a2".into(), ..key(1) };
    assert!(nothing(&store, &ctx, &key(2), 1000));
    assert!(ask(&store, &ctx, &key(2)).is_empty());
    assert_eq!(ask(&store, &ctx, &other).len(), 1);
    store.forget_account("shop", "a1");
    assert_eq!(ask(&store, &ctx, &key(2)).len(), 1);
}

// spec: EXT-459
#[test]
fn ext_459_the_one_more_than_the_most_pushes_out_the_one_least_recently_used() {
    let (store, ctx) = (Pictures::default(), egui::Context::default());
    for n in 0..MAX_PICTURES {
        let due = ask(&store, &ctx, &key(n));
        answer(&store, &key(n), due[0].1, Ok(png(4, 4)));
    }
    // used again: the second is now the oldest
    assert!(here(&store, &ctx, &key(0)).is_some());
    let due = ask(&store, &ctx, &key(MAX_PICTURES));
    assert_eq!(due.len(), 1);
    assert!(here(&store, &ctx, &key(0)).is_some());
    assert!(matches!(store.want(&ctx, &key(1), At::Row, 1000), Shown::Space), "pushed out");
    assert!(here(&store, &ctx, &key(2)).is_some());
}

// spec: EXT-459
#[test]
fn ext_459_an_answer_for_a_forgotten_request_is_dropped() {
    let (store, ctx) = (Pictures::default(), egui::Context::default());
    let forgets: [fn(&Pictures); 3] = [|s| s.forget_account("shop", "a1"), |s| s.forget_addon("shop"), |s| s.clear()];
    for forget in forgets {
        let old = ask(&store, &ctx, &key(1))[0].1;
        forget(&store);
        answer(&store, &key(1), old, Ok(png(4, 4)));
        assert!(matches!(store.want(&ctx, &key(1), At::Row, 1000), Shown::Space));
        // asked anew under another number: the old answer still is dropped
        let new = store.take_due(|_, _| true)[0].1;
        assert_ne!(old, new);
        answer(&store, &key(1), old, Ok(png(4, 4)));
        assert_eq!(here(&store, &ctx, &key(1)), None);
        store.clear();
    }
}

// spec: EXT-459
#[test]
fn ext_459_what_is_no_picture_or_too_large_leaves_no_picture_and_a_large_one_is_shrunk() {
    let (store, ctx) = (Pictures::default(), egui::Context::default());
    let too_long = vec![0; MAX_LINK_PICTURE + 1];
    let side = MAX_LINK_PICTURE_SIDE + 1;
    for (n, bytes) in [b"<html>".to_vec(), Vec::new(), too_long, png(side, 1)].into_iter().enumerate() {
        let due = ask(&store, &ctx, &key(n));
        answer(&store, &key(n), due[0].1, Ok(bytes));
        assert!(nothing(&store, &ctx, &key(n), 1000), "{n}");
    }
    let due = ask(&store, &ctx, &key(10));
    answer(&store, &key(10), due[0].1, Ok(png(1024, 256)));
    assert_eq!(here(&store, &ctx, &key(10)), Some([512, 128]));
}
