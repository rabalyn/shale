//! Helpers of the tests.

/// A text with the common indentation taken off and the first line break dropped (what the `indoc` crate does for the tests of
/// serde_yaml 0.9.34, which these are ported from).
pub fn indoc(text: &str) -> String {
    let text = text.strip_prefix('\n').unwrap_or(text);
    let indent = text.lines().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start_matches(' ').len()).min().unwrap_or(0);
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        out.push_str(if line.trim().is_empty() { line.trim_start_matches(' ') } else { &line[indent..] });
    }
    out
}
