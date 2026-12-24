use super::colors::{Dir, Resolved};
use super::fill::{fill_shapes, is_convex, FillSpec, MIN_BANDS, RADIAL_GRID};
use super::path::{Part, Spin};
use super::test_pages::{area, covers, view1};
use eframe::egui::{Color32, Pos2, Rect, Shape};

fn part(pts: &[(f32, f32)]) -> Part {
    Part { pts: pts.iter().map(|p| Pos2::new(p.0, p.1)).collect(), closed: true }
}

fn fill(parts: &[Part], paint: Resolved, gbox: Rect, budget: &mut usize) -> Vec<Shape> {
    let mut out = Vec::new();
    fill_shapes(&FillSpec { parts, paint: &paint, gbox, spin: Spin::none(), view: view1(), seam: false }, budget, &mut out);
    out
}

fn solid(parts: &[Part]) -> Vec<Shape> {
    fill(parts, Resolved::Solid(Color32::RED), Rect::from_min_max(Pos2::ZERO, Pos2::new(100.0, 100.0)), &mut 1_000_000)
}

fn mesh_count(shapes: &[Shape]) -> usize {
    shapes.iter().filter(|s| matches!(s, Shape::Mesh(_))).count()
}

fn p(x: f32, y: f32) -> Pos2 {
    Pos2::new(x, y)
}

/// The L: 100 by 100 with the notch of 50 by 50 cut from the top right; its area is 7500.
const L: [(f32, f32); 6] = [(0.0, 0.0), (50.0, 0.0), (50.0, 50.0), (100.0, 50.0), (100.0, 100.0), (0.0, 100.0)];

// spec: EXT-371
#[test]
fn ext_371_a_concave_part_is_filled_without_covering_its_notch() {
    let shapes = solid(&[part(&L)]);
    assert_eq!(mesh_count(&shapes), 1, "a concave part is a mesh, not the convex fast path");
    assert!((area(&shapes) - 7500.0).abs() < 1.0, "the triangles add up to the area of the L: {}", area(&shapes));
    for inside in [p(10.0, 10.0), p(25.0, 75.0), p(90.0, 90.0), p(75.0, 60.0)] {
        assert!(covers(&shapes, inside), "{inside:?} is inside the L");
    }
    for outside in [p(75.0, 25.0), p(99.0, 1.0), p(-1.0, 50.0), p(120.0, 80.0)] {
        assert!(!covers(&shapes, outside), "{outside:?} is outside the L");
    }
}

