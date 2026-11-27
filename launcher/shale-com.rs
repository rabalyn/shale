//! The console launcher of Windows (CLI-009, BUILD-042), shipped as `shale.com` next to `shale.exe`.
//!
//! `shale.exe` is a program of the "windows" subsystem, so `cmd.exe` does not wait for it and
//! `%ERRORLEVEL%` is wrong. This is a console program: it starts `shale.exe` with its arguments,
//! waits and ends with its exit code. The child is held in a Job object that kills it when the
//! launcher ends, so closing the console does not leave a sync running behind. Ctrl-C is left to
//! the child (it ends and the launcher passes its code on). `.com` comes before `.exe` in
//! `PATHEXT`, so typing `shale` in a console starts this.

#[cfg(windows)]
fn main() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    let program = match std::env::current_exe() {
        Ok(me) => me.with_file_name("shale.exe"),
        Err(e) => {
            eprintln!("shale: could not find shale.exe next to shale.com: {e}");
            std::process::exit(1);
        }
    };
    // SAFETY: plain Win32 calls; the job handle is kept open until the process ends, and a failure of
    // any of them only means the child is not held in the job
    let held = unsafe {
        // Ctrl-C reaches the launcher and the child alike: the launcher ignores it and waits
        SetConsoleCtrlHandler(None, 1);
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if !job.is_null() {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            // a window that `--instance start` opens breaks away and stays when the console is closed (#754)
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, std::ptr::addr_of!(info).cast(), std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
        }
        job
    };
    let mut child = match std::process::Command::new(&program).args(std::env::args_os().skip(1)).spawn() {
        Ok(child) => child,
        Err(e) => {
            eprintln!("shale: could not start {}: {e}", program.display());
            std::process::exit(1);
        }
    };
    if !held.is_null() {
        // SAFETY: both handles are open: the job above and the child just started
        unsafe { AssignProcessToJobObject(held, child.as_raw_handle() as HANDLE) };
    }
    let code = match child.wait() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("shale: could not wait for shale.exe: {e}");
            1
        }
    };
    std::process::exit(code);
}

/// Only Windows has the problem this solves; the other systems run `shale` itself.
#[cfg(not(windows))]
fn main() {
    eprintln!("shale-com is the console launcher of Windows; run `shale` instead");
    std::process::exit(1);
}
