//! The menus of the toolbar and of the right-click menu, both opened in the whole window and compared as they are drawn
//! (EDIT-328, EDIT-332): names, order, what is typed, keys, and the picture in front of each name.

use super::{Fx, Silent};
use crate::callout::Kind;
use crate::format::Cmd;
use crate::i18n::tr;
use crate::keys::{Action, Keymap};
use crate::note_entries::lists::{Only, MEANT};
use crate::note_entries::row::{GAP, ICON};
use eframe::egui::{self, epaint::Shape, text::CCursor, Color32, FontFamily, PointerButton, Pos2, Rect, Vec2};
use std::collections::BTreeMap;

/// A primitive shape or a text that was painted.
#[derive(Clone)]
struct Piece {
    text: Option<(String, bool)>,
    shape: Shape,
    rect: Rect,
}

fn flatten(shape: &Shape, out: &mut Vec<Piece>) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| flatten(s, out)),
        Shape::Noop => {}
        Shape::Text(t) => {
            let text = t.galley.job.text.clone();
            let mono = t.galley.job.sections.first().is_some_and(|s| s.format.font_id.family == FontFamily::Monospace);
            out.push(Piece { text: Some((text, mono)), shape: shape.clone(), rect: t.visual_bounding_rect() });
        }
        s => out.push(Piece { text: None, shape: s.clone(), rect: s.visual_bounding_rect() }),
    }
}

fn pieces(fx: &mut Fx) -> Vec<Piece> {
    let mut out = vec![];
    fx.hl.frame(&mut fx.app, vec![]).shapes.iter().for_each(|c| flatten(&c.shape, &mut out));
    out
}

fn place(p: &Piece) -> String {
    let r = p.rect;
    format!("{:?} {:.0} {:.0} {:.0} {:.0}", p.text.as_ref().map(|t| &t.0), r.min.x, r.min.y, r.max.x, r.max.y)
}

/// What is painted now and was not before: a list that was opened. Only what lies within its frame.
fn opened(before: &[Piece], after: Vec<Piece>) -> Vec<Piece> {
    let old: std::collections::HashSet<String> = before.iter().map(place).collect();
    let new: Vec<Piece> = after.into_iter().filter(|p| !old.contains(&place(p))).collect();
    let frame = new.iter().filter(|p| matches!(p.shape, Shape::Rect(_))).map(|p| p.rect).max_by(|a, b| a.area().total_cmp(&b.area())).expect("a list was opened");
    let list: Vec<Piece> = new.into_iter().filter(|p| frame.contains(p.rect.center())).collect();
    for p in &list {
        assert!(p.text.is_none() || p.rect.right() <= frame.right() + 0.5, "{:?} sticks out of its list: {} past {}", p.text, p.rect.right(), frame.right());
    }
    list
}

/// The lines of a picture: what each one is (with its colours) and its points from the picture's own top left.
#[derive(Clone, Default)]
struct Drawing(Vec<(String, Vec<Pos2>)>);

impl Drawing {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The same lines in the same colours; the points may differ by the rounding of the place where they were painted.
impl PartialEq for Drawing {
    fn eq(&self, other: &Self) -> bool {
        let near = |a: &[Pos2], b: &[Pos2]| a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.distance(*q) <= 1.0);
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| a.0 == b.0 && near(&a.1, &b.1))
    }
}

impl Eq for Drawing {}

impl std::fmt::Debug for Drawing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (what, points) in &self.0 {
            write!(f, "[{what} {}]", points.first().map_or_else(String::new, |p| format!("{:.0},{:.0}", p.x, p.y)))?;
        }
        Ok(())
    }
}

