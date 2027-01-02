//! The window of the bell: where it stands, how it is made larger and smaller, and its keys.
// spec: NOTIF-026

use super::popup::{fit, grips, place, DEFAULT_HEIGHT, DEFAULT_WIDTH, MIN_HEIGHT, MIN_WIDTH};
use super::tests::{inc, window};
use crate::app::ShaleApp;
use crate::ui_test_support::Headless;
use eframe::egui::{self, Event, Key, Modifiers, Pos2, Rect, Vec2};

fn bell_at(x: f32) -> Rect {
    Rect::from_min_size(Pos2::new(x, 870.0), Vec2::splat(16.0))
}

fn screen(width: f32) -> Rect {
    Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 900.0))
}

#[test]
fn notif_026_the_window_stands_above_the_bell_and_stays_inside_the_window() {
    let size = Vec2::new(360.0, 460.0);
    for x in [6.0, 700.0] {
        let r = place(size, bell_at(x), screen(1500.0));
        assert_eq!((r.min.x, r.max.y), (x, 866.0), "left edge at the bell, right above it");
        assert_eq!(grips(1)[1].x, 1);
    }
    // at the right end of the bar it moves left only as far as needed
    let r = place(size, bell_at(1470.0), screen(1500.0));
    assert_eq!((r.max.x, r.width()), (1496.0, 360.0));
    // a narrow window: the size is fitted, and the window stays inside
    let narrow = screen(300.0);
    let fitted = fit(Vec2::new(900.0, 2000.0), bell_at(250.0), narrow);
    assert_eq!(fitted, Vec2::new(292.0, 862.0));
    assert!(narrow.contains_rect(place(fitted, bell_at(250.0), narrow)));
    // never less than the buttons and one entry need
    assert_eq!(fit(Vec2::ZERO, bell_at(6.0), screen(1500.0)), Vec2::new(MIN_WIDTH, MIN_HEIGHT));
}

struct Shown {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

fn open(tag: &str, entries: usize) -> Shown {
    let (mut app, mut hl, dir, _) = window(tag, &[("Rent.md", "# Rent\n")]);
    for i in 0..entries {
        app.notify_post(inc("Rent", &format!("entry {i}"), &format!("k{i}")));
    }
    app.notify.banners.clear();
    app.notify.popup_open = true;
    hl.frames(&mut app, 4);
    Shown { app, hl, _dir: dir }
}

impl Shown {
    fn rect(&self) -> Rect {
        self.hl.ctx().memory(|m| m.area_rect(egui::Id::unique("notify-popup"))).expect("the window of the bell")
    }

    fn size(&self) -> (u32, u32) {
        (self.app.cfg.notifications.popup_width, self.app.cfg.notifications.popup_height)
    }

    /// Drags from `from` by `by` and lets go.
    fn drag(&mut self, from: Pos2, by: Vec2) {
        self.hl.press_and_move(&mut self.app, from, &Headless::steps(from, from + by, 6));
        self.hl.release(&mut self.app, from + by);
    }

    /// The side edge that is away from the bell, and which way is outward there.
    fn side(&self) -> (f32, f32) {
        let (r, bell) = (self.rect(), self.app.notify.bell.unwrap());
        if r.min.x < bell.min.x - 0.5 {
            (r.min.x, -1.0)
        } else {
            (r.max.x, 1.0)
        }
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.hl.frame(&mut self.app, vec![event(true)]);
        self.hl.frame(&mut self.app, vec![event(false)]);
        self.hl.frames(&mut self.app, 2);
    }
}

#[test]
fn notif_026_the_edges_and_the_corner_resize_the_window_and_the_size_is_kept() {
    let mut w = open("popup-drag", 30);
    let r = w.rect();
    assert_eq!(w.size(), (DEFAULT_WIDTH, DEFAULT_HEIGHT));
    let bell = w.app.notify.bell.unwrap();
    assert!((r.max.y - (bell.min.y - 4.0)).abs() < 2.0 && r.max.x <= 1500.0, "above the bell: {r:?} {bell:?}");
    assert!((r.width() - 360.0).abs() < 2.0 && (r.height() - 460.0).abs() < 2.0, "{r:?}");
    w.drag(Pos2::new(r.center().x, r.min.y), Vec2::new(0.0, -100.0));
    assert_eq!(w.size(), (360, 560), "the top edge");
    let (x, out) = w.side();
    w.drag(Pos2::new(x, w.rect().center().y), Vec2::new(80.0 * out, 0.0));
    assert_eq!(w.size(), (440, 560), "the side edge");
    let (x, out) = w.side();
    w.drag(Pos2::new(x, w.rect().min.y), Vec2::new(-40.0 * out, 60.0));
    assert_eq!(w.size(), (400, 500), "the corner");
    assert!(w.app.notify.popup_open, "a click on an edge is not a click outside");
    let (x, out) = w.side();
    w.drag(Pos2::new(x, w.rect().min.y), Vec2::new(-2000.0 * out, 2000.0));
    assert_eq!(w.size(), (MIN_WIDTH as u32, MIN_HEIGHT as u32), "the least");
    assert!(w.rect().height() <= MIN_HEIGHT + 2.0, "the content fits the least size: {:?}", w.rect());
    let text = toml::to_string(&w.app.cfg.notifications).unwrap();
    let back: crate::notify::NotifyConfig = toml::from_str(&text).unwrap();
    assert_eq!((back.popup_width, back.popup_height), w.size(), "kept in the settings");
    let (x, _) = w.side();
    let corner = Pos2::new(x, w.rect().min.y);
    w.hl.click(&mut w.app, corner, egui::PointerButton::Primary);
    w.hl.click(&mut w.app, corner, egui::PointerButton::Primary);
    assert_eq!(w.size(), (DEFAULT_WIDTH, DEFAULT_HEIGHT), "a double click on the corner");
}

#[test]
fn notif_026_a_smaller_window_fits_the_kept_size_and_a_click_outside_closes() {
    let mut w = open("popup-small", 3);
    (w.app.cfg.notifications.popup_width, w.app.cfg.notifications.popup_height) = (900, 2000);
    w.hl.set_size(Vec2::new(700.0, 500.0));
    w.hl.frames(&mut w.app, 4);
    assert!(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 500.0)).contains_rect(w.rect()), "{:?}", w.rect());
    assert_eq!(w.size(), (900, 2000), "the kept size is not changed by fitting");
    w.hl.set_size(Vec2::new(1500.0, 900.0));
    (w.app.cfg.notifications.popup_width, w.app.cfg.notifications.popup_height) = (DEFAULT_WIDTH, DEFAULT_HEIGHT);
    w.hl.frames(&mut w.app, 4);
    w.hl.click(&mut w.app, Pos2::new(100.0, 100.0), egui::PointerButton::Primary);
    assert!(!w.app.notify.popup_open);
}

