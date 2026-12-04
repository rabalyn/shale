//! The Zammad add-on run end to end in process (EXT-109, #1020): the add-on of `crates/shale-addon-zammad` behind the real add-on
//! state of the window (`AddonsApp`: scheduler, services, accounts, the host's merge and write), with the pretend Zammad of the
//! crate on a socket of this computer, a temporary vault and the account's token in the keyring. The notes it writes are compared
//! with what today's `src/zammad/` writes for the same server data, byte for byte where the spec says so (EXT-097): both exist until
//! the app switches to the add-on, and the comparison goes with `src/zammad/`. The map line of `.forgejo/scripts/addon-envs.map`
//! selects these tests as `addon_zammad::`.
//!
//! * [`kit`]: the rig (the add-on, its host, the vault, the pretend server) and the data the tests share.
//! * [`old`]: today's sync against its own pretend server.
//! * [`sync_tests`]: the seed with its question, an incremental run, a changed ticket, the person's text, a conflict copy, the files,
//!   the folder of the account, the removal of an account.
//! * [`retention_tests`]: the retention through `usage/prune` and `vault/retire`, offline.
//! * [`split_tests`]: a note too big for one message in parts.

mod kit;
mod old;
mod retention_tests;
mod split_tests;
mod sync_tests;
