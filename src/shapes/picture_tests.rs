//! The pictures of the devices (SHAPE-108) and the keys of a shape file for them and for the signal way (SHAPE-109).

use super::model::{Shape, Way, ROLES};
use super::parse::shape_file;
use super::picture::{of_role, picture, Stroke, BOX, PICTURES};
use std::collections::HashSet;

fn shape(head: &str) -> Shape {
    shape_file(&format!("format = 1\nname = \"A\"\n{head}"), "s/f/a".into()).unwrap().shape
}

fn inside(stroke: &Stroke) -> bool {
    let at = |x: f32, y: f32| (0.0..=BOX[0]).contains(&x) && (0.0..=BOX[1]).contains(&y);
    match stroke {
        Stroke::Rect(x, y, w, h) | Stroke::Ellipse(x, y, w, h) => *w > 0.0 && *h > 0.0 && at(*x, *y) && at(x + w, y + h),
        Stroke::Line(points) => points.len() >= 2 && points.iter().all(|p| at(p[0], p[1])),
        Stroke::Polygon(points) => points.len() >= 3 && points.iter().all(|p| at(p[0], p[1])),
    }
}

// spec: SHAPE-108
#[test]
fn shape_108_every_picture_is_a_few_strokes_inside_its_box_and_has_a_name_of_its_own() {
    let mut names = HashSet::new();
    for p in std::iter::once(picture("box")).chain(PICTURES) {
        assert!(names.insert(p.name), "{} twice", p.name);
        assert!((1..=24).contains(&p.strokes.len()), "{}: {} strokes", p.name, p.strokes.len());
        assert!(p.strokes.iter().all(inside), "{} leaves the box", p.name);
    }
}

// spec: SHAPE-108
#[test]
fn shape_108_the_role_chooses_the_picture_and_the_key_names_another_one() {
    for role in ROLES {
        let wanted = match role {
            "encoder" | "decoder" | "transmitter" | "receiver" | "symbol" | "other" => "box",
            role => role,
        };
        assert_eq!(of_role(role).name, wanted);
        assert_eq!(shape(&format!("role = \"{role}\"")).picture.name, wanted);
    }
    assert_eq!(shape("role = \"other\"\npicture = \"laptop\"").picture.name, "laptop");
    assert_eq!(shape("role = \"display\"\npicture = \"box\"").picture.name, "box");
    for head in ["picture = \"warp\"", "role = \"display\"\npicture = \"warp\"", "", "role = \"warp\""] {
        assert_eq!(shape(head).picture.name, "box", "{head}");
    }
}

// spec: SHAPE-109
#[test]
fn shape_109_the_key_way_or_the_role_places_a_shape_and_what_is_not_settled_is_both() {
    let by_role =
        [("player", Way::Source), ("encoder", Way::Between), ("matrix", Way::Between), ("display", Way::Sink), ("switch", Way::Support), ("control-panel", Way::Support), ("server", Way::Both), ("board", Way::Both), ("other", Way::Both)];
    for (role, way) in by_role {
        assert_eq!(shape(&format!("role = \"{role}\"")).way, way, "{role}");
    }
    assert_eq!(shape("").way, Way::Both);
    for (word, way) in [("source", Way::Source), ("between", Way::Between), ("sink", Way::Sink), ("support", Way::Support), ("both", Way::Both)] {
        assert_eq!(shape(&format!("role = \"display\"\nway = \"{word}\"")).way, way, "{word}");
    }
    assert_eq!(shape("role = \"display\"\nway = \"sideways\"").way, Way::Sink, "a word that is not known is no key");
}
