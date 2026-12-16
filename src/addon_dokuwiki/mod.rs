//! The DokuWiki add-on run end to end in process through the importer point (EXT-143, EXT-148, #1147): the add-on of
//! `crates/shale-addon-dokuwiki` behind the host's real importer pipeline (`importers`: the checked input, the helper over the protocol, the
//! checks of every proposal, the inert text, the references, the write), in a temporary vault. These are the tests of the DokuWiki import
//! that lived in `src/dokuwiki_import/` before the move (IMP-088 to IMP-098, CLI-039), now through the new point. This module and the
//! in-process launcher of Windows and macOS (`extension/app/launchers.rs`) are the only code of the binary that names the add-on.
//!
//! * [`kit`]: the rig: the add-on installed (shipped), the in-process launchers, a vault, the made-up wiki.
//! * [`import_tests`]: the cases of IMP-088 to IMP-098 through the host: a tarball and a folder, the hostile input, the media, the rollback.
//! * [`cli_tests`]: `import dokuwiki <source> --folder <folder>` (CLI-039).
//! * [`page_tests`]: the form of the add-on page runs the import (EXT-243).
//! * [`move_tests`]: the core keeps no DokuWiki name (EXT-143).

mod cli_tests;
mod import_tests;
mod kit;
mod move_tests;
mod page_tests;