fn outline(parts: &[&Piece]) -> Drawing {
    let mut lines: Vec<(String, Vec<Pos2>)> = parts
        .iter()
        .map(|p| match &p.shape {
            Shape::Path(s) => (format!("path {} {:?}", s.closed, s.stroke.color), s.points.clone()),
            Shape::LineSegment { points, stroke } => (format!("line {:?}", stroke.color), points.to_vec()),
            Shape::Circle(c) => (format!("circle {:.0} {:?} {:?}", c.radius, c.fill, c.stroke.color), vec![c.center]),
            Shape::Rect(r) => (format!("rect {:?} {:?}", r.fill, r.stroke.color), vec![r.rect.min, r.rect.max]),
            s => (format!("{:?}", std::mem::discriminant(s)), vec![]),
        })
        .collect();
    let origin = lines.iter().flat_map(|l| &l.1).fold(Pos2::new(f32::MAX, f32::MAX), |m, p| m.min(*p));
    lines.iter_mut().flat_map(|l| &mut l.1).for_each(|p| *p = (*p - origin).to_pos2());
    let key = |l: &(String, Vec<Pos2>)| (l.0.clone(), l.1.iter().map(|p| ((p.y / 3.0).round() as i32, (p.x / 3.0).round() as i32)).collect::<Vec<_>>());
    lines.sort_by_key(key);
    Drawing(lines)
}

/// The outline of what `paint` draws into a box of the size of an icon.
fn reference(paint: impl Fn(&egui::Painter, Rect)) -> Drawing {
    let ctx = egui::Context::default();
    let mut drawn = vec![];
    for wanted in [false, true] {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            if wanted {
                paint(&ui.ctx().layer_painter(egui::LayerId::background()), Rect::from_min_size(Pos2::new(40.0, 40.0), Vec2::splat(ICON)));
            }
        });
        out.textures_delta.clear();
        let mut all = vec![];
        out.shapes.iter().for_each(|c| flatten(&c.shape, &mut all));
        if wanted {
            drawn = all;
        }
    }
    outline(&drawn.iter().filter(|p| p.text.is_none() && p.rect.width() <= ICON + 2.0).collect::<Vec<_>>())
}

/// A row of an open list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    name: String,
    typed: String,
    key: String,
    picture: Drawing,
}

/// Where the parts of a row stand: the name and its picture for the room between the two, what is typed and the key for
/// their columns.
#[derive(Clone, Copy, Debug)]
struct Placed {
    name_left: f32,
    typed_left: Option<f32>,
    key_left: Option<f32>,
    picture: Option<Rect>,
}

/// Where a text was put: the column it starts in, whatever room its first letter leaves on its left.
fn column(p: &Piece) -> f32 {
    match &p.shape {
        Shape::Text(t) => t.pos.x,
        _ => p.rect.left(),
    }
}

fn rows(list: &[Piece]) -> Vec<(Row, Placed)> {
    let hints = [tr("menu-heading-section"), tr("menu-heading-one-deeper"), tr("menu-heading-one-higher")];
    let mut texts: Vec<&Piece> = list.iter().filter(|p| p.text.as_ref().is_some_and(|t| !t.0.trim().is_empty() && t.0 != "⏵")).collect();
    texts.sort_by(|a, b| a.rect.center().y.total_cmp(&b.rect.center().y));
    let mut lines: Vec<Vec<&Piece>> = vec![];
    for t in texts {
        match lines.last_mut() {
            Some(line) if (line[0].rect.center().y - t.rect.center().y).abs() < 9.0 => line.push(t),
            _ => lines.push(vec![t]),
        }
    }
    lines
        .into_iter()
        .map(|mut line| {
            line.sort_by(|a, b| a.rect.left().total_cmp(&b.rect.left()));
            let name = line[0];
            let text = |p: &Piece| p.text.clone().expect("a text");
            let typed_at = line[1..].iter().find(|p| text(p).1);
            let typed_left = typed_at.copied().map(column);
            let typed = typed_at.map_or_else(String::new, |p| text(p).0);
            let keys: Vec<&&Piece> = line[1..].iter().filter(|p| !text(p).1 && !hints.contains(&text(p).0)).collect();
            let key_left = keys.first().map(|p| column(p));
            let key = keys.iter().map(|p| text(p).0).collect::<Vec<_>>().join(" ");
            let y = name.rect.center().y;
            let parts: Vec<&Piece> = list.iter().filter(|p| p.text.is_none() && p.rect.width() <= ICON + 2.0 && p.rect.height() <= ICON + 2.0 && p.rect.right() <= name.rect.left() && (p.rect.center().y - y).abs() < 9.0).collect();
            let bounds = parts.iter().map(|p| p.rect).reduce(|a, b| a.union(b));
            let picture = outline(&parts);
            let row = Row { name: text(name).0.trim_start_matches("✓ ").to_string(), typed, key, picture };
            (row, Placed { name_left: name.rect.left(), typed_left, key_left, picture: bounds })
        })
        .collect()
}

