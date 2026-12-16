//! The Zammad add-on run end to end in process (EXT-109, #1020): the add-on of `crates/shale-addon-zammad` behind the real add-on
//! state of the window (`AddonsApp`: scheduler, services, accounts, the host's merge and write), with the pretend Zammad of the
//! crate on a socket of this computer, a temporary vault and the account's token in the keyring. The notes it writes are compared
//! with the golden files of what the built-in Zammad (`src/zammad/` before #1020 deleted it) wrote for the same server data, byte for byte where the spec says so (EXT-097,
//! [`reference`]). The map line of `.forgejo/scripts/addon-envs.map` selects these tests as `addon_zammad::`.
//!
//! * [`kit`]: the rig (the add-on, its host, the vault, the pretend server) and the data the tests share.
//! * [`reference`]: the golden files of the notes of the built-in Zammad, which the cases of `sync_tests` compare with.
//! * [`sync_tests`]: the seed with its question, an incremental run, a changed ticket, the person's text, a conflict copy, the files,
//!   the folder of the account, the removal of an account.
//! * [`env_tests`]: the same cases against a real Zammad 7.2 in the podman stack of `tests/zammad-env/`, each in process and as the real helper
//!   in the Linux sandbox (ignored unless asked for, like every env suite).
//! * [`retention_tests`]: the retention through `usage/prune` and `vault/retire`, offline.
//! * [`split_tests`]: a note too big for one message in parts.
//! * [`queue_tests`]: two accounts of the add-on: their syncs and retentions run one after the other, and what waits goes when another vault is opened (EXT-412).
//! * [`switch_tests`]: another vault, no vault or another addons folder is bound while a sync or a retention waits (EXT-410).

mod env_tests;
mod kit;
mod queue_tests;
mod reference;
mod retention_tests;
mod split_tests;
mod switch_tests;
mod sync_tests;
