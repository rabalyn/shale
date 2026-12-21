//! The registry of the chips of web addresses (FRG-206): what is asked of the decorators, and that an address nobody knows has none. The registry is one per process: each
//! test knows addresses of a host of its own.

use crate::link_chip::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Knows the addresses that hold `host`, and counts how often it is asked.
struct Stub {
    host: &'static str,
    word: &'static str,
    asked: AtomicUsize,
}

impl Stub {
    fn new(host: &'static str, word: &'static str) -> Arc<Stub> {
        Arc::new(Stub { host, word, asked: AtomicUsize::new(0) })
    }
}

impl Decorator for Stub {
    fn chip(&self, url: &str) -> Option<Chip> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        url.contains(self.host).then(|| Chip { icon: "●", bare: self.word.to_string(), tone: Tone::Good })
    }

    fn card(&self, url: &str) -> Vec<String> {
        if url.contains(self.host) {
            vec![self.word.to_string(), "second line".to_string()]
        } else {
            Vec::new()
        }
    }
}

// spec: EXT-316, FRG-206
#[test]
fn frg_206_a_registered_decorator_gives_the_chip_and_the_card_of_the_addresses_it_knows_and_no_other_address_has_one() {
    this_is_the_window();
    let stub = Stub::new("chiptest-one.example", "first");
    register("chip-test-one", stub.clone());
    let url = "https://chiptest-one.example.test/ada/shale/issues/1";
    assert_eq!(chip(url), Some(Chip { icon: "●", bare: "first".into(), tone: Tone::Good }));
    assert_eq!(card(url), ["first", "second line"]);
    assert_eq!(chip("https://elsewhere.example.test/x"), None, "a link of anything else is the plain link of today");
    assert!(card("https://elsewhere.example.test/x").is_empty());
    assert!(stub.asked.load(Ordering::Relaxed) >= 2);
    unregister("chip-test-one");
    assert_eq!(chip(url), None, "an add-on that is switched off draws no chip");
    assert!(card(url).is_empty());
}

// spec: FRG-206
#[test]
fn frg_206_registering_again_replaces_the_decorator_of_the_add_on_and_the_first_that_knows_the_address_answers() {
    this_is_the_window();
    register("chip-test-two", Stub::new("chiptest-two.example", "old"));
    let url = "https://chiptest-two.example.test/o/n/pull/2";
    assert_eq!(chip(url).map(|c| c.bare), Some("old".to_string()));
    register("chip-test-two", Stub::new("chiptest-two.example", "new"));
    assert_eq!(chip(url).map(|c| c.bare), Some("new".to_string()), "one decorator for an add-on");
    register("chip-test-three", Stub::new("chiptest-two.example", "other add-on"));
    assert_eq!(chip(url).map(|c| c.bare), Some("new".to_string()), "the add-on that registered first");
    assert_eq!(card(url)[0], "new");
    unregister("chip-test-two");
    assert_eq!(chip(url).map(|c| c.bare), Some("other add-on".to_string()), "taking one back leaves the other");
    unregister("chip-test-three");
    unregister("chip-test-three");
    assert_eq!(chip(url), None);
}

// spec: FRG-206
#[test]
fn frg_206_a_thread_that_does_not_draw_the_window_gets_no_chip_so_what_leaves_the_app_is_the_same() {
    register("chip-test-export", Stub::new("chiptest-export.example", "chip"));
    let url = "https://chiptest-export.example.test/ada/shale/issues/3";
    assert_eq!((chip(url), card(url)), (None, Vec::new()), "this thread was not marked as the window's");
    this_is_the_window();
    assert!(chip(url).is_some() && !card(url).is_empty());
    // the export to PDF or TeX runs on a job of its own
    let (other_chip, other_card) = std::thread::spawn(move || (chip(url), card(url))).join().unwrap();
    assert_eq!((other_chip, other_card), (None, Vec::new()));
    unregister("chip-test-export");
}
