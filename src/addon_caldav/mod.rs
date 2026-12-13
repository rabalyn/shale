//! The CalDAV add-on run end to end (EXT-198, #1023): the add-on of `crates/shale-addon-caldav` behind the host's own connection service
//! (`NetService`: the grant of the account's server, the login added as `Authorization: Basic`, the redirects and the retries of
//! EXT-084), driven the way the host drives a helper: the hello, `invoke` (`collections`, `put`, `delete`) and `sync` with its
//! `changes`. The name is the prefix `.forgejo/scripts/addon-envs.map` selects (`addon_caldav::`).
//!
//! * [`rig`]: the add-on in a mode (in process, or the real helper in the Linux sandbox), the host's services for it, and the calls.
//! * [`env_tests`]: the cases of CALENV-002 at the add-on's level against the Radicale of `tests/caldav-env/`, each in process and as the
//!   real helper in the sandbox (ignored unless asked for, like every env suite).
//!
//! The crate's own unit tests, on its fake host and pretend server, are in `crates/shale-addon-caldav/`; the calendar store's cases against
//! the stack (the views, the drag, the undo) stay with the store (`calendar::env_tests`), which reaches the add-on through the backend
//! seam of EXT-195.

mod env_tests;
mod rig;
