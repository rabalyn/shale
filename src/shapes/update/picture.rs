//! The picture and the mark of an updated device (SHAPE-115, SHAPE-117): replaced where Shale drew them and a person changed nothing.

use super::places::{draft_clear, Draft, Old};
use super::{meets, Back, Change, Choice, Difference, FileStroke, Form, Now, SAME_PLACE};
use crate::shapes::board::Area;
use crate::shapes::label::TextLabel;
use crate::shapes::look::{larger_bodies, tint, MARK_REACH};
use crate::shapes::room::{picture_room, PICTURE_FORM};
use crate::shapes::{mark, Shape, Stroke, Way};

/// The strokes of `drawn` with their box of 100 by 70 starting at `at`, `k` times as large, in the units of the shape.
fn forms<'s>(drawn: impl Iterator<Item = &'s Stroke>, at: [f32; 2], k: f32) -> Vec<Form> {
    let place = |x: f32, y: f32| [at[0] + x * k, at[1] + y * k];
    let of = |stroke: &Stroke| {
        let boxed = |x, y, w: f32, h: f32| Area { x: place(x, y)[0], y: place(x, y)[1], w: w * k, h: h * k };
        match *stroke {
            Stroke::Rect(x, y, w, h) => Form::Rect(boxed(x, y, w, h)),
            Stroke::Ellipse(x, y, w, h) => Form::Ellipse(boxed(x, y, w, h)),
            Stroke::Line(points) => Form::Line(points.iter().map(|&[x, y]| place(x, y)).collect()),
            Stroke::Polygon(points) => Form::Line(points.iter().chain(points.first()).map(|&[x, y]| place(x, y)).collect()),
        }
    };
    drawn.map(of).collect()
}

pub(super) fn corners(form: &Form) -> Vec<[f32; 2]> {
    match form {
        Form::Rect(a) | Form::Ellipse(a) => vec![[a.x, a.y], [a.x + a.w, a.y + a.h]],
        Form::Line(points) => points.clone(),
    }
}

/// The box around the forms.
pub(super) fn around_all(forms: &[Form]) -> Area {
    let all = forms.iter().flat_map(corners);
    let [x0, y0, x1, y1] = all.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, [x, y]| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]);
    Area { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
}

fn map_form(form: &Form, f: impl Fn(Area) -> Area) -> Form {
    let point = |[x, y]: [f32; 2]| {
        let a = f(Area { x, y, w: 0.0, h: 0.0 });
        [a.x, a.y]
    };
    match form {
        Form::Rect(a) => Form::Rect(f(*a)),
        Form::Ellipse(a) => Form::Ellipse(f(*a)),
        Form::Line(points) => Form::Line(points.iter().map(|&p| point(p)).collect()),
    }
}

fn same_form(a: &Form, b: &Form, by: f32) -> bool {
    let near = |p: &[f32; 2], q: &[f32; 2]| (p[0] - q[0]).abs() <= by && (p[1] - q[1]).abs() <= by;
    let (p, q) = (corners(a), corners(b));
    std::mem::discriminant(a) == std::mem::discriminant(b) && p.len() == q.len() && p.iter().zip(&q).all(|(p, q)| near(p, q))
}

/// Whether the strokes look alike and nothing is tied to them: then new ones can take over their look.
fn replaceable(strokes: &[FileStroke]) -> bool {
    strokes.iter().all(|s| !s.bound && s.ink == strokes[0].ink)
}

/// The strokes of the file become `to`: in order while the kind of element agrees, then removed and added.
fn redraw(d: &mut Draft, strokes: &[FileStroke], to: &[Form], part: TextLabel) {
    let ink = strokes.first().map(|s| s.ink.clone());
    let mut kept = 0;
    for (stroke, form) in strokes.iter().zip(to) {
        if std::mem::discriminant(&stroke.form) != std::mem::discriminant(form) {
            break;
        }
        let page = map_form(form, |a| d.page(a));
        if !same_form(&stroke.form, &page, SAME_PLACE) {
            d.plan.changes.push(Change::Draw { key: stroke.key, form: page });
        }
        kept += 1;
    }
    d.plan.changes.extend(strokes[kept..].iter().map(|s| Change::Remove { key: s.key }));
    for form in &to[kept..] {
        let form = map_form(form, |a| d.page(a));
        d.plan.changes.push(Change::AddStroke { part: part.clone(), form, ink: ink.clone() });
    }
}

/// The way a mark of the file shows; `both` shows none.
fn way_of(strokes: &[FileStroke]) -> Option<Way> {
    if strokes.is_empty() {
        return Some(Way::Both);
    }
    let [stroke] = strokes else { return None };
    let shows = |way: &Way| {
        let drawn = forms(mark(*way).into_iter(), [0.0, 0.0], 1.0);
        drawn.first().is_some_and(|f| std::mem::discriminant(f) == std::mem::discriminant(&stroke.form) && corners(f).len() == corners(&stroke.form).len())
    };
    [Way::Source, Way::Between, Way::Sink, Way::Support].into_iter().find(shows)
}

/// The strokes go with the corner of the body, as they are (the mark sits on it).
fn with_corner(d: &mut Draft, strokes: &[FileStroke]) {
    let (by_x, by_y) = (-d.a.shift[0] * d.old.s, -d.a.shift[1] * d.old.s);
    for stroke in strokes {
        let to = map_form(&stroke.form, |a| Area { x: a.x + by_x, y: a.y + by_y, ..a });
        if !same_form(&stroke.form, &to, SAME_PLACE) {
            d.plan.changes.push(Change::Draw { key: stroke.key, form: to });
        }
    }
}

