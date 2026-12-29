//! Tests of the text on the key caps (KEY-088). They ask the layout (`chips::face`), not pixels.

use super::chips::{self, cap_size, Face};
use super::layout::{self, Cap};
use super::layouts::Layout;
use super::model::{Entry, Layer, Model, System};
use crate::keys::Keymap;
use eframe::egui::{self, Galley, Pos2, RawInput, Rect, Vec2};

/// The width of a key of the Keymap tab at the window width of the guide's pictures (1280), sidebars
/// hidden, as the app draws it.
const GUIDE_WIDTH: f32 = 1280.0;

struct Guide {
    ctx: egui::Context,
    u: f32,
}

impl Guide {
    fn new() -> Guide {
        let ctx = egui::Context::default();
        let u = crate::keymap_view::ui_tests::key_width(&ctx, GUIDE_WIDTH);
        Guide { ctx, u }
    }

    fn with_painter(&self, f: impl FnOnce(&egui::Painter)) {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(GUIDE_WIDTH, 800.0))), ..Default::default() };
        let mut f = Some(f);
        let mut out = self.ctx.run_ui(raw, |ui| {
            if let Some(f) = f.take() {
                f(ui.painter());
            }
        });
        out.textures_delta.clear();
    }

    fn key_rect(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(self.u, 1.02 * self.u))
    }
}

/// The text as it is drawn, row by row.
fn rows(g: &Galley) -> Vec<String> {
    g.rows.iter().map(|r| r.row.text()).collect()
}

/// An entry of the real model with another short name.
fn named(short: &str) -> Entry {
    let m = Model::new(&Keymap::for_os(false), System::Linux);
    let mut e = m.entries()[0].clone();
    e.short = short.to_string();
    e.sequence = false;
    e
}

/// Another action than `named`'s, with this short name.
fn other(short: &str) -> Entry {
    let m = Model::new(&Keymap::for_os(false), System::Linux);
    let first = m.entries()[0].label;
    let mut e = m.entries().iter().find(|e| e.label != first).expect("a second action").clone();
    e.short = short.to_string();
    e.sequence = false;
    e
}

/// Every key of every keyboard: the system, the layer, the layout and the shape, with what is written on it.
fn every_key(guide: &Guide, mut check: impl FnMut(&str, Rect, &[&Entry], &Face)) {
    guide.with_painter(|p| {
        for system in System::ALL {
            let km = Keymap::for_os(system.is_mac());
            for layout in Layout::ALL {
                let model = Model::with_layout(&km, system, layout);
                for iso in [false, true] {
                    let mut keys: Vec<(egui::Key, Vec2)> = layout::main_rows(iso, system)
                        .iter()
                        .chain(layout::nav_rows().iter())
                        .flatten()
                        .filter_map(|cap| match cap {
                            Cap::Key { key, .. } => Some((*key, cap_size(cap, guide.u))),
                            _ => None,
                        })
                        .collect();
                    keys.dedup_by_key(|k| k.0);
                    for bits in 0..16u8 {
                        let layer = Layer { ctrl: bits & 1 != 0, alt: bits & 2 != 0, shift: bits & 4 != 0, sup: bits & 8 != 0 };
                        for &(key, size) in &keys {
                            let rect = Rect::from_min_size(Pos2::ZERO, size);
                            let shown = model.at(layer, key);
                            let face = chips::face(p, rect, guide.u, &shown, model.reserved(layer, key), system);
                            let at = format!("{} {} {} iso={iso} {}", system.label(), layer.name(system), layout.id(), key.name());
                            check(&at, rect, &shown, &face);
                        }
                    }
                }
            }
        }
    });
}

// spec: KEY-088
#[test]
fn key_088_a_key_with_one_chip_wraps_the_name_onto_two_lines() {
    let guide = Guide::new();
    let (u, rect) = (guide.u, guide.key_rect());
    guide.with_painter(|p| {
        let long = named("Next file list");
        let face = chips::face(p, rect, u, &[&long], None, System::Linux);
        let chip = &face.chips[0];
        assert_eq!(chip.text.rows.len(), 2, "{:?}", rows(&chip.text));
        assert!(!chip.text.elided, "both lines hold it: {:?}", rows(&chip.text));
        assert!((chip.rect.height() - 0.57 * u).abs() < 0.01, "the height of both rows");
        let short = named("Save");
        let face = chips::face(p, rect, u, &[&short], None, System::Linux);
        assert_eq!(face.chips[0].text.rows.len(), 1);
        assert!((face.chips[0].rect.height() - 0.27 * u).abs() < 0.01, "one line stays one line high");
    });
}

