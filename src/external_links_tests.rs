//! The external links of the outgoing-links panel (LINK-095) through the whole window.

use crate::app::RightPanel;
use crate::sidebar::Item;
use crate::sidebar_tests::W;
use std::sync::{Arc, Mutex};

// spec: LINK-095
#[test]
fn link_095_the_panel_counts_the_external_links_and_a_click_opens_one() {
    let opened: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = opened.clone();
    let _browser = crate::opener::install_test_browser(Box::new(move |url| seen.lock().unwrap().push(url.to_string())));
    let hub = "[Anna's page](https://anna.example/page) and https://ben.example\n".to_string();
    let mut w = W::with_files("external-links", &[("Hub.md".to_string(), hub)]);
    w.app.cfg.show_right = true;
    w.app.side.layout.views = vec![crate::sidebar::View::new(vec![Item::Panel(RightPanel::Outgoing)], Item::Panel(RightPanel::Outgoing))];
    w.app.open(std::path::Path::new("Hub.md"), false);
    w.settle();
    // the break: leave the section out of `outgoing_panel`
    assert!(w.right_has("External links  2"), "{:?}", w.right_text());
    let at = w.right_nodes().into_iter().find(|(t, _)| t == "Anna's page").expect("the row of the link").1.center();
    w.click_at(at);
    w.settle();
    // the break: push no `Action::OpenUrl` for a clicked row
    assert_eq!(*opened.lock().unwrap(), ["https://anna.example/page"]);
}
