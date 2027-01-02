//! The fault hook (#1398): a test-only way to make any step of any write function fail, or stop right there as a crash would.
//!
//! It exists only in a test build of this crate and where a crate's tests turn on the feature `fault-injection` (the program's own
//! tests do, through its dev-dependencies, and so can the add-ons' tests, #1392). A release build has no hook, no symbol and no
//! call: the macro `hit!` of `lib.rs` expands to nothing there.
//!
//! The state is per thread, so a test that arms a fault never disturbs another test, and the code under test runs on the thread
//! of the test. Arm a fault with [`arm`] (it is cleared when the guard drops), run the function, look at [`crashed`] and the files.
//!
//! A **crash** is not an error the function can clean up after: from the moment it fires, every further step of the thread fails at
//! once and all cleanup of the crate (removing a temporary file, undoing a first rename) is skipped, so the folder stays as a dead
//! process would have left it.

use std::cell::RefCell;
use std::io;

/// A step of a write function where something can go wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// creating the temporary file
    OpenTemp,
    /// writing the content (before the first byte)
    Write,
    /// writing the content, which stops half way (the temporary file keeps half of it)
    ShortWrite,
    /// setting the permissions of the temporary file
    SetMode,
    /// copying the extended attributes of the old file (a failure is not an error of the save)
    CopyAttrs,
    /// syncing the temporary file to disk
    SyncFile,
    /// a rename (the replacing one of a save, the no-replace one of a new file or of a move)
    Rename,
    /// the exchange of two files (`replace_if_unchanged`)
    Exchange,
    /// the question, asked once per folder before a checked save writes anything, whether the file system of the folder can exchange two
    /// files (`Fault::Unsupported`: it cannot, and the save does not give the new file a swap name at all, #1421)
    ProbeExchange,
    /// reading a file back after it was written and closed, before it is put in place or reported done (#1421)
    ReadBack,
    /// the call `renameat2(RENAME_NOREPLACE)` of a no-replace rename (`Fault::Unsupported`: the file system does not have it, #1424)
    NoReplace,
    /// a move by copy (#1424): before the copy and the file are compared; `Fault::Run` can change one of them
    MoveCompare,
    /// a move by copy: before the source is looked at again (same file, same length, same time as before the copy)
    MoveRecheck,
    /// a move by copy: the removal of the source, from the moment it was tried the copy is never removed (`Fault::Error` is a removal that fails,
    /// `Fault::RunThenError` one that was done and still answers an error)
    MoveRemove,
    /// writing the one byte of a probe file (a full disk: the probe file is removed again and the answer is not remembered)
    ProbeWrite,
    /// making an existing file empty in place (an empty text on a file system with no rename that never replaces, #1421): nothing is changed before it
    Truncate,
    /// each look at a note that was emptied in place, whether it reads empty yet (`Fault::Run`: the file system shows the old text again)
    EmptyCheck,
    /// a wait of the read before a folder is moved, for a name that is listed and not found (`Fault::Run`: it shows up now)
    SettleWait,
    /// the read of one recent file below a folder before the folder is renamed (#1424)
    SettleRead,
    /// the question, asked once per folder before a new file is made, whether its file system has a rename that never replaces or a hard link
    /// (`Fault::Unsupported`: it has neither, and the file is made in place, #1423)
    ProbeNoReplace,
    /// reading the file that came out of the exchange
    Verify,
    /// the hard link of the no-replace fallback
    Link,
    /// the no-replace fallback has taken the name of the target and the rename follows
    Reserve,
    /// syncing the folder after a rename
    SyncDir,
}

/// What happens at the step.
pub enum Fault {
    /// a plain I/O error (no code of the system)
    Error,
    /// the I/O error that the system names EIO (`raw_os_error() == Some(EIO)`): what a mount answers for a read that goes wrong in the mount itself
    Eio,
    /// the disk is full (ENOSPC)
    NoSpace,
    /// the file system cannot do this (ENOTSUP): for the syncs this is no failure
    Unsupported,
    /// the process stops here: nothing after this step runs, nothing is cleaned up
    Crash,
    /// run this first (another program writing right now), then go on
    Run(Box<dyn FnOnce()>),
    /// run this first, then fail with a plain I/O error (another program wrote, and the step itself does not work)
    RunThenError(Box<dyn FnOnce()>),
}

struct Plan {
    step: Step,
    /// how many hits of the step pass before it fires
    skip: usize,
    fault: Fault,
}

