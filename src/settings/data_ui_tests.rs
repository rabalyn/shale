//! Settings → Data → Connections (SEC-077), driven through the whole window with real clicks: the section shows the local
//! connection log newest first, and Clear asks before it deletes.

use crate::app::{Options, SettingsTab, ShaleApp};
use crate::connlog::{self, Line, Verdict};
use crate::ui_test_support::Headless;
use eframe::egui::{Pos2, PointerButton};
use std::path::Path;
use std::time::Duration;

struct W {
    app: ShaleApp,
    hl: Headless,
    _place: connlog::testing::Scoped,
    _dir: test_dir::TestDir,
}

fn record(who: &str, host: &str, port: u16, verdict: Verdict) {
    connlog::record(&Line { who, host, port, verdict, sent: 2048, received: 0, duration: Duration::from_millis(85) });
}

impl W {
    fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("data-settings-{tag}"));
        let place = connlog::testing::scoped(&dir.join("connections.log"));
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n").unwrap();
        record("caldav/dav.example", "dav.example", 443, Verdict::Allowed);
        record("matrix/me", "evil.example", 8448, Verdict::Refused("it is not on the list".into()));
        record("addon/mail/work", "slow.example", 993, Verdict::Closed("too many bytes".into()));
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.cursor_blink = false;
        app.open(Path::new("Welcome.md"), false);
        let mut hl = Headless::new();
        hl.set_size(eframe::egui::Vec2::new(1500.0, 1800.0));
        hl.frames(&mut app, 4);
        app.open_settings(SettingsTab::Data);
        hl.frames(&mut app, 4);
        W { app, hl, _place: place, _dir: dir }
    }

    /// Where a painted text that contains `part` is, if it is.
    fn at(&mut self, part: &str) -> Option<Pos2> {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().find(|(t, _)| t.contains(part)).map(|(_, p)| *p)
    }

    fn click(&mut self, part: &str) {
        let at = self.at(part).unwrap_or_else(|| panic!("no text with {part:?} painted: {:?}", self.hl.text));
        self.hl.click(&mut self.app, at + eframe::egui::vec2(6.0, 6.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: SEC-077
#[test]
fn sec_077_the_connections_section_shows_the_log_newest_first() {
    let mut w = W::new("shows");
    assert!(w.at("Connections").is_some(), "the section is there: {:?}", w.hl.text);
    assert!(w.at("caldav/dav.example").is_none(), "closed, it shows no line");
    w.click("Connections");
    let (dav, evil, slow) = (w.at("caldav/dav.example"), w.at("evil.example"), w.at("slow.example"));
    let (dav, evil, slow) = (dav.expect("allowed line"), evil.expect("refused line"), slow.expect("closed line"));
    assert!(slow.y < evil.y && evil.y < dav.y, "newest first: {slow:?} {evil:?} {dav:?}");
    let row = |part: &str| w.hl.text.iter().find(|(t, _)| t.contains(part)).unwrap().0.clone();
    assert!(row("dav.example:443").contains("allowed") && row("dav.example:443").contains("2.0 KB sent"), "{}", row("dav.example:443"));
    assert!(row("evil.example:8448").contains("refused: it is not on the list"));
    assert!(row("slow.example:993").contains("closed: too many bytes") && row("slow.example:993").contains("85 ms"));
}

// spec: SEC-077
#[test]
fn sec_077_clear_asks_first_and_then_deletes_the_log() {
    let mut w = W::new("clear");
    w.click("Connections");
    assert_eq!(connlog::read().len(), 3);
    // Clear only asks
    w.click("Clear");
    assert!(w.at("This cannot be undone").is_some(), "the question is shown: {:?}", w.hl.text);
    assert_eq!(connlog::read().len(), 3, "nothing is deleted by the first click");
    // Cancel leaves the log as it is
    w.click("Cancel");
    assert!(w.at("This cannot be undone").is_none());
    assert!(w.at("slow.example").is_some() && connlog::read().len() == 3);
    // the second question is answered with yes
    w.click("Clear");
    w.click("Yes, clear it");
    assert!(connlog::read().is_empty(), "the log is gone");
    assert!(w.at("No connection has been logged").is_some(), "{:?}", w.hl.text);
    assert!(w.at("slow.example").is_none() && w.at("This cannot be undone").is_none());
}
