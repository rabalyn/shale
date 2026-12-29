//! The host's driver of the sink contribution point (#1146, EXT-133 to EXT-140): it runs one push or one check of the connection of a sink
//! of an add-on over the host of [`crate::extension::host`]. The plan, the copies and the write-back it works with are the shared
//! [`crate::sinks`] modules.
//!
//! * [`describe`] and [`describing`]: the description lines under a sink's fields: the helper's `sink/describe`, and the one request in flight (EXT-150);
//! * [`export`]: the output folder of a run in the mode `files` copied to the folder of `shale export <alias> <out>` (EXT-133);
//! * [`net`]: the address and the login of a sink, kept by the host and added to `http/request` (EXT-135);
//! * [`state`]: what the window keeps of the sinks: the running tasks, the last results, the typed secrets;
//! * [`review`]: the helper's read-only `sink/review` before a push, and the check of its answer (EXT-328 to EXT-330);
//! * [`run`]: the push and the check: helper, routes, progress, cancel, result, write-back (EXT-133, EXT-136, EXT-137, EXT-139).

pub mod describe;
pub mod describing;
pub mod export;
pub mod net;
pub mod review;
pub mod run;
pub mod state;

#[cfg(test)]
mod describe_tests;
#[cfg(test)]
mod held_refusal_tests;
#[cfg(all(test, unix))]
mod net_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
pub(crate) mod testkit;
