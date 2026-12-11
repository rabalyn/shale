//! The exit codes of every command (CLI-008).

/// How a command ended; the number is the process's exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// done
    Done,
    /// failed, with the reason on stderr
    Failed,
    /// a usage error: an unknown command or option, a missing value
    Usage,
    /// partly done: some of it failed
    Partly,
    /// needs a sign-in, or the keyring cannot be reached
    SignIn,
    /// no running Shale with `--instance require`, or a protocol version mismatch
    NoInstance,
    /// busy: a task or a lock is held
    Busy,
    /// refused: only the app can do it, `SHALE_UPDATES=off`, or notes with personal data nobody checked
    Refused,
    /// interrupted with Ctrl-C
    Interrupted,
}

impl Exit {
    /// Every exit, in the order of their codes: the help lists them from here.
    pub const ALL: [Exit; 9] = [Exit::Done, Exit::Failed, Exit::Usage, Exit::Partly, Exit::SignIn, Exit::NoInstance, Exit::Busy, Exit::Refused, Exit::Interrupted];

    /// What the code says, in a few words.
    pub fn meaning(self) -> &'static str {
        match self {
            Exit::Done => "done",
            Exit::Failed => "failed, the reason is on stderr",
            Exit::Usage => "the command line does not fit",
            Exit::Partly => "partly done",
            Exit::SignIn => "needs a sign-in, or the keyring cannot be reached",
            Exit::NoInstance => "no running Shale (with --instance require), or a version mismatch",
            Exit::Busy => "busy: a task or a lock is held",
            Exit::Refused => "refused: only the app can do it, updates are off, or the notes hold personal data nobody checked",
            Exit::Interrupted => "interrupted with Ctrl-C",
        }
    }

    pub fn code(self) -> i32 {
        match self {
            Exit::Done => 0,
            Exit::Failed => 1,
            Exit::Usage => 2,
            Exit::Partly => 3,
            Exit::SignIn => 4,
            Exit::NoInstance => 5,
            Exit::Busy => 6,
            Exit::Refused => 7,
            Exit::Interrupted => 130,
        }
    }

    /// The word a JSON error names the exit by.
    pub fn kind(self) -> &'static str {
        match self {
            Exit::Done => "done",
            Exit::Failed => "failed",
            Exit::Usage => "usage",
            Exit::Partly => "partly",
            Exit::SignIn => "sign-in",
            Exit::NoInstance => "no-instance",
            Exit::Busy => "busy",
            Exit::Refused => "refused",
            Exit::Interrupted => "interrupted",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CLI-008
    #[test]
    fn cli_008_the_exit_codes_are_the_documented_ones() {
        let all = Exit::ALL;
        assert_eq!(all.map(Exit::code), [0, 1, 2, 3, 4, 5, 6, 7, 130]);
        assert!(all.iter().all(|e| !e.meaning().is_empty()));
        let mut kinds: Vec<_> = all.iter().map(|e| e.kind()).collect();
        kinds.sort();
        kinds.dedup();
        assert_eq!(kinds.len(), all.len(), "every exit has its own name");
    }
}
