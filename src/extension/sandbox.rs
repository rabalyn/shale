//! The sandbox of an extension's helper process (EXT-031, ADR-0056 decision 12): the helper is started through
//! [`crate::program::confined`] with the policy of [`crate::sandbox::policies::extension_helper`] from its first
//! start on, and where the system cannot keep that policy the extension is **not started** (it is refused with the
//! reason), never started as it is: process isolation alone is not enough. This module decides whether the system
//! can; the confinement itself is the sandbox module's (Landlock and seccomp, `sandbox-exec`, the AppContainer and
//! job object of the Windows trampoline).

use crate::sandbox::{Policy, Support};
use shale_source_protocol::Capabilities;
use std::path::Path;

/// The policy of the helper `exe` of an extension whose manifest asks for `caps`, with `data` as its folder, which it can write only with `caps.storage`. A manifest
/// that wants the network gets it on any port (the manifest names no ports yet: EXT-009; on Windows a container cannot do that,
/// so such an extension is refused there with the reason, EXT-068).
pub fn policy(exe: &Path, data: &Path, caps: &Capabilities) -> Policy {
    let policy = crate::sandbox::policies::extension_helper(exe, data, caps.network, &[]);
    // without `[storage]` the folder is for reading only (EXT-490). Windows keeps the container's permission on it (EXT-068).
    #[cfg(not(windows))]
    let policy = if caps.storage { policy } else { read_only_folder(policy, data) };
    policy
}

/// `policy` without the right to write `data`, which it still reads (EXT-490).
#[cfg(not(windows))]
fn read_only_folder(mut policy: Policy, data: &Path) -> Policy {
    let data = std::path::absolute(data).unwrap_or_else(|_| data.to_path_buf());
    policy.write.retain(|w| *w != data);
    policy.kept.retain(|k| *k != data);
    policy
}

/// Why a helper under `policy` may not be started on a system that can do `support`, or `None` when it may: the
/// files must be kept, and the network must be stopped when the policy has none (a helper without the network
/// capability that could still reach it is not confined). `start` is what the system says about this very start (on
/// Windows the mode the trampoline would use: an AppContainer, not the low integrity level that keeps no reads and no
/// network, and not none).
pub fn refusal(support: &Support, policy: &Policy, start: Option<String>) -> Option<String> {
    // what the system cannot do at all comes first: it is the answer, and the start's own reason may be a consequence of it
    if !support.files {
        return Some(format!("the add-on is not started: this system cannot confine it ({})", support.describe()));
    }
    if let Some(why) = start {
        return Some(format!("the add-on is not started: {why}"));
    }
    if !policy.network && !support.network {
        return Some(format!("the add-on is not started: this system cannot keep it off the network ({})", support.describe()));
    }
    None
}

/// What this system says about starting `exe` under `policy`: on Windows, why it would not run in the AppContainer (the
/// data folder is a kept folder that holds the container's permission for good, EXT-068; what stays refused: a manifest
/// network without ports, a folder whose permissions the person cannot change, a start without the container's profile);
/// elsewhere nothing, [`Support`] says it all.
#[cfg(windows)]
pub fn start_refusal(exe: &Path, policy: &Policy) -> Option<String> {
    use crate::sandbox::appcontainer::Mode;
    match crate::sandbox::windows::mode_of(exe.as_os_str(), policy).0 {
        Mode::AppContainer { .. } => None,
        Mode::Unconfined { why } | Mode::LowIntegrity { why } | Mode::JobOnly { why } => Some(why),
    }
}

/// On macOS: why `sandbox-exec` would not wrap this start although the system has it, which is a profile that cannot be written (a
/// folder of the policy whose name the profile cannot hold, such as one with a control character, EXT-069). Any other program would
/// then run unconfined with a notice (SEC-061); a helper is refused instead (EXT-031). A helper that is not there is not refused here:
/// its start fails as a missing program, and nothing runs.
#[cfg(target_os = "macos")]
pub fn start_refusal(exe: &Path, policy: &Policy) -> Option<String> {
    let absent = crate::sandbox::program_is_absent(exe.as_os_str(), None);
    (!absent && !crate::sandbox::launch(exe.as_os_str(), policy).wrapped).then(|| "its sandbox profile cannot name one of its folders".to_string())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn start_refusal(_: &Path, _: &Policy) -> Option<String> {
    None
}
