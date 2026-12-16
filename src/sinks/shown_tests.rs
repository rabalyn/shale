//! EXT-203: the lines of a result the page draws, in what order, and what it says of the rest.

use super::shown::{shown, SHOWN_LINES};
use shale_source_protocol::{LineLevel, SinkLine};

fn line(level: LineLevel, text: &str) -> SinkLine {
    SinkLine { level, entry: None, text: text.to_string(), url: None }
}

fn texts(lines: &[&SinkLine]) -> Vec<String> {
    lines.iter().map(|l| l.text.clone()).collect()
}

// spec: EXT-203
#[test]
fn ext_203_the_page_shows_errors_before_warnings_before_the_rest_each_in_its_own_order() {
    let lines = vec![line(LineLevel::Info, "created a"), line(LineLevel::Warn, "warning 1"), line(LineLevel::Error, "refused 1"), line(LineLevel::Info, "created b"), line(LineLevel::Error, "refused 2"), line(LineLevel::Warn, "warning 2")];
    // the break: return the lines in their own order (leave out the `sort_by_key`): the refused notes then come after the created pages
    let all = shown(&lines, SHOWN_LINES, true);
    assert_eq!(texts(&all.lines), ["refused 1", "refused 2", "warning 1", "warning 2", "created a", "created b"]);
    assert_eq!(all.rest, None, "nothing is left out, nothing is said");
}

// spec: EXT-203
#[test]
fn ext_203_the_lines_that_do_not_fit_are_counted_by_level_and_the_rest_says_where_to_see_them() {
    let mut lines: Vec<SinkLine> = (0..100).map(|i| line(LineLevel::Info, &format!("created {i}"))).collect();
    lines.extend((0..3).map(|i| line(LineLevel::Error, &format!("refused {i}"))));
    lines.push(line(LineLevel::Warn, "a warning"));
    let view = shown(&lines, 10, true);
    assert_eq!(view.lines.len(), 10);
    assert_eq!(texts(&view.lines[..4]), ["refused 0", "refused 1", "refused 2", "a warning"], "all errors and warnings are in the first lines, though they were last");
    assert_eq!(texts(&view.lines[4..6]), ["created 0", "created 1"]);
    assert_eq!(view.rest.as_deref(), Some("… and 94 more lines: 94 others. In the file list a note marked ! was refused, and a note that failed still shows N or M. The command line lists every line."));
    // errors left out are counted, and a dry run has no marks to point at
    let errors: Vec<SinkLine> = (0..5).map(|i| line(LineLevel::Error, &format!("refused {i}"))).chain([line(LineLevel::Warn, "w"), line(LineLevel::Info, "i")]).collect();
    let view = shown(&errors, 2, false);
    assert_eq!(texts(&view.lines), ["refused 0", "refused 1"], "the first ones of a level");
    // the break: count every line left out as "others": the errors and the warning are then not named
    assert_eq!(view.rest.as_deref(), Some("… and 5 more lines: 3 errors, 1 warning, 1 other. The command line lists every line."));
    assert_eq!(shown(&errors, 6, false).rest.as_deref(), Some("… and 1 more line: 1 other. The command line lists every line."));
}