/// Click at `at` and give what that opened.
fn open(fx: &mut Fx, at: Pos2, button: PointerButton) -> Vec<Piece> {
    let before = pieces(fx);
    fx.hl.click(&mut fx.app, at, button);
    fx.hl.frames(&mut fx.app, 4);
    opened(&before, pieces(fx))
}

/// The place of the text `text` in an open list: the lowest one, for in German the Insert of the right-click menu
/// reads like its Paste above it.
fn line_of(list: &[Piece], text: &str) -> Pos2 {
    let found = list.iter().filter(|p| p.text.as_ref().is_some_and(|t| t.0 == text));
    found.map(|p| p.rect.center()).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap_or_else(|| panic!("no {text:?} in {:?}", list.iter().filter_map(|p| p.text.as_ref()).collect::<Vec<_>>()))
}

fn close(fx: &mut Fx) {
    for _ in 0..3 {
        fx.hl.frame(&mut fx.app, vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        fx.hl.frames(&mut fx.app, 2);
    }
}

/// A button of the toolbar, then entries of the lists it opens: what the last one shows.
fn toolbar(fx: &mut Fx, button: &str, path: &[String]) -> Vec<Piece> {
    let at = fx.hl.find_label(&mut fx.app, button).center();
    let mut list = open(fx, at, PointerButton::Primary);
    for entry in path {
        list = open(fx, line_of(&list, entry), PointerButton::Primary);
    }
    list
}

/// The right-click menu on the note's first line, then entries of its lists.
fn menu(fx: &mut Fx, path: &[String]) -> Vec<Piece> {
    let (galley, pos) = fx.editor().last_layout().expect("the note was drawn");
    let at = pos + galley.pos_from_cursor(CCursor::new(fx.text().find("plain").expect("a word to click"))).center().to_vec2() + Vec2::new(2.0, 0.0);
    let mut list = open(fx, at, PointerButton::Secondary);
    for entry in path {
        list = open(fx, line_of(&list, entry), PointerButton::Primary);
    }
    list
}

/// The message ids of the entries that are meant to be in one of the two menus only.
fn meant(only: Only) -> Vec<String> {
    MEANT.iter().filter(|m| m.0 == only).flat_map(|m| m.1.split(", ")).filter(|id| !id.contains(' ')).map(tr).collect()
}

fn without(rows: Vec<(Row, Placed)>, names: &[String]) -> Vec<Row> {
    rows.into_iter().map(|r| r.0).filter(|r| !names.contains(&r.name)).collect()
}

const NOTE: &str = "---\nbibliography: refs.bib\n---\nA plain line of text.\n";

/// Every list of the toolbar against the same list of the right-click menu.
fn compare(fx: &mut Fx) -> BTreeMap<&'static str, Vec<Row>> {
    let (link, insert, more) = (tr("menu-link-to"), tr("menu-insert"), tr("toolbar-more"));
    let mut seen = BTreeMap::new();
    let mut same = |name: &'static str, toolbar: Vec<Row>, click: Vec<Row>| {
        assert!(!toolbar.is_empty(), "{name}: the toolbar's list is empty");
        assert_eq!(toolbar, click, "{name}: the toolbar (left) and the right-click menu (right)");
        seen.insert(name, toolbar);
    };

    let a = without(rows(&toolbar(fx, &link, &[])), &[]);
    close(fx);
    let b = without(rows(&menu(fx, std::slice::from_ref(&link))), &[]);
    close(fx);
    same("link", a, b);

    // the right-click list has the toolbar's buttons on top and the thesis bar's entries below
    let a = without(rows(&toolbar(fx, &insert, &[])), &[]);
    close(fx);
    let b = without(rows(&menu(fx, std::slice::from_ref(&insert))), &meant(Only::RightClick));
    close(fx);
    same("insert", a, b);

    let callout = [tr("menu-callout")];
    let a = without(rows(&toolbar(fx, &insert, &callout)), &[]);
    let a: Vec<Row> = a;
    close(fx);
    let b = without(rows(&menu(fx, &[insert.clone(), callout[0].clone()])), &[]);
    close(fx);
    same("callout", a, b);

    let a = without(rows(&toolbar(fx, &heading_tip_now(fx), &[])), &[]);
    close(fx);
    let b = without(rows(&menu(fx, &[insert.clone(), tr("menu-heading")])), &[]);
    close(fx);
    same("heading", a, b);

    // with no button chosen for the row, ⋯ holds them all, as rows
    let chosen = fx.app.cfg.toolbar_buttons.replace(vec![]);
    fx.hl.frames(&mut fx.app, 3);
    let all = rows(&toolbar(fx, &more, &[]));
    close(fx);
    fx.app.cfg.toolbar_buttons = chosen;
    fx.hl.frames(&mut fx.app, 3);
    let lists: Vec<String> = [Cmd::Bullet, Cmd::Numbered, Cmd::Task].map(|c| crate::note_entries::of(c).name).to_vec();
    let quote = crate::note_entries::of(Cmd::Quote).name;
    let mut elsewhere = meant(Only::Toolbar);
    elsewhere.extend([tr("menu-heading"), tr("menu-link-to"), insert.clone(), quote.clone()]);
    elsewhere.extend(lists.clone());
    let a: Vec<Row> = all.iter().map(|r| r.0.clone()).filter(|r| !elsewhere.contains(&r.name)).collect();
    let b = without(rows(&menu(fx, &[tr("menu-format")])), &[]);
    close(fx);
    same("format", a, b);
    let a: Vec<Row> = all.iter().map(|r| r.0.clone()).filter(|r| lists.contains(&r.name)).collect();
    let b = without(rows(&menu(fx, &[insert.clone(), tr("menu-list")])), &[]);
    close(fx);
    same("lists", a, b);
    let a: Vec<Row> = all.iter().map(|r| r.0.clone()).filter(|r| r.name == quote).collect();
    let b: Vec<Row> = rows(&menu(fx, std::slice::from_ref(&insert))).into_iter().map(|r| r.0).filter(|r| r.name == quote).map(|r| Row { picture: Drawing::default(), ..r }).collect();
    close(fx);
    same("quote", a, b);

    let thesis = [insert.clone(), tr("menu-thesis")];
    let a = without(rows(&toolbar(fx, "Insert a marker or a block of the thesis", &[])), &[]);
    close(fx);
    let asks = [tr("menu-citation"), tr("menu-reference"), tr("menu-label")];
    let b = without(rows(&menu(fx, &thesis)), &asks);
    close(fx);
    same("thesis", a, b);
    seen
}

