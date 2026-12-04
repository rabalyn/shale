//! The sandbox of an extension's helper process (EXT-031, ADR-0056 decision 12): the helper is started through
//! [`crate::program::confined`] with the policy of [`crate::sandbox::policies::extension_helper`] from its first
//! start on, and where the system cannot keep that policy the extension is **not started** (it is refused with the
//! reason), never started as it is: process isolation alone is not enough. This module decides whether the system
//! can; the confinement itself is the sandbox module's (Landlock and seccomp, `sandbox-exec`, the AppContainer and
//! job object of the Windows trampoline).

use crate::sandbox::{Policy, Support};
use shale_source_protocol::Capabilities;
use std::path::Path;

/// The policy of the helper `exe` of an extension whose manifest asks for `caps`, with `data` as its folder. A manifest
/// that wants the network gets it on any port (the manifest names no ports yet: EXT-009).
pub fn policy(exe: &Path, data: &Path, caps: &Capabilities) -> Policy {
    crate::sandbox::policies::extension_helper(exe, data, caps.network, &[])
}

/// Why a helper under `policy` may not be started on a system that can do `support`, or `None` when it may: the
/// files must be kept, and the network must be stopped when the policy has none (a helper without the network
/// capability that could still reach it is not confined). `start` is what the system says about this very start (on
/// Windows the mode the trampoline would use: an AppContainer, not the low integrity level that keeps no reads and no
/// network, and not none).
pub fn refusal(support: &Support, policy: &Policy, start: Option<String>) -> Option<String> {
    if let Some(why) = start {
        return Some(format!("the extension is not started: {why}"));
    }
    if !support.files {
        return Some(format!("the extension is not started: this system cannot confine it ({})", support.describe()));
    }
    if !policy.network && !support.network {
        return Some(format!("the extension is not started: this system cannot keep it off the network ({})", support.describe()));
    }
    None
}

/// What this system says about starting `exe` under `policy`: on Windows, why it would not run in the AppContainer
/// (the persistent data folder cannot get the permission that a container needs: its label would stay on the folder
/// for every low-integrity program, `appcontainer::write_reason`); elsewhere nothing, [`Support`] says it all.
#[cfg(windows)]
pub fn start_refusal(exe: &Path, policy: &Policy) -> Option<String> {
    use crate::sandbox::appcontainer::Mode;
    match crate::sandbox::windows::mode_of(exe.as_os_str(), policy).0 {
        Mode::AppContainer { .. } => None,
        Mode::Unconfined { why } | Mode::LowIntegrity { why } => Some(why),
    }
}

#[cfg(not(windows))]
pub fn start_refusal(_: &Path, _: &Policy) -> Option<String> {
    None
}
