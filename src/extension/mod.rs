//! The host side of the extension API (ADR-0056, step 3; EXT-001, EXT-002, EXT-005, EXT-007, EXT-022): it runs one
//! extension (a source, an engine or a sink) over the Shale Source Protocol, as a helper process `shale-source-<id>`
//! or as a source inside the binary (EXT-008), checks everything the extension sends, and keeps it running.
//!
//! * [`launch`]: how a link to an extension is made (a child process with a cleaned environment and its own
//!   working folder, or an in-process source).
//! * [`check`]: the pure checks of EXT-005 (every incoming message) and EXT-007 (`x-` features).
//! * [`supervise`]: the pure timing rules of EXT-002 (backoff, crash loop, idle).
//! * [`host`]: the [`Host`](host::Host), a handle for the UI thread over one supervisor thread; nothing in it blocks
//!   the caller, and it calls a waker when there is something to read.
//! * [`chat`]: the host side of a chat add-on (EXT-170 to EXT-177): the mapping of the chat traits to the protocol, the session secret, the run-time hosts, the
//!   migration and the offline data.
//! * [`net`]: the host's answer to `net/connect` and `http/request` (EXT-062), for the accounts of [`accounts`].
//! * [`accounts`]: the accounts an add-on has (EXT-104), their credentials kept by the host (EXT-094) and their form.
//! * `diagram`: the file formats of the installed add-ons and the sessions of open diagrams (EXT-340 to EXT-345, EXT-359, EXT-360, #1438).
//! * [`engine`]: the engines of the installed add-ons, a compile service (EXT-220 to EXT-229, #1026).
//! * [`package`]: packages and installing: the signed package and index, the program folders, the installer (EXT-026 to EXT-030, EXT-036, EXT-037, EXT-081 to EXT-083).
//! * [`sandbox`]: the helper runs confined (EXT-031) or not at all.
//! * [`watch`]: the folder of an add-on with `[storage]` is looked at while it runs (EXT-493).
//! * [`services`]: what the host does for an extension beyond running it (ADR-0056 step 3b, #1027): the index, the
//!   proposals, the sign-in steps, notifications, tasks, usage, panels and actions, the crash-loop banner.
//! * [`app`]: what the window keeps (EXT-086 to EXT-088, #992): the add-ons that are installed, shipped or enabled, the hosts
//!   it started, the model of Settings → Add-ons and the vault's `requires` list.
//!
//! The app runs the host. What it does not use yet stays built for tests only, per submodule, until the step that
//! makes it live (EXT-001): in [`services`] every module
//! but the banner, the index, notifications, tasks and usage, which [`app`] wires to the registries (EXT-091).

pub mod accounts;
pub mod app;
pub mod chat;
pub mod check;
pub mod diagram;
pub mod engine;
pub mod forge;
pub mod forge_index;
pub mod helper_log;
pub mod host;
pub mod jar;
pub mod launch;
pub mod link_demo;
pub mod link_fetch;
pub mod link_source;
pub mod lists;
pub mod net;
pub mod net_write;
pub mod package;
pub mod sandbox;
pub mod services;
pub mod sink;
pub mod supervise;
pub mod takeover;
mod takeover_zammad;
pub mod texts;
pub mod watch;

#[cfg(test)]
mod helper_log_tests;
#[cfg(test)]
mod host_long_tests;
#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod jar_tests;
#[cfg(test)]
mod kinds_tests;
#[cfg(test)]
mod net_tests;
// the real helpers of the add-ons under the macOS profile (EXT-069, EXT-079); Linux runs them in its sandbox in the env suites
#[cfg(all(test, target_os = "macos"))]
mod shipped_helpers_tests;
