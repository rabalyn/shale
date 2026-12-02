//! The layout helper (MERM-019): `shale --mermaid-layout`, Shale's own executable in a mode that lays out one
//! diagram. The app starts it confined (SEC-064) with one [`Request`] on its standard input and reads one
//! [`Response`] from its standard output; it opens no window, no vault and no instance lock. [`layout`] is the whole of
//! its work and is a plain function, so the tests run it in the process; [`run_stdio`] is the mode.

use super::paint::PaintList;
use super::theme::{crate_theme, Colors};
use super::{gaps, init, limits};
use mermaid_rs_renderer::layout::{compute_layout, DiagramData};
use mermaid_rs_renderer::{parse_mermaid_strict, LayoutConfig, Theme};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

/// The command line argument that starts the helper.
pub const ARG: &str = "--mermaid-layout";

/// What the app asks of the helper: the text of one block and the colours of the Shale theme (the limits are the
/// constants of [`limits`], which the helper and the app share because they are one program).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub text: String,
    pub colors: Colors,
}

/// What the helper answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Response {
    /// the diagram, ready to paint
    Drawn(PaintList),
    /// why it cannot be drawn: the line that is shown under the code block (MERM-003)
    Failed(String),
}

/// Lay out the block `req.text` (MERM-018 to MERM-022): the limits and the gaps of the crate first, then the strict
/// parse, the theme of Shale with the block's init directive applied, the layout and the paint list. An empty result is
/// a failure.
pub fn layout(req: &Request) -> Response {
    layout_with(req, |_| {})
}

/// [`layout`] with a hook that may change the crate's theme after the init directive (the tests set the font).
pub fn layout_with(req: &Request, tweak: impl FnOnce(&mut Theme)) -> Response {
    if let Err(why) = limits::check_text(&req.text) {
        return Response::Failed(why);
    }
    if let Some(gap) = gaps::find(&req.text) {
        return Response::Failed(gap.reason().to_string());
    }
    let parsed = match parse_mermaid_strict(&req.text) {
        Ok(p) => p,
        Err(e) => return Response::Failed(format!("the diagram has a syntax error: {e}")),
    };
    if let Err(why) = limits::check(&parsed.graph) {
        return Response::Failed(why);
    }
    if limits::is_empty(&parsed.graph) {
        return Response::Failed("the diagram is empty".to_string());
    }
    let mut theme = crate_theme(&req.colors);
    if let Some(cfg) = &parsed.init_config {
        init::apply(&mut theme, &req.colors, cfg);
    }
    tweak(&mut theme);
    let config = LayoutConfig { fast_text_metrics: false, ..LayoutConfig::default() };
    let laid = compute_layout(&parsed.graph, &theme, &config);
    if let DiagramData::Error(_) = laid.diagram {
        return Response::Failed("the diagram cannot be laid out".to_string());
    }
    let list = super::build::paint_list(&laid, &theme);
    if list.is_empty() {
        return Response::Failed("the diagram is empty".to_string());
    }
    Response::Drawn(list)
}

/// The mode: read the request from `input`, write the response to `output`; the exit code is 0 when an answer was
/// written (a diagram that cannot be drawn is an answer) and 1 when there was none.
pub fn run_with(mut input: impl Read, mut output: impl Write) -> i32 {
    let mut bytes = Vec::new();
    if input.by_ref().take(limits::MAX_TEXT_BYTES as u64 * 4 + 4096).read_to_end(&mut bytes).is_err() {
        return 1;
    }
    let response = match serde_json::from_slice::<Request>(&bytes) {
        Ok(req) => layout(&req),
        Err(e) => Response::Failed(format!("the request is not readable: {e}")),
    };
    match serde_json::to_writer(&mut output, &response).and_then(|()| output.flush().map_err(serde_json::Error::io)) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

/// `shale --mermaid-layout`: the standard streams.
pub fn run_stdio() -> i32 {
    run_with(std::io::stdin().lock(), std::io::stdout().lock())
}

/// Whether the arguments ask for the helper mode.
pub fn requested(args: &[String]) -> bool {
    args.first().is_some_and(|a| a == ARG) && args.len() == 1
}

#[cfg(test)]
#[path = "helper_tests.rs"]
mod tests;