fn heading_tip_now(fx: &Fx) -> String {
    let keys: Vec<_> = crate::note_entries::actions().filter_map(|a| fx.app.keymap.hint(a).map(|h| (a, h))).collect();
    crate::note_entries::headings().tooltip(&keys)
}

/// The colours of the palette of the toolbar and of the list of the right-click menu, and the name of "none".
fn colours(fx: &mut Fx, font: bool) {
    let (button, title, none) = if font { (tr("toolbar-font-colours"), tr("menu-font-colour"), tr("menu-default-colour")) } else { (tr("toolbar-highlight-colours"), tr("menu-highlight-colour"), tr("menu-no-highlight")) };
    let presets: Vec<[u8; 3]> = if font { fx.app.cfg.font_colours.clone() } else { fx.app.cfg.highlight_colours.clone() };
    let palette = toolbar(fx, &button, &[]);
    assert!(palette.iter().any(|p| p.text.as_ref().is_some_and(|t| t.0 == none)), "the palette has {none}");
    let swatches: Vec<Color32> = palette.iter().filter_map(|p| if let Shape::Rect(r) = &p.shape { Some(r.fill) } else { None }).collect();
    close(fx);
    let list = rows(&menu(fx, &[tr("menu-format"), title]));
    close(fx);
    let names: Vec<String> = list.iter().map(|r| r.0.name.clone()).collect();
    let mut wanted: Vec<String> = presets.iter().map(|c| crate::colour_tags::hex(*c)).collect();
    wanted.push(none.clone());
    assert_eq!(names, wanted, "the colours of the right-click menu, in the order of the palette");
    for (c, (row, _)) in presets.iter().zip(&list) {
        let colour = Color32::from_rgb(c[0], c[1], c[2]);
        assert!(swatches.contains(&colour), "the palette has a square of {}", row.name);
        assert!(row.picture.0.iter().any(|l| l.0.contains(&format!("{colour:?}"))), "{} has a square of its colour: {:?}", row.name, row.picture);
    }
    assert!(list.last().expect("none").0.picture.is_empty(), "none has no square");
}

