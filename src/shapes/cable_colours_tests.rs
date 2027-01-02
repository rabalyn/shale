//! The colours of cables (SHAPE-105): which differ, what stays, the work, and the palette.

use super::*;

fn place(device: usize, index: usize) -> Option<PortPlace> {
    Some(PortPlace { device, side: Side::Right, index })
}

fn cable(id: &str, from: [f32; 2], to: [f32; 2]) -> CableLine {
    CableLine { id: id.to_string(), ends: [None, None], path: vec![from, to], places: 0..LIGHT.len() }
}

/// `n` cables, far apart from each other as lines; the cable `i`, the `i`th by its id, is at the port `port(i)` of one device.
fn with_ports(n: usize, port: impl Fn(usize) -> usize) -> Vec<CableLine> {
    (0..n)
        .map(|i| {
            let y = i as f32 * 1000.0;
            CableLine { ends: [place(0, port(i)), None], ..cable(&format!("c{i:03}"), [0.0, y], [200.0, y]) }
        })
        .collect()
}

/// `n` cables at consecutive ports.
fn at_ports(n: usize) -> Vec<CableLine> {
    with_ports(n, |i| i)
}

fn fresh(cables: &[CableLine]) -> HashMap<String, usize> {
    assign(cables, &HashMap::new()).of
}

// spec: SHAPE-105
#[test]
fn shape_105_neighbouring_ports_differ_also_with_more_cables_than_colours() {
    // taking the colour used least goes round the palette in the order of the ids, so these three get one colour by that alone
    let three = ["c000", "c008", "c016"];
    let apart = fresh(&with_ports(17, |i| 100 + i * 10));
    assert_eq!([apart[three[1]], apart[three[2]]], [apart[three[0]]; 2], "without neighbouring ports the test says nothing");
    let of = fresh(&with_ports(17, |i| match i {
        0 => 0,
        8 => 1,
        16 => 2,
        _ => 100 + i * 10,
    }));
    let [a, b, c] = three.map(|id| of[id]);
    assert!(a != b && b != c && a != c, "{a} {b} {c}");
    // and along a whole side
    let cables = at_ports(30);
    let of = fresh(&cables);
    for pair in cables.windows(3) {
        let (a, b, c) = (of[&pair[0].id], of[&pair[1].id], of[&pair[2].id]);
        assert!(a != b && b != c && a != c, "{}", pair[0].id);
    }
}

// spec: SHAPE-105
#[test]
fn shape_105_cables_that_cross_or_run_close_differ() {
    // nine cables for eight colours: by the colour used least alone, the ninth has the colour of the first
    let nine = |first: [[f32; 2]; 2], ninth: [[f32; 2]; 2]| {
        let mut cables = vec![cable("c0", first[0], first[1])];
        cables.extend((1..8).map(|i| cable(&format!("c{i}"), [0.0, i as f32 * 10_000.0], [600.0, i as f32 * 10_000.0])));
        cables.push(cable("c8", ninth[0], ninth[1]));
        let of = fresh(&cables);
        (of["c0"], of["c8"])
    };
    let diagonal = [[0.0, 0.0], [600.0, 600.0]];
    let level = [[0.0, 0.0], [600.0, 0.0]];
    for (first, near, far) in [(diagonal, [[0.0, 600.0], [600.0, 0.0]], [[0.0, -9000.0], [600.0, -9600.0]]), (level, [[0.0, 12.0], [600.0, 12.0]], [[0.0, -9000.0], [600.0, -9000.0]])] {
        let (first_far, ninth_far) = nine(first, far);
        assert_eq!(first_far, ninth_far, "far apart they would have one colour, else the test says nothing");
        let (a, b) = nine(first, near);
        assert_ne!(a, b, "{near:?}");
    }
}

// spec: SHAPE-105
#[test]
fn shape_105_the_order_of_the_elements_changes_nothing() {
    let mut cables: Vec<CableLine> = (0..40).map(|i| cable(&format!("c{i:02}"), [0.0, i as f32 * 9.0], [500.0, (40 - i) as f32 * 7.0])).collect();
    let one = fresh(&cables);
    assert_eq!(fresh(&cables), one);
    cables.reverse();
    assert_eq!(fresh(&cables), one);
    cables.swap(3, 17);
    assert_eq!(fresh(&cables), one);
}

