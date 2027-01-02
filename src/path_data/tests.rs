//! The strict reader of path data from outside (EXT-574).

use super::{Fault, Limits, PathData, Seg};

const WIDE: Limits = Limits { bytes: 4096, commands: 200 };

fn fault(d: &str) -> Option<Fault> {
    PathData::parse(d, WIDE).err()
}

// spec: EXT-574
#[test]
fn ext_574_the_six_commands_are_read_and_h_v_and_z_keep_the_current_point() {
    let read = PathData::parse("M1 2L3 4H5V6C1 2 3 4 5 6Z V9", WIDE).expect("a good path");
    assert_eq!(
        read.commands(),
        [Seg::Move(1.0, 2.0), Seg::Line(3.0, 4.0), Seg::Line(5.0, 4.0), Seg::Line(5.0, 6.0), Seg::Cubic([1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), Seg::Close, Seg::Line(1.0, 9.0)],
        "after Z the current point is the start of the closed shape"
    );
    assert_eq!(fault("M0 0 L24 24 L.5 5."), None, "the edges of the grid and short forms");
}

// spec: EXT-574
#[test]
fn ext_574_a_line_after_z_starts_where_the_closed_shape_started() {
    let read = PathData::parse("M1 1 L5 1 L5 5 Z L9 9", WIDE).expect("a good path");
    assert_eq!(read.lines.len(), 2);
    assert!(read.lines[0].closed && !read.lines[1].closed);
    assert_eq!(read.lines[1].points, [(1.0, 1.0), (9.0, 9.0)]);
}

// spec: EXT-574
#[test]
fn ext_574_hostile_numbers_are_refused() {
    for d in ["M NaN 0", "M inf 0", "M -1 0", "M +1 0", "M 1.2.3 0", "M . 0", "M 1", "M", "M1 1 L2"] {
        assert_eq!(fault(d), Some(Fault::Number), "{d:?}");
    }
    assert_eq!(fault("M 24.001 0"), Some(Fault::Range));
    assert_eq!(fault("M 99999999999999999999999999999999999999999 0"), Some(Fault::Range), "a number too big for f32");
    assert_eq!(fault("M 1e400 0"), Some(Fault::Number), "no exponent");
    assert_eq!(fault("M 0 1e400"), Some(Fault::Command('e')), "no exponent");
}

// spec: EXT-574
#[test]
fn ext_574_other_commands_extra_numbers_and_a_start_without_m_are_refused() {
    for d in ["", "  ", "L1 1", "m1 1", "Z", "1 1"] {
        assert_eq!(fault(d), Some(Fault::NoStart), "{d:?}");
    }
    for (d, c) in [("M1 1 l2 2", 'l'), ("M1 1 Q2 2 3 3", 'Q'), ("M1 1 A1 1 0 0 1 2 2", 'A'), ("M1 1 2 2", '2'), ("M1 1 Z 3", '3'), ("M1 1 <", '<'), ("M1 1 é", 'é')] {
        assert_eq!(fault(d), Some(Fault::Command(c)), "{d:?}");
    }
}

// spec: EXT-574
#[test]
fn ext_574_the_limits_of_a_path_hold_at_the_value_and_refuse_one_more() {
    let limits = Limits { bytes: 16, commands: 3 };
    let three = "M1 1 L2 2 L3 3";
    let padded = format!("{three:16}");
    assert!(PathData::parse(&padded, limits).is_ok(), "exactly the bytes");
    assert_eq!(PathData::parse(&format!("{padded} "), limits).err(), Some(Fault::TooLong));
    assert_eq!(PathData::parse("M1 1ZZZ", limits).err(), Some(Fault::TooManyCommands));
    assert!(PathData::parse("M1 1ZZ", limits).is_ok(), "exactly the commands");
}
