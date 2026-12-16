//! What the window does for the forge add-on besides drawing its views: the prefix of `[[` that is another add-on's (EXT-024).

use crate::app::tests::test_app;
use crate::forge::ADDON;
use crate::link_prefix::{self, Listing, Source};
use std::sync::Arc;

struct Nothing;

impl Source for Nothing {
    fn list(&self, _typed: &str) -> Listing {
        Listing::default()
    }

    fn revision(&self) -> u64 {
        0
    }
}

// spec: EXT-024
#[test]
fn ext_024_a_prefix_that_is_another_add_ons_is_told_once_and_again_after_it_was_free() {
    let (mut app, _d) = test_app("forge-clash");
    let told = |app: &crate::app::ShaleApp| app.toasts.iter().filter(|(t, _)| t.contains("tqclash")).count();
    app.tell_link_clash();
    assert_eq!(told(&app), 0, "nothing is registered: nothing to tell");
    link_prefix::register("someone-else", "tqclash", None, Arc::new(Nothing));
    link_prefix::register(ADDON, "tqclash", None, Arc::new(Nothing));
    app.tell_link_clash();
    app.tell_link_clash();
    assert_eq!(told(&app), 1, "once, not in every frame");
    link_prefix::register(ADDON, "tqclash", Some("tqfree"), Arc::new(Nothing));
    app.tell_link_clash();
    assert_eq!(told(&app), 1, "the person chose another prefix: nothing more to tell");
    link_prefix::register(ADDON, "tqclash", None, Arc::new(Nothing));
    app.tell_link_clash();
    assert_eq!(told(&app), 2, "told again when it clashes again");
    link_prefix::unregister(ADDON);
    link_prefix::unregister("someone-else");
}