// spec: EXT-371
#[test]
fn ext_371_a_convex_part_with_a_solid_colour_is_one_polygon_and_a_gradient_is_a_mesh() {
    let square = part(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    let shapes = solid(std::slice::from_ref(&square));
    assert!(matches!(shapes.as_slice(), [Shape::Path(_)]), "the fast path is one polygon");
    let grad = Resolved::Linear { from: Color32::RED, to: Color32::BLUE, dir: Dir::Down };
    let shapes = fill(std::slice::from_ref(&square), grad, Rect::from_min_max(p(0.0, 0.0), p(100.0, 100.0)), &mut 1_000_000);
    assert_eq!(mesh_count(&shapes), 1);
    assert!(is_convex(&square.pts) && !is_convex(&part(&L).pts));
}

// spec: EXT-371
#[test]
fn ext_371_a_ring_has_a_hole_when_the_inner_part_runs_the_other_way() {
    let outer = part(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    let inner_opposite = part(&[(25.0, 25.0), (25.0, 75.0), (75.0, 75.0), (75.0, 25.0)]);
    let shapes = solid(&[outer.clone(), inner_opposite]);
    assert!((area(&shapes) - (10000.0 - 2500.0)).abs() < 1.0, "the ring is the outer area less the hole: {}", area(&shapes));
    assert!(covers(&shapes, p(10.0, 50.0)) && covers(&shapes, p(90.0, 50.0)));
    assert!(!covers(&shapes, p(50.0, 50.0)), "the middle is a hole");
    // the nonzero rule: an inner part that runs the same way fills the middle, too
    let inner_same = part(&[(25.0, 25.0), (75.0, 25.0), (75.0, 75.0), (25.0, 75.0)]);
    let shapes = solid(&[outer, inner_same]);
    assert!(covers(&shapes, p(50.0, 50.0)), "winding 2 is inside");
}

fn star() -> Part {
    let pts: Vec<(f32, f32)> = (0..5)
        .map(|k| {
            let a = (k as f32 * 144.0).to_radians();
            (200.0 + 100.0 * a.sin(), 150.0 - 100.0 * a.cos())
        })
        .collect();
    part(&pts)
}

// spec: EXT-371
#[test]
fn ext_371_a_self_crossing_star_is_filled_by_the_nonzero_rule_with_its_middle() {
    let shapes = fill(&[star()], Resolved::Solid(Color32::RED), Rect::from_min_max(p(100.0, 50.0), p(300.0, 250.0)), &mut 1_000_000);
    assert!(!is_convex(&star().pts), "a pentagram turns the same way at every point and is still not convex");
    assert!(covers(&shapes, p(200.0, 150.0)), "the middle has winding 2");
    for tip in 0..5 {
        let a = (tip as f32 * 72.0).to_radians();
        assert!(covers(&shapes, p(200.0 + 80.0 * a.sin(), 150.0 - 80.0 * a.cos())), "tip {tip}");
        let b = ((tip as f32 * 72.0) + 36.0).to_radians();
        assert!(!covers(&shapes, p(200.0 + 80.0 * b.sin(), 150.0 - 80.0 * b.cos())), "between the tips {tip}");
    }
}

/// Whether the vertex is at the end of the box where the first colour of a gradient in the direction is.
fn first_at(dir: Dir, v: Pos2) -> bool {
    match dir {
        Dir::Down => v.y == 0.0,
        Dir::Up => v.y == 100.0,
        Dir::Right => v.x == 0.0,
        Dir::Left => v.x == 100.0,
    }
}

// spec: EXT-371
#[test]
fn ext_371_a_linear_gradient_has_the_colour_of_its_ends_at_the_corners() {
    let square = part(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    let b = Rect::from_min_max(p(0.0, 0.0), p(100.0, 100.0));
    for dir in [Dir::Down, Dir::Up, Dir::Right, Dir::Left] {
        let shapes = fill(std::slice::from_ref(&square), Resolved::Linear { from: Color32::RED, to: Color32::BLUE, dir }, b, &mut 1_000_000);
        let Some(Shape::Mesh(m)) = shapes.first() else { panic!("a mesh") };
        assert_eq!(m.vertices.len(), 4);
        for v in &m.vertices {
            assert_eq!(v.color, if first_at(dir, v.pos) { Color32::RED } else { Color32::BLUE }, "{dir:?} at {:?}", v.pos);
        }
    }
}

// spec: EXT-371
#[test]
fn ext_371_a_radial_gradient_is_a_grid_with_the_first_colour_in_the_middle() {
    let square = part(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    let b = Rect::from_min_max(p(0.0, 0.0), p(100.0, 100.0));
    let shapes = fill(std::slice::from_ref(&square), Resolved::Radial { from: Color32::RED, to: Color32::BLUE }, b, &mut 1_000_000);
    let Some(Shape::Mesh(m)) = shapes.first() else { panic!("a mesh") };
    assert_eq!(m.triangles().count(), 2 * RADIAL_GRID * RADIAL_GRID, "the box is cut into the grid");
    let middle = m.vertices.iter().find(|v| v.pos == p(50.0, 50.0)).expect("the middle is a vertex of the grid");
    assert_eq!(middle.color, Color32::RED);
    let corner = m.vertices.iter().find(|v| v.pos == p(0.0, 0.0)).expect("the corner");
    assert_eq!(corner.color, Color32::BLUE, "the corner is past the edge of the circle");
}

// spec: EXT-371
#[test]
fn ext_371_the_fill_turns_with_the_item_and_its_gradient_with_it() {
    let square = part(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    let b = Rect::from_min_max(p(0.0, 0.0), p(100.0, 100.0));
    let paint = Resolved::Linear { from: Color32::RED, to: Color32::BLUE, dir: Dir::Down };
    let mut out = Vec::new();
    fill_shapes(&FillSpec { parts: std::slice::from_ref(&square), paint: &paint, gbox: b, spin: Spin::new(b.center(), 90.0), view: view1(), seam: false }, &mut 1_000_000, &mut out);
    let Some(Shape::Mesh(m)) = out.first() else { panic!("a mesh") };
    // a square turned by 90 degrees about its middle is the same square, and the first colour (top) is now at the right
    for v in &m.vertices {
        let red = v.pos.x > 99.0;
        assert_eq!(v.color, if red { Color32::RED } else { Color32::BLUE }, "{:?}", v.pos);
    }
}

// spec: EXT-371
#[test]
fn ext_371_the_work_of_a_fill_is_capped_by_fewer_bands_not_by_dropping_it() {
    // a zigzag comb of 200 points: 200 distinct y values
    let pts: Vec<(f32, f32)> = (0..200).map(|i| (if i % 2 == 0 { 0.0 } else { 40.0 }, i as f32)).chain([(100.0, 199.0), (100.0, 0.0)]).collect();
    let comb = part(&pts);
    let full = fill(std::slice::from_ref(&comb), Resolved::Solid(Color32::RED), Rect::NOTHING, &mut 100_000_000);
    let mut none_left = 0usize;
    let capped = fill(std::slice::from_ref(&comb), Resolved::Solid(Color32::RED), Rect::NOTHING, &mut none_left);
    let (Some(Shape::Mesh(a)), Some(Shape::Mesh(b))) = (full.first(), capped.first()) else { panic!("meshes") };
    assert!(a.triangles().count() > 100, "{}", a.triangles().count());
    assert!(b.triangles().count() <= 2 * (MIN_BANDS + 1) * 3, "a used-up budget leaves the minimum of bands: {}", b.triangles().count());
    assert!(b.triangles().count() > 0, "and still something");
    let mut budget = 1_000_000usize;
    let _ = fill(std::slice::from_ref(&comb), Resolved::Solid(Color32::RED), Rect::NOTHING, &mut budget);
    assert!(budget < 1_000_000, "the work is taken from the page's budget");
}

// spec: EXT-371
#[test]
fn ext_371_a_degenerate_part_gives_no_shape_and_never_a_nan() {
    assert!(solid(&[part(&[(0.0, 0.0), (10.0, 0.0)])]).is_empty(), "two points");
    assert!(solid(&[part(&[(0.0, 0.0), (10.0, 0.0), (20.0, 0.0)])]).is_empty(), "all on a horizontal line");
    assert!(solid(&[part(&[(0.0, 0.0), (10.0, 10.0), (20.0, 20.0)])]).is_empty(), "all on a slanted line");
    assert!(solid(&[part(&[(5.0, 5.0), (5.0, 5.0), (5.0, 5.0)])]).is_empty(), "one point");
    let clear = fill(&[part(&L)], Resolved::Solid(Color32::TRANSPARENT), Rect::NOTHING, &mut 1_000_000);
    assert!(clear.is_empty(), "a clear paint shows nothing");
    for s in solid(&[part(&L)]) {
        if let Shape::Mesh(m) = s {
            assert!(m.vertices.iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite()));
        }
    }
}

// spec: EXT-371
#[test]
fn ext_371_an_opaque_fill_with_no_stroke_gets_a_seam_line_of_its_colour() {
    let mut out = Vec::new();
    let paint = Resolved::Solid(Color32::RED);
    let spec = FillSpec { parts: &[part(&L)], paint: &paint, gbox: Rect::NOTHING, spin: Spin::none(), view: view1(), seam: true };
    fill_shapes(&spec, &mut 1_000_000, &mut out);
    assert_eq!(out.len(), 2, "the mesh and the seam");
    assert_eq!(super::test_pages::line_color(&out[1]), Some(Color32::RED));
}

// spec: EXT-371
#[test]
fn ext_371_a_thinned_band_does_not_push_a_nearly_flat_edge_past_its_ends() {
    // the top edge runs 1000 wide and only 20 high; the left side has a point at every unit, so the bands are thinned to a few
    // (the notch in the bottom makes it concave, so that it is filled by bands and not as one convex polygon)
    let mut pts: Vec<(f32, f32)> = vec![(0.0, 0.0), (1000.0, 20.0), (1000.0, 100.0), (500.0, 90.0), (0.0, 100.0)];
    pts.extend((1..100).rev().map(|k| (0.0, k as f32)));
    let shape = part(&pts);
    let mut none_left = 0usize;
    let shapes = fill(std::slice::from_ref(&shape), Resolved::Solid(Color32::RED), Rect::NOTHING, &mut none_left);
    let Some(Shape::Mesh(m)) = shapes.first() else { panic!("a mesh") };
    for v in &m.vertices {
        assert!(v.pos.x >= -0.01 && v.pos.x <= 1000.01 && v.pos.y >= -0.01 && v.pos.y <= 100.01, "{:?} is outside the path", v.pos);
    }
}

// spec: EXT-371
#[test]
fn ext_371_cutting_bands_at_crossings_is_paid_from_the_budget_and_stops_when_it_is_used_up() {
    let triangles = |s: &[Shape]| match s.first() {
        Some(Shape::Mesh(m)) => m.triangles().count(),
        _ => 0,
    };
    let run = |mut budget: usize| (triangles(&fill(&[star()], Resolved::Solid(Color32::RED), Rect::NOTHING, &mut budget)), budget);
    let (full, left) = run(1_000_000);
    let used = 1_000_000 - left;
    assert!(used > 0 && used < 1_000, "the star costs a few hundred units of work at most: {used}");
    let counts: Vec<usize> = (0..=used).map(|b| run(b).0).collect();
    assert!(counts.iter().all(|c| *c > 0), "nothing is dropped, whatever is left to spend");
    assert!(counts[0] < full, "with no budget the bands stay uncut: {} against {full}", counts[0]);
    assert_eq!(counts[used], full, "what the work costs is enough to cut them");
}