/// The pictures the rows of the callouts and of the link sources have.
fn pictures_are_right(seen: &BTreeMap<&'static str, Vec<Row>>) {
    let callouts = &seen["callout"];
    assert_eq!(callouts.len(), Kind::BUILTIN.len());
    for (kind, row) in Kind::BUILTIN.into_iter().zip(callouts) {
        let colour = crate::callout::palette::tokens(&crate::theme::palette(), kind).bar;
        assert_eq!(row.name, kind.ui_label());
        assert_eq!(row.picture, reference(|p, r| crate::callout::icons::paint(p, r, kind, colour)), "the icon of {kind:?} in its bar colour");
    }
    let echo = seen["link"].iter().find(|r| r.name == "Echo").expect("the link source");
    assert_eq!(echo.picture, reference(|p, r| crate::layout::paint_named(p, r, "link", crate::theme::palette().text)), "the link source has its icon");
    assert_eq!(seen["link"].iter().filter(|r| !r.picture.is_empty()).count(), 1);
    let insert = seen["insert"].last().expect("what the link source inserts");
    assert_eq!(insert.name, INSERTS);
    assert_eq!(insert.picture, reference(|p, r| crate::layout::paint_named(p, r, "server", crate::theme::palette().text)), "with the icon it has for that");
    assert_eq!(seen["insert"].iter().filter(|r| !r.picture.is_empty()).count(), 1);
}

/// What the link source of [`register`] can insert.
const INSERTS: &str = "Picture from Echo";

fn register(owner: &str, prefix: &str) {
    crate::link_prefix::register(owner, crate::link_prefix::Shown { name: "Echo", icon: "link" }, prefix, None, std::sync::Arc::new(Silent));
    crate::link_prefix::offer_insert(owner, Some(crate::link_prefix::Shown { name: INSERTS, icon: "server" }));
}