/// The mark sits on the top left corner and goes with it; the tint follows it where the old one is the tint of the way it showed
/// (SHAPE-115).
pub(super) fn mark_changes(d: &mut Draft, shape: &Shape) {
    let file = d.old.file;
    let was = way_of(&file.mark);
    if was.is_some_and(|w| file.fill == tint(w)) && file.fill != tint(shape.way) {
        d.plan.fill = Some(tint(shape.way));
        d.plan.differences.push(Difference::Tint);
    }
    if shape.way != Way::Both {
        d.taken.push(Area { x: 0.0, y: 0.0, w: MARK_REACH, h: MARK_REACH });
    }
    if was == Some(shape.way) || !replaceable(&file.mark) {
        with_corner(d, &file.mark);
        return;
    }
    let to = forms(mark(shape.way).into_iter(), [-MARK_REACH, -MARK_REACH], 1.0);
    redraw(d, &file.mark, &to, TextLabel::Mark);
    if file.mark.is_empty() {
        d.plan.comes_back.push(Back::Mark);
    } else {
        d.plan.differences.push(Difference::Mark);
    }
}

/// Whether the picture of the file is the shape's picture at `width`, clear of everything in the body.
fn picture_holds(d: &Draft, shape: &Shape, width: f32) -> bool {
    let strokes = &d.old.file.picture;
    if strokes.len() != shape.picture.strokes.len() {
        return false;
    }
    let have: Vec<Form> = strokes.iter().map(|s| map_form(&s.form, |a| d.fixed(d.old.units(a)))).collect();
    let model = forms(shape.picture.strokes.iter(), [0.0, 0.0], 1.0);
    let (was, unit) = (around_all(&have), around_all(&model));
    let k = was.w / unit.w;
    let at = [was.x - unit.x * k, was.y - unit.y * k];
    let want = forms(shape.picture.strokes.iter(), at, k);
    let held = Area { x: at[0], y: at[1], w: 100.0 * k, h: 100.0 * PICTURE_FORM * k };
    // in a box of the same size the picture stays at its width: a deleted text must not be a reason to redraw it
    let same_box = (d.a.size[0] - d.old.w).abs() <= SAME_PLACE && (d.a.size[1] - d.old.h).abs() <= SAME_PLACE;
    let inside = held.x >= 0.0 && held.y >= 0.0 && held.x + held.w <= d.a.size[0] && held.y + held.h <= d.a.size[1];
    let fits = (100.0 * k - width).abs() <= 1.0 || (same_box && inside);
    fits && have.iter().zip(&want).all(|(a, b)| same_form(a, b, 1.0)) && d.taken.iter().all(|&t| !meets(held, t))
}

fn room(d: &Draft) -> Option<[f32; 3]> {
    let taken: Vec<[f32; 4]> = d.taken.iter().map(|a| [a.x, a.y, a.x + a.w, a.y + a.h]).collect();
    picture_room(d.a.size[0], d.a.size[1], &taken)
}

/// The picture goes where the room is, unless it is there, a person changed it or the shape has none.
pub(super) fn picture_changes(d: &mut Draft, shape: &Shape) {
    let file = d.old.file;
    let old = !file.picture.is_empty();
    if shape.picture.strokes.is_empty() {
        if old {
            d.plan.differences.push(Difference::PictureKept);
        }
        return;
    }
    let Some([x, y, width]) = room(d) else {
        if old {
            d.plan.differences.push(Difference::PictureNoRoom);
        }
        return;
    };
    if picture_holds(d, shape, width) {
        return;
    }
    if !replaceable(&file.picture) {
        d.plan.differences.push(Difference::PictureKept);
        return;
    }
    let to = forms(shape.picture.strokes.iter(), [x, y], width / 100.0);
    let before = d.plan.changes.len();
    redraw(d, &file.picture, &to, TextLabel::Picture);
    if d.plan.changes.len() > before {
        if old {
            d.plan.differences.push(Difference::PictureChanged);
        } else {
            d.plan.comes_back.push(Back::Picture);
        }
    }
}

/// Says when ports or texts have come to lie over a picture the plan leaves where it is.
pub(super) fn picture_covered(d: &mut Draft) {
    let strokes = &d.old.file.picture;
    let drawn = |c: &Change| match c {
        Change::Draw { key, .. } | Change::Remove { key } => strokes.iter().any(|s| s.key == *key),
        _ => false,
    };
    if strokes.is_empty() || d.plan.changes.iter().any(drawn) {
        return;
    }
    let forms: Vec<Form> = strokes.iter().map(|s| s.form.clone()).collect();
    let was = d.old.units(around_all(&forms));
    let now = d.fixed(was);
    if d.items.iter().any(|i| meets(i.now, now) && !i.was.is_some_and(|w| meets(w, was))) {
        d.plan.differences.push(Difference::PictureCovered);
    }
}

/// The draft in the box it needs: as it is when the picture has its room there, else in the first larger one that gives it.
pub(super) fn with_picture_room<'a>(old: Old<'a>, now: &Now, choice: Choice) -> Draft<'a> {
    let plain = draft_clear(old, now, choice, [old.w, old.h]);
    if now.shape.picture.strokes.is_empty() || room(&plain).is_some() || !replaceable(&old.file.picture) {
        return plain;
    }
    let sizes = larger_bodies(now.shape, plain.a.size[0], plain.a.size[1]);
    sizes.into_iter().map(|(w, h)| draft_clear(old, now, choice, [w, h])).find(|d| room(d).is_some()).unwrap_or(plain)
}
