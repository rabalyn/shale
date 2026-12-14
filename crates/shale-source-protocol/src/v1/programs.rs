//! How a `latex` engine starts a TeX program (EXT-271, #1239): the one seam between the helper and the place it runs. As its own process (Linux, later every system) the helper is
//! already inside the sandbox of EXT-269 and starts the program itself; in the process of Shale (Windows and macOS until #1046, EXT-107) a plain start would run the program
//! outside every sandbox, so the host hands the helper a [`Programs`] that starts it confined. The trait is here, in the crate both sides depend on (the host never depends on the
//! add-on SDK, EXT-250); it names no file, process or thread of its own, so it adds no power to a helper that links it.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// How one run of a program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RanEnding {
    /// The program ended with this exit code (`None`: a signal ended it).
    Exited(Option<i32>),
    /// The program ran longer than the limit and was ended, with everything it started.
    TimedOut,
    /// The cancel flag of the run was set and the program was ended, with everything it started.
    Cancelled,
}

/// What one run of a program did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub ending: RanEnding,
    /// The last lines of its standard output and standard error, mixed, in order.
    pub tail: String,
}

impl Ran {
    /// The program ended by itself with the exit code 0.
    pub fn success(&self) -> bool {
        self.ending == RanEnding::Exited(Some(0))
    }
}

/// Starts a TeX program for a `latex` engine (EXT-271).
pub trait Programs: Send + Sync {
    /// Runs `program` (a bare name such as `lualatex`, found in the TeX program folder the compile names) with `args` in the folder `dir`, with exactly the variables `env` and
    /// nothing of the caller's own, and ends it, with everything it started, after `limit`, or as soon as `cancel` is set (the run then ends as [`RanEnding::Cancelled`]; a start
    /// with the flag set already may end at once). `dir` is the only folder the program may write besides the null device. Fails only when
    /// the program cannot be started (it is missing, or the system cannot confine it).
    fn run(&self, program: &str, args: &[OsString], dir: &Path, env: &[(OsString, OsString)], limit: Duration, cancel: &AtomicBool) -> io::Result<Ran>;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(Ran);

    impl Programs for Fixed {
        fn run(&self, _: &str, _: &[OsString], _: &Path, _: &[(OsString, OsString)], _: Duration, _: &AtomicBool) -> io::Result<Ran> {
            Ok(self.0.clone())
        }
    }

    // spec: EXT-271
    #[test]
    fn ext_271_a_run_succeeds_only_when_the_program_ended_by_itself_with_zero() {
        let ran = |ending| Ran { ending, tail: String::new() };
        assert!(ran(RanEnding::Exited(Some(0))).success());
        assert!(!ran(RanEnding::Exited(Some(1))).success());
        assert!(!ran(RanEnding::Exited(None)).success());
        assert!(!ran(RanEnding::TimedOut).success());
        assert!(!ran(RanEnding::Cancelled).success());
        // the trait is object safe: a helper holds it as `&dyn Programs`
        let programs: &dyn Programs = &Fixed(ran(RanEnding::TimedOut));
        let got = programs.run("lualatex", &[], Path::new("."), &[], Duration::from_secs(1), &AtomicBool::new(false)).unwrap();
        assert_eq!(got.ending, RanEnding::TimedOut);
    }
}
