//! What the exports share (MERM-010 to MERM-015): a diagram laid out for paper (the light colours, MERM-022, by the
//! confined helper with the limits and the 2 s kill of the screen), the fitting of a label into its clip width with the
//! metrics of the writer that prints it, and the stable name of a diagram's picture file. The PDF writer
//! (`pdf/diagram.rs`) and the SVG writer ([`super::svg`]) both read the paint list this makes; the LaTeX and Typst
//! exports take the SVG file or a one-diagram PDF made from the same list.

use super::helper::{Request, Response};
use super::paint::PaintList;
use super::theme::Colors;
use aws_lc_rs::digest;

/// How far a label is made smaller before it is cut (the screen painter does the same).
const SHRINK_TO: f32 = 0.6;

/// How the warning of an export starts when a diagram is printed as its code (MERM-003): the note's name goes before it, the
/// reason after it.
pub const PRINTED_AS_CODE: &str = "a diagram is printed as its code";

/// The diagram `text` as a paint list in the light colours, or the line that says why it cannot be drawn (the line that
/// stays under the code block, MERM-003). Asks the confined helper (`run::run_own`).
pub fn draw(text: &str) -> Result<PaintList, String> {
    match laid_out(&Request { text: text.to_string(), colors: Colors::light() }) {
        Response::Drawn(list) => Ok(list),
        Response::Failed(why) => Err(why),
    }
}

#[cfg(not(test))]
fn laid_out(req: &Request) -> Response {
    super::run::run_own(req)
}

/// A test program is not Shale: it cannot be started as the helper, so a test that exports a diagram lays it out in its
/// own process (`helper::layout`, the same work) with [`InProcess`] on.
#[cfg(test)]
fn laid_out(req: &Request) -> Response {
    if IN_PROCESS.with(std::cell::Cell::get) {
        super::helper::layout(req)
    } else {
        Response::Failed("the diagram could not be drawn: no helper in a test".to_string())
    }
}

#[cfg(test)]
thread_local! {
    static IN_PROCESS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While it lives, this thread lays diagrams out in its own process (tests only).
#[cfg(test)]
pub struct InProcess;

#[cfg(test)]
impl InProcess {
    pub fn on() -> InProcess {
        IN_PROCESS.with(|c| c.set(true));
        InProcess
    }
}

#[cfg(test)]
impl Drop for InProcess {
    fn drop(&mut self) {
        IN_PROCESS.with(|c| c.set(false));
    }
}

/// The text of a label as it is drawn, and its size: a text wider than `clip` is made smaller down to 60 % and then cut
/// with an ellipsis, like the screen painter does it (MERM-024), with `measure(text, size)` the width in the unit of
/// `clip` that the writer's own font gives.
pub fn fit_text(measure: impl Fn(&str, f32) -> f32, text: &str, size: f32, clip: Option<f32>) -> (String, f32) {
    let Some(limit) = clip.filter(|l| *l > 1.0) else { return (text.to_string(), size) };
    let mut size = size.max(1.0);
    let width = measure(text, size);
    if width <= limit {
        return (text.to_string(), size);
    }
    size = (size * (limit / width)).max(size * SHRINK_TO);
    if measure(text, size) <= limit {
        return (text.to_string(), size);
    }
    // a very long text is first cut to about what fits, so the loop below is short
    let count = text.chars().count();
    let keep = ((count as f32 * limit / width * 1.5).ceil() as usize + 2).min(count);
    let mut shown: String = text.chars().take(keep).collect();
    let mut out = shown.clone();
    while measure(&out, size) > limit && shown.chars().count() > 1 {
        shown.pop();
        out = format!("{}…", shown.trim_end());
    }
    (out, size)
}

/// The name of the SVG file of a diagram: from a hash of its text (its init directive is in it), the theme it is drawn
/// in and the version of the drawing, so the same diagram is the same file in every export and a change of any of them
/// is another file.
pub fn file_name(text: &str) -> String {
    file_name_as(text, "svg")
}

/// The name of the picture file of a diagram in another format (`pdf` for LaTeX): the same hash, so it is the same diagram.
pub fn file_name_as(text: &str, ext: &str) -> String {
    let mut input = Vec::new();
    input.extend_from_slice(b"mermaid-svg-1\0light\0");
    input.extend_from_slice(text.as_bytes());
    let d = digest::digest(&digest::SHA256, &input);
    let hash: String = d.as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("diagram-{hash}.{ext}")
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
