//! Which lines of a push's result the page draws, and what it says of the rest (EXT-203). The page has room for [`SHOWN_LINES`]. The lines of a result are in the order the
//! add-on made them (with several homes the created pages come first), so the first lines would hide a refused note: the errors come first, then the warnings, then the rest,
//! each in its own order. A line that says how many lines are left out, by level, ends the list, and after a real push it says where to see the notes (the file list marks them), after a dry run that a dry run on the command line lists more. Pure: no window.

use shale_source_protocol::{LineLevel, SinkLine};

/// The most lines of a result the page draws; the rest is counted.
pub const SHOWN_LINES: usize = 40;

/// What the page draws: the lines, and the sentence about the lines left out (none when every line is drawn).
#[derive(Debug, PartialEq, Eq)]
pub struct Shown<'a> {
    pub lines: Vec<&'a SinkLine>,
    pub rest: Option<String>,
}

fn rank(level: &LineLevel) -> usize {
    match level {
        LineLevel::Error => 0,
        LineLevel::Warn | LineLevel::Other(_) => 1,
        LineLevel::Info => 2,
    }
}

/// "3 errors, 1 warning, 85 others", without the parts that are zero.
fn by_level(counts: [usize; 3]) -> String {
    let names = [("error", "errors"), ("warning", "warnings"), ("other", "others")];
    let parts: Vec<String> = counts.iter().zip(names).filter(|(n, _)| **n > 0).map(|(n, (one, many))| format!("{n} {}", if *n == 1 { one } else { many })).collect();
    parts.join(", ")
}

/// The `most` first lines of `lines`, errors before warnings before the rest and in their own order within a level, and the sentence about the others. `real_push` is false for
/// a dry run, which writes no marks in the file list: it says that a dry run on the command line lists more of them. After a real push it says what the file list marks: a refused note `!`;
/// a note that failed has no mark of its own and still shows N or M. It never sends a person to push again to read a list (the command line makes a new push, with at most 2000 lines too).
pub fn shown(lines: &[SinkLine], most: usize, real_push: bool) -> Shown<'_> {
    let mut ordered: Vec<&SinkLine> = lines.iter().collect();
    ordered.sort_by_key(|l| rank(&l.level));
    let left = ordered.split_off(most.min(ordered.len()));
    if left.is_empty() {
        return Shown { lines: ordered, rest: None };
    }
    let mut counts = [0usize; 3];
    for line in &left {
        counts[rank(&line.level)] += 1;
    }
    let n = left.len();
    let where_to = if real_push { "In the file list a note marked ! was refused, and a note that failed still shows N or M." } else { "A dry run on the command line lists more of them." };
    let rest = format!("… and {n} more {}: {}. {where_to}", if n == 1 { "line" } else { "lines" }, by_level(counts));
    Shown { lines: ordered, rest: Some(rest) }
}