// spec: KEY-088
#[test]
fn key_088_a_name_that_does_not_fit_ends_in_an_ellipsis_inside_its_chip() {
    let guide = Guide::new();
    let (u, rect) = (guide.u, guide.key_rect());
    guide.with_painter(|p| {
        let (long, second) = (named("Supercalifragilistic expialidocious action name"), other("Another name that is far too long"));
        for list in [vec![&long], vec![&long, &second]] {
            let face = chips::face(p, rect, u, &list, None, System::Linux);
            assert_eq!(face.chips.len(), list.len());
            for chip in &face.chips {
                let drawn = rows(&chip.text);
                assert!(chip.text.elided && drawn.last().is_some_and(|r| r.ends_with('…')), "{drawn:?}");
                assert!(chip.text_at().x + chip.text.size().x <= chip.rect.right(), "{drawn:?}");
                assert!(chip.text.size().y <= chip.rect.height() + 0.5, "{drawn:?}");
            }
        }
        // two chips: a name a little too long gets a smaller font before anything is left out
        let width = rect.width() - 0.12 * u - 7.0;
        let name = (1..40).map(|n| "n".repeat(n)).find(|t| chips::lay_out(p, t, 0.2 * u, width, 1).elided).expect("a name too long for the normal font");
        let (first, second) = (named(&name), other("Save"));
        let face = chips::face(p, rect, u, &[&first, &second], None, System::Linux);
        assert_eq!(rows(&face.chips[0].text), [name], "smaller, not cut");
    });
}

// spec: KEY-088
#[test]
fn key_088_the_name_of_what_keeps_a_key_takes_two_lines_and_then_ends_in_an_ellipsis() {
    let guide = Guide::new();
    let (u, rect) = (guide.u, guide.key_rect());
    guide.with_painter(|p| {
        let face = chips::face(p, rect, u, &[], Some("Desktop (Meta / Super + any key)"), System::Linux);
        let (at, text) = face.reserved.expect("the label of the system");
        let drawn = rows(&text);
        assert_eq!(drawn.len(), 2, "{drawn:?}");
        assert!(drawn[1].ends_with('…'), "{drawn:?}");
        assert!(rect.contains_rect(at), "{at:?} {drawn:?}");
    });
}

// spec: KEY-088
#[test]
fn key_088_two_chips_of_a_key_read_differently_as_drawn_on_every_keyboard() {
    let guide = Guide::new();
    let mut same = std::collections::BTreeSet::new();
    every_key(&guide, |at, _, _, face| {
        if let [a, b] = &face.chips[..] {
            if rows(&a.text) == rows(&b.text) {
                same.insert(format!("{:?}: {} ({}) / {} ({}) e.g. {}", rows(&a.text), a.entry.label, a.entry.scope.label(), b.entry.label, b.entry.scope.label(), &at[..at.find(' ').unwrap_or(0)]));
            }
        }
    });
    assert!(same.is_empty(), "{same:#?}");
}

// spec: KEY-088
#[test]
fn key_088_no_row_on_any_key_ends_inside_a_word() {
    let guide = Guide::new();
    let mut bad = std::collections::BTreeSet::new();
    every_key(&guide, |_, _, _, face| {
        let texts = face.chips.iter().map(|c| &c.text).chain(face.reserved.iter().map(|r| &r.1));
        for text in texts {
            if chips::breaks_a_word(text) {
                bad.insert(rows(text).join("/"));
            }
        }
    });
    assert!(bad.is_empty(), "{bad:?}");
}

// spec: KEY-088
#[test]
fn key_088_no_text_of_a_key_leaves_it_or_covers_another() {
    let guide = Guide::new();
    let mut bad = std::collections::BTreeSet::new();
    let mut with_more = 0;
    every_key(&guide, |at, key, _, face| {
        with_more += usize::from(face.more.is_some());
        for chip in &face.chips {
            let text = Rect::from_min_size(chip.text_at(), chip.text.size());
            if !key.contains_rect(chip.rect) || text.right() > chip.rect.right() || text.height() > chip.rect.height() + 0.5 {
                bad.insert(format!("{at}: chip {:?}", rows(&chip.text)));
            }
            for (what, placed) in [("mark", &face.mark), ("+n", &face.more)] {
                if placed.as_ref().is_some_and(|(r, _)| r.intersects(chip.rect)) {
                    bad.insert(format!("{at}: {what} covers {:?}", rows(&chip.text)));
                }
            }
        }
        if let Some((r, text)) = &face.reserved {
            if !key.contains_rect(*r) {
                bad.insert(format!("{at}: {:?}", rows(text)));
            }
        }
    });
    assert!(with_more > 0, "some key has a third action");
    assert!(bad.is_empty(), "{} bad, e.g. {:#?}", bad.len(), bad.iter().take(12).collect::<Vec<_>>());
}