#[test]
fn notif_026_the_keys_open_the_window_choose_an_entry_and_resize_it() {
    let (mut app, mut hl, dir, _) = window("popup-keys", &[("Rent.md", "# Rent\n\nx\n\ny\n")]);
    app.notify_post(inc("Rent", "older", "a"));
    app.notify_post(inc("Rent", "newer", "b"));
    hl.frames(&mut app, 2);
    let mut w = Shown { app, hl, _dir: dir };
    let open = Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE };
    // the keyboard is in the sidebar's search box before
    w.key(open, Key::F);
    let before = w.hl.ctx().memory(|m| m.focused());
    assert!(before.is_some());
    w.key(open, Key::H);
    assert!(w.app.notify.popup_open);
    w.key(Modifiers::SHIFT, Key::ArrowUp);
    w.key(Modifiers::SHIFT, Key::ArrowRight);
    assert_eq!(w.size(), (DEFAULT_WIDTH + 20, DEFAULT_HEIGHT + 20));
    w.key(Modifiers::SHIFT, Key::Home);
    assert_eq!(w.size(), (DEFAULT_WIDTH, DEFAULT_HEIGHT));
    w.key(Modifiers::NONE, Key::Escape);
    assert!(!w.app.notify.popup_open);
    assert_eq!(w.hl.ctx().memory(|m| m.focused()), before, "the keyboard goes back");
    w.key(open, Key::H);
    w.key(Modifiers::NONE, Key::ArrowDown);
    w.key(Modifiers::NONE, Key::Enter);
    assert!(!w.app.notify.popup_open, "Enter opens the chosen entry");
    let read: Vec<(bool, Option<String>)> = w.app.notify.entries().map(|e| (e.read, e.title.clone())).collect();
    assert_eq!(read, vec![(false, Some("newer".into())), (true, Some("older".into()))]);
}

#[test]
fn notif_026_the_outline_of_the_chosen_entry_is_drawn_whole() {
    let mut w = open("popup-outline", 30);
    w.app.notify.popup_open = false;
    w.hl.frames(&mut w.app, 2);
    w.key(Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE }, Key::H);
    // the first entry, then one that the list has to be scrolled to
    for steps in [0, 20] {
        for _ in 0..steps {
            w.key(Modifiers::NONE, Key::ArrowDown);
        }
        w.hl.frames(&mut w.app, 4);
        let out = w.hl.frame(&mut w.app, vec![]);
        let accent = crate::theme::palette().accent;
        let outlines: Vec<(Rect, Rect)> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r) if r.stroke.color == accent && r.stroke_kind == egui::StrokeKind::Outside && r.stroke.width == 1.0 => Some((c.shape.visual_bounding_rect(), c.clip_rect)),
                _ => None,
            })
            .collect();
        assert_eq!(outlines.len(), 1, "one chosen entry: {outlines:?}");
        let (outline, clip) = outlines[0];
        assert!(clip.contains_rect(outline), "after {steps} steps the outline {outline:?} is cut by {clip:?}");
    }
}
