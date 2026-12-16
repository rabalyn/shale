//! The start of the computer, as far as the system tells it (CRASH-009, CRASH-010): a mark that was left in an earlier run of the computer is no crash of Shale
//! (a power cut, a restart, a frozen computer that was switched off), and nothing is said about it.
//!
//! Linux has an id of the boot (`/proc/sys/kernel/random/boot_id`), which is the same for one run of the computer and another one after it. macOS and Windows have
//! only the time of the boot (`kern.boottime`, `GetTickCount64`), which is the time now minus the time since the boot and moves a little when the clock is set, so two
//! of them are the same boot when they are within [`TOLERANCE_SECS`]. A system that does not tell has none, and then nothing is said.

/// How far apart two boot times of one boot may be (the clock can be set, and a sleep of the computer is counted differently by the systems).
pub const TOLERANCE_SECS: i64 = 300;

/// The boot of this run of the computer as text: `id:<boot id>` or `time:<seconds since 1970>`; empty when the system does not say.
pub fn current() -> String {
    imp::current()
}

/// Are `a` and `b` the same boot? `None` when it cannot be told (one is empty, or the two are of another kind): nothing is then said to the person. Two ids are the
/// same when they are equal; two times when they differ by at most `tolerance` seconds.
pub fn same(a: &str, b: &str, tolerance: i64) -> Option<bool> {
    match (a.split_once(':'), b.split_once(':')) {
        (Some(("id", x)), Some(("id", y))) if !x.is_empty() && !y.is_empty() => Some(x == y),
        (Some(("time", x)), Some(("time", y))) => Some(x.parse::<i64>().ok()?.abs_diff(y.parse::<i64>().ok()?) <= tolerance.unsigned_abs()),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
mod imp {
    pub fn current() -> String {
        crate::fsutil::read_small_to_string("/proc/sys/kernel/random/boot_id", 256).map(|id| id.trim().to_string()).filter(|id| !id.is_empty()).map_or_else(String::new, |id| format!("id:{id}"))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    pub fn current() -> String {
        let mut boot = libc::timeval { tv_sec: 0, tv_usec: 0 };
        let mut size = std::mem::size_of::<libc::timeval>();
        // SAFETY: `kern.boottime` fills one `timeval`; the pointer and the size are those of `boot`
        let ok = unsafe { libc::sysctlbyname(c"kern.boottime".as_ptr(), (&mut boot as *mut libc::timeval).cast(), &mut size, std::ptr::null_mut(), 0) } == 0;
        if ok && boot.tv_sec > 0 {
            format!("time:{}", boot.tv_sec)
        } else {
            String::new()
        }
    }
}

#[cfg(windows)]
mod imp {
    pub fn current() -> String {
        // SAFETY: no argument; the milliseconds since the computer started
        let up_ms = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        format!("time:{}", now.saturating_sub(up_ms / 1000))
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod imp {
    pub fn current() -> String {
        String::new()
    }
}
