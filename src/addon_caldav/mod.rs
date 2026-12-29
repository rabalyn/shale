//! The CalDAV add-on run end to end (EXT-198, #1023): the add-on of `crates/shale-addon-caldav` behind the host's own connection service
//! (`NetService`: the grant of the account's server, the login added as `Authorization: Basic`, the redirects and the retries of
//! EXT-084), driven the way the host drives a helper: the hello, `invoke` (`collections`, `put`, `delete`) and `sync` with its
//! `changes`. The name is the prefix `.forgejo/scripts/addon-envs.map` selects (`addon_caldav::`).
//!
//! * [`rig`]: the add-on in a mode (in process, or the real helper in the Linux sandbox), the host's services for it, and the calls.
//! * [`env_tests`]: the cases of CALENV-002 at the add-on's level against the Radicale of `tests/caldav-env/`, each in process and as the
//!   real helper in the sandbox (ignored unless asked for, like every env suite).
//!
//! * [`window_tests`]: a run of an account through the window's own host ([`AddonsApp`](crate::extension::app::AddonsApp)); it needs no server and always runs.
//!
//! The crate's own unit tests, on its fake host and pretend server, are in `crates/shale-addon-caldav/`. The calendar store's cases against
//! the stack (the views, saving and moving, the drag, the undo, the stop of a sync) are `env_tests::store` and `env_tests::drag`: the store
//! reaches the add-on through the backend seam of EXT-195 (`AddonLink`) over the same rig, so they run in process and in the sandbox too.

mod env_tests;
mod rig;
mod window_tests;