#[derive(Default)]
struct State {
    plans: Vec<Plan>,
    seen: Vec<Step>,
    crashed: bool,
    /// how many [`Aside`] live
    aside: usize,
    /// an [`Aside`] changes nothing ([`arm_everywhere`])
    everywhere: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// While it lives, the steps of this thread are not counted and no fault fires (a crash that fired before still stops everything).
pub struct Aside(());

/// For writes into a scratch folder of the program in the middle of a longer action: a test that lets the n-th write fail means the files of the
/// person, whatever the program writes beside them.
pub fn aside() -> Aside {
    STATE.with(|s| s.borrow_mut().aside += 1);
    Aside(())
}

impl Drop for Aside {
    fn drop(&mut self) {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.aside = s.aside.saturating_sub(1);
        });
    }
}

/// [`arm`] for a test of those scratch writes themselves: they count and can fail like any other, an [`Aside`] changes nothing.
pub fn arm_everywhere(step: Step, skip: usize, fault: Fault) -> Armed {
    let armed = arm(step, skip, fault);
    STATE.with(|s| s.borrow_mut().everywhere = true);
    armed
}

/// Clears a fault when it is dropped.
pub struct Armed(());

impl Drop for Armed {
    fn drop(&mut self) {
        reset();
    }
}

/// Make the `skip`-th (counting from 0) hit of `step` on this thread do `fault`. Clears what was seen before and every other fault.
pub fn arm(step: Step, skip: usize, fault: Fault) -> Armed {
    reset();
    also(step, skip, fault);
    Armed(())
}

/// One more fault next to the armed ones (each counts the hits of its own step): a second exchange that fails, a third writer.
pub fn also(step: Step, skip: usize, fault: Fault) {
    STATE.with(|s| s.borrow_mut().plans.push(Plan { step, skip, fault }));
}

/// Forget the plan, the steps seen and a crash.
pub fn reset() {
    STATE.with(|s| *s.borrow_mut() = State::default());
}

/// Whether a fault is armed on this thread (or a crash fired): only then do the waits of the crate shorten themselves, so that a test of a fault does not
/// wait seconds, while a test against a real file system (the mounts of `smb_fuse_env`) waits as long as the program does.
pub fn armed() -> bool {
    STATE.with(|s| {
        let s = s.borrow();
        s.crashed || !s.plans.is_empty()
    })
}

/// The steps this thread went through since the last [`reset`] or [`arm`], in order.
pub fn seen() -> Vec<Step> {
    STATE.with(|s| s.borrow().seen.clone())
}

/// Whether a [`Fault::Crash`] fired: the cleanup of the crate does nothing then.
pub fn crashed() -> bool {
    STATE.with(|s| s.borrow().crashed)
}

/// The error of a step that fails.
fn error_of(fault: &Fault) -> io::Error {
    match fault {
        #[cfg(unix)]
        Fault::NoSpace => io::Error::from_raw_os_error(libc::ENOSPC),
        #[cfg(not(unix))]
        Fault::NoSpace => io::Error::from_raw_os_error(112),
        #[cfg(unix)]
        Fault::Eio => io::Error::from_raw_os_error(libc::EIO),
        #[cfg(not(unix))]
        Fault::Eio => io::Error::from_raw_os_error(5),
        Fault::Unsupported => io::Error::new(io::ErrorKind::Unsupported, "injected: not supported here"),
        Fault::Crash => io::Error::other("injected crash"),
        _ => io::Error::other("injected I/O error"),
    }
}

/// Called at every step. `Ok` unless the armed fault fires here.
pub fn hit(step: Step) -> io::Result<()> {
    enum Do {
        Pass,
        Fail(io::Error),
        Run(Box<dyn FnOnce()>),
        RunThenFail(Box<dyn FnOnce()>),
    }
    let what = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.crashed {
            return Do::Fail(error_of(&Fault::Crash));
        }
        if s.aside > 0 && !s.everywhere {
            return Do::Pass;
        }
        s.seen.push(step);
        let mut fire = None;
        for (i, p) in s.plans.iter_mut().enumerate() {
            if p.step == step {
                if p.skip > 0 {
                    p.skip -= 1;
                } else if fire.is_none() {
                    fire = Some(i);
                }
            }
        }
        let Some(i) = fire else { return Do::Pass };
        let plan = s.plans.remove(i);
        match plan.fault {
            Fault::Run(f) => Do::Run(f),
            Fault::RunThenError(f) => Do::RunThenFail(f),
            Fault::Crash => {
                s.crashed = true;
                Do::Fail(error_of(&Fault::Crash))
            }
            other => Do::Fail(error_of(&other)),
        }
    });
    match what {
        Do::Pass => Ok(()),
        Do::Fail(e) => Err(e),
        Do::Run(f) => {
            f();
            Ok(())
        }
        Do::RunThenFail(f) => {
            f();
            Err(io::Error::other("injected I/O error"))
        }
    }
}