// spec: EDIT-328, EDIT-332
#[test]
fn edit_332_the_menus_of_the_toolbar_and_of_the_right_click_have_the_same_rows_and_pictures() {
    let owner = "edit-332-english";
    register(owner, "tqpa");
    let mut fx = Fx::new("parity-en", NOTE);
    let seen = compare(&mut fx);
    pictures_are_right(&seen);
    colours(&mut fx, false);
    colours(&mut fx, true);
    let bold = seen["format"].iter().find(|r| r.name == tr("menu-bold")).expect("bold");
    assert_eq!((bold.typed.as_str(), bold.key.as_str()), ("**text**", "Alt+B"));
    assert_eq!(seen["link"].iter().find(|r| r.name == "Echo").map(|r| r.typed.as_str()), Some("[[tqpa "));
    let insert = seen["insert"].last().expect("what the source inserts");
    assert_eq!((insert.typed.as_str(), Some(insert.key.clone())), ("[[tqpa ", fx.app.keymap.hint(Action::LinkDownload)));
    crate::link_prefix::unregister(owner);
}

// spec: EDIT-328, EDIT-332
#[test]
fn edit_332_the_menus_stay_the_same_in_german_with_keys_rebound_and_unbound() {
    let owner = "edit-332-german";
    register(owner, "tqpb");
    let mut fx = Fx::new("parity-de", NOTE);
    fx.app.cfg.interface.language = "de".to_string();
    assert!(crate::i18n::select("de"));
    let mut saved = BTreeMap::new();
    saved.insert(Action::NoteBold.def().id.to_string(), vec!["Alt+Z".to_string()]);
    saved.insert(Action::NoteItalic.def().id.to_string(), vec![]);
    saved.insert(Action::NoteCallout.def().id.to_string(), vec!["Alt+G".to_string()]);
    saved.insert(Action::NoteTable.def().id.to_string(), vec![]);
    saved.insert(Action::LinkDownload.def().id.to_string(), vec!["Alt+Shift+Y".to_string()]);
    fx.app.keymap = Keymap::from_overrides_for(&saved, false);
    fx.hl.frames(&mut fx.app, 3);
    let seen = compare(&mut fx);
    pictures_are_right(&seen);
    let key = |list: &str, cmd: Cmd| seen[list].iter().find(|r| r.name == crate::note_entries::of(cmd).name).map(|r| r.key.clone());
    assert_eq!(key("format", Cmd::Bold).as_deref(), Some("Alt+Z"));
    assert_eq!(key("format", Cmd::Italic).as_deref(), Some(""));
    assert_eq!(key("insert", Cmd::Table).as_deref(), Some(""));
    assert_eq!(seen["insert"].last().map(|r| r.key.as_str()), fx.app.keymap.hint(Action::LinkDownload).as_deref(), "what the source inserts, with the new key");
    assert_eq!(tr("menu-bold"), "Fett", "the menus are in German");
    crate::i18n::select("en");
    crate::link_prefix::unregister(owner);
}

// spec: EDIT-332
#[test]
fn edit_332_the_room_between_a_picture_and_the_name_is_the_same_in_every_list_at_every_button_size() {
    let owner = "edit-332-room";
    register(owner, "tqpc");
    let mut fx = Fx::new("parity-room", NOTE);
    for size in [80, 100, 200] {
        fx.app.cfg.toolbar_size = size;
        fx.hl.frames(&mut fx.app, 3);
        let (link, insert) = (tr("menu-link-to"), tr("menu-insert"));
        let callout = vec![insert.clone(), tr("menu-callout")];
        let mut lists = vec![("toolbar callouts", rows(&toolbar(&mut fx, &insert, &[tr("menu-callout")])))];
        close(&mut fx);
        lists.push(("right-click callouts", rows(&menu(&mut fx, &callout))));
        close(&mut fx);
        lists.push(("toolbar links", rows(&toolbar(&mut fx, &link, &[]))));
        close(&mut fx);
        lists.push(("right-click links", rows(&menu(&mut fx, std::slice::from_ref(&link)))));
        close(&mut fx);
        lists.push(("toolbar inserts", rows(&toolbar(&mut fx, &insert, &[]))));
        close(&mut fx);
        lists.push(("right-click inserts", rows(&menu(&mut fx, std::slice::from_ref(&insert)))));
        close(&mut fx);
        lists.push(("right-click colours", rows(&menu(&mut fx, &[tr("menu-format"), tr("menu-highlight-colour")]))));
        close(&mut fx);
        for (name, list) in lists {
            let with: Vec<&Placed> = list.iter().map(|r| &r.1).filter(|p| p.picture.is_some()).collect();
            assert!(!with.is_empty(), "{name} at {size} %: there are pictures");
            for p in &with {
                let icon = p.picture.expect("a picture");
                assert!(p.name_left - icon.right() >= GAP - 1.0, "{name} at {size} %: {} between picture and name", p.name_left - icon.right());
                assert!((p.name_left - icon.center().x - (GAP + ICON / 2.0)).abs() <= 2.0, "{name} at {size} %: the picture's middle is {} left of the name", p.name_left - icon.center().x);
            }
            for r in &list {
                assert!((r.1.name_left - with[0].name_left).abs() <= 1.0, "{name} at {size} %: the names line up, {} at {}", r.0.name, r.1.name_left);
            }
        }
    }
    crate::link_prefix::unregister(owner);
}

