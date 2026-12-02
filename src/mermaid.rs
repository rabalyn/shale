//! Mermaid diagrams (MERM, ADR-0057, #738): a fenced block whose language word is `mermaid` is drawn as a diagram. The
//! crate `mermaid-rs-renderer` parses and lays it out inside a sandboxed helper process of Shale's own executable that is
//! killed at 2 s (`helper`, `run`); the helper answers with a renderer-neutral paint list (`paint`, `build`) that the
//! painter (`draw`) draws with egui and that the exports of the next parts read too. A diagram that cannot be drawn
//! (a limit, a gap of the crate, a syntax error, a timeout, an empty result) stays the code block, with one line that
//! says why (MERM-003).

pub mod blocks;
pub mod build;
pub mod draw;
pub mod export;
pub mod fonts;
pub mod gaps;
pub mod helper;
pub mod init;
pub mod limits;
pub mod paint;
pub mod png;
pub mod run;
pub mod svg;
pub mod theme;
pub mod view;
