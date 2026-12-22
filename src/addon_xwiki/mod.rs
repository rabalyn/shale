//! The XWiki add-on run end to end in process through the sink point (EXT-141, #1146): the add-on of `crates/shale-addon-xwiki` behind the host's real sink pipeline
//! (the plan the host builds with its own rules, the document tree of each note, the copies, the connection service with the login of the keyring, the write-back of the
//! state and the status), in a temporary vault and against a pretend XWiki on this computer. These are the tests of the export that lived in `src/xwiki_export/`
//! (XWIKI-001 to XWIKI-100, CLI-040, CLI-041) and in `src/actions/xwiki.rs`, now through the new point. This module and the in-process launcher of Windows and macOS
//! (`extension/app/launchers.rs`) are the only code of the binary that names the add-on besides the move of an old vault (`addons/migrate_xwiki.rs`).
//!
//! * [`kit`]: the rig: the add-on installed (shipped), the in-process launchers, a vault, the pretend XWiki behind a local HTTP server.
//! * [`writer_tests`]: the guard of the move: the golden pairs of the old writer, case for case, through the host's parser and the crate's writer.
//! * [`cli_tests`]: `publish xwiki` and `export xwiki <out>` (CLI-040, CLI-041).
//! * [`start_tests`]: Settings → Add-ons → Publishing: the section from the manifest, the buttons, the results, the search (EXT-140).
//! * [`templates_tests`]: the five office templates the manifest ships (TPL-050 to TPL-054).
//! * [`move_tests`]: the core keeps no XWiki name (EXT-141).

mod cli_tests;
pub(crate) mod kit;
mod move_tests;
mod start_tests;
mod templates_tests;
mod writer_tests;