/// The lists of both menus that have columns, those with a row that opens a list among them.
fn column_lists(fx: &mut Fx) -> Vec<(&'static str, Vec<(Row, Placed)>)> {
    let (link, insert) = (tr("menu-link-to"), tr("menu-insert"));
    let paths: [(&'static str, Vec<String>); 6] = [
        ("right-click links", vec![link.clone()]),
        ("right-click insert", vec![insert.clone()]),
        ("right-click format", vec![tr("menu-format")]),
        ("right-click headings", vec![insert.clone(), tr("menu-heading")]),
        ("right-click callouts", vec![insert.clone(), tr("menu-callout")]),
        ("right-click thesis", vec![insert.clone(), tr("menu-thesis")]),
    ];
    let mut lists = vec![];
    for (name, path) in paths {
        lists.push((name, rows(&menu(fx, &path))));
        close(fx);
    }
    lists.push(("toolbar links", rows(&toolbar(fx, &link, &[]))));
    close(fx);
    lists.push(("toolbar insert", rows(&toolbar(fx, &insert, &[]))));
    close(fx);
    lists.push(("toolbar callouts", rows(&toolbar(fx, &insert, &[tr("menu-callout")]))));
    close(fx);
    let chosen = fx.app.cfg.toolbar_buttons.replace(vec![]);
    fx.hl.frames(&mut fx.app, 3);
    lists.push(("toolbar more", rows(&toolbar(fx, &tr("toolbar-more"), &[]))));
    close(fx);
    fx.app.cfg.toolbar_buttons = chosen;
    fx.hl.frames(&mut fx.app, 3);
    lists
}

// spec: EDIT-332
#[test]
fn edit_332_what_is_typed_and_the_keys_stand_below_each_other_in_every_list_at_every_button_size() {
    let owner = "edit-332-columns";
    register(owner, "tqpd");
    let mut fx = Fx::new("parity-columns", NOTE);
    for size in [80, 100, 200] {
        fx.app.cfg.toolbar_size = size;
        fx.hl.frames(&mut fx.app, 3);
        for (name, list) in column_lists(&mut fx) {
            assert!(list.iter().filter(|r| r.1.typed_left.is_some()).count() >= 2, "{name} at {size} %: rows with what is typed");
            type Column = fn(&Placed) -> Option<f32>;
            let columns: [(&str, Column); 2] = [("what is typed", |p| p.typed_left), ("the keys", |p| p.key_left)];
            for (column, left) in columns {
                let found: Vec<(&str, f32)> = list.iter().filter_map(|r| left(&r.1).map(|x| (r.0.name.as_str(), x))).collect();
                assert!(found.iter().all(|f| (f.1 - found[0].1).abs() <= 1.0), "{name} at {size} %: {column} stand below each other: {found:?}");
            }
        }
    }
    crate::link_prefix::unregister(owner);
}