// spec: SHAPE-105
#[test]
fn shape_105_a_shown_colour_stays_and_a_new_cable_fits_between() {
    let mut cables = at_ports(6);
    let before = fresh(&cables);
    // added, moved onto another and deleted: no other colour changes
    cables.push(CableLine { ends: [place(0, 6), None], ..cable("a-new", [0.0, 0.0], [200.0, 0.0]) });
    let added = assign(&cables, &before).of;
    for (id, n) in &before {
        assert_eq!(added[id], *n, "{id}");
    }
    assert_ne!(added["a-new"], before["c005"]);
    assert_ne!(added["a-new"], before["c000"], "it lies on it");
    cables[3].path = vec![[0.0, 1000.0], [200.0, 1000.0]];
    cables.remove(1);
    let moved = assign(&cables, &added).of;
    for c in &cables {
        assert_eq!(moved[&c.id], added[&c.id], "{}", c.id);
    }
    // off and on: as a fresh opening, whatever was shown
    assert_eq!(assign(&cables, &HashMap::new()).of, fresh(&cables));
    let odd: HashMap<String, usize> = [("c000".to_string(), 99)].into();
    assert!(assign(&cables, &odd).of["c000"] < LIGHT.len());
}

// spec: SHAPE-105
#[test]
fn shape_105_the_work_grows_with_the_cables_and_what_is_near() {
    let steps = |n| assign(&at_ports(n), &HashMap::new()).steps;
    let (one, two) = (steps(200), steps(400));
    assert!(two <= one * 2 + one / 10, "{one} {two}");
}

// spec: SHAPE-105
#[test]
fn shape_105_a_huge_or_broken_drawing_is_capped_and_every_cable_gets_a_colour() {
    let mut cables: Vec<CableLine> = (0..3000).map(|i| cable(&format!("c{i:04}"), [0.0, 0.0], [1.0e9, 1.0e9])).collect();
    cables.push(cable("nan", [f32::NAN, 0.0], [f32::INFINITY, -1.0e30]));
    cables.push(cable("far", [-1.0e30, 0.0], [1.0e30, 0.0]));
    let found = assign(&cables, &HashMap::new());
    assert_eq!(found.of.len(), cables.len());
    let most = MAX_SAMPLES + MAX_SAMPLES * 4 * MAX_IN_CELL;
    assert!(found.steps <= most, "{}", found.steps);
}

fn linear(c: u8) -> f64 {
    let c = f64::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(c: [u8; 3]) -> f64 {
    0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Full colour blindness as a matrix on linear light (Machado, Oliveira and Fernandes 2009): protan, deutan, tritan.
const BLIND: [[[f64; 3]; 3]; 3] = [
    [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
    [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
    [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]],
];

/// The colour in CIELAB as it is seen with `blind`.
fn seen(c: [u8; 3], blind: Option<&[[f64; 3]; 3]>) -> [f64; 3] {
    let mut v = c.map(linear);
    if let Some(m) = blind {
        v = m.map(|row| (row[0] * v[0] + row[1] * v[1] + row[2] * v[2]).clamp(0.0, 1.0));
    }
    let [r, g, b] = v;
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
    let y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
    let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

// spec: SHAPE-105
#[test]
fn shape_105_the_palettes_are_seen_on_their_canvas_and_apart_with_colour_blindness() {
    // the canvas colours of the editor
    for (palette, canvas) in [(LIGHT, [255, 255, 255]), (DARK, [18, 18, 18])] {
        for (i, a) in palette.iter().enumerate() {
            assert!(contrast(*a, canvas) >= 3.0, "{a:?} on {canvas:?}");
            for b in &palette[i + 1..] {
                assert!(distance(seen(*a, None), seen(*b, None)) >= 40.0, "{a:?} {b:?}");
                for blind in &BLIND {
                    let d = distance(seen(*a, Some(blind)), seen(*b, Some(blind)));
                    assert!(d >= 20.0, "{a:?} {b:?} {d}");
                }
            }
        }
    }
}
