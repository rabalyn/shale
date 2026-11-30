# ADR-0054: Confinement at the program chokepoint: every start has a policy or a reason

- **Status**: Accepted (2026-11-29: the owner decided the Windows backend)
- **Date**: 2026-11-29
- **Specs**: SEC-060, SEC-061 ([`docs/spec/features.md`](../spec/features.md)), SEC-037 (the TeX sandbox), BUILD-043
- **Issues**: SEC-B13 (embargoed batch, no public issue yet)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md) (spec-driven)

## Context

Shale starts external programs on data that other people made: `lualatex` and `biber` run what a template or a
bibliography carries, `pandoc` and `ffmpeg` read files from an import, `curl` fetches what an address names, `git`
reads a repository that may be someone else's. SEC-037 confined the TeX programs with a policy (Landlock on Linux,
`sandbox-exec` on macOS), but the other starts were plain `Command::new` calls (through `program::command`, which
only hid the console window on Windows), so nothing said which program was confined, which was not, and why.

## Decision

1. **One place starts programs**: `src/program.rs`. `program::confined(program, &sandbox::Policy) -> Command` starts a
   program inside the sandbox of the policy; `program::unconfined(program, Why) -> Command` starts one without, and
   the call has to name why. `Command::new` appears nowhere else (a source scan in `tests/no_console_window.rs`
   checks it, as it did for BUILD-043). `relaunch_command` stays the one plain exception for starting Shale again.
2. **`Why`** is a short list of reasons: `OpensForTheUser` (the opener hands a file to the person's own program),
   `InstallsShale` (the updater, the relaunch, `--instance start`), `UsersOwnTool` (`ssh-keygen`, `ssh-add`,
   `secret-tool`, the host key probe: the person's own home and keys are the point), `SystemSetting` (`reg`,
   `xcode-select`, `taskkill`), `TestOnly` (test builds and test support only), `DevTool` (the benchmark harness, BUILD-038: developer tooling on its own scratch repositories). There is no reason for "not yet": every start has a policy or one of these reasons, and a test fails for one without.
3. **The policy** (`sandbox::Policy`) is denied by default: `read`, `write`, `network`, plus `ports` (when the
   network is allowed, only these TCP ports), a `budget` (`cpu_secs`, `file_size`, `address_space` through
   `setrlimit` on Unix) and an `env` (`Inherit`, or `Clean(names)`: an empty environment with only the named
   variables). Every confined run on Unix also gets `RLIMIT_CORE` 0, whatever the budget says, so a program killed at
   its limit or crashing on hostile input leaves no core dump of its memory (`PR_SET_DUMPABLE` is not used: `execve`
   resets it, and clearing it earlier would break the writing of the user namespace's id maps).
4. **The backends** are per system, and `sandbox::support()` says what each one does (SEC-061):
   - **Linux**: Landlock for files (ABI 1 and up), TCP connect and bind (ABI 4), the ports of the policy (ABI 4), and
     the scope of abstract unix sockets and signals (ABI 6); a user and network namespace of its own for a
     program with no network where the system allows one (it closes UDP, which Landlock does not cover).
   - **Unix sockets** (SEC-060, SEC-B13 I-14): Landlock to ABI 7 does not govern `connect()` to a unix socket with a
     *path*, so a hijacked pandoc, ffmpeg or TeX could reach the session's D-Bus (`/run/user/<uid>/bus`) and have
     `systemd --user` start a program with no sandbox. A **seccomp-BPF filter**, installed last in `pre_exec`
     (`PR_SET_NO_NEW_PRIVS` is set by Landlock's step), makes `socket(AF_UNIX, …)` and `io_uring_setup` fail with
     `EPERM` (an io_uring can make a socket with `IORING_OP_SOCKET`, bypassing the `socket` call). `socketpair`
     stays: both ends are inside the program. The filter is written by hand with `libc` (no crate), built before the
     fork, and has rules for x86_64 and aarch64; a system call of another architecture (32-bit code on x86_64, whose
     `socketcall` would bypass the number check) and one with the x32 bit fails with `EPERM`, and any other
     architecture gets no filter (logged). A name is not a socket: `getaddrinfo` still resolves through `/etc/hosts`
     and a UDP query to a resolver. `Policy::unix_sockets` is an **allowlist** of socket files and socket folders
     (empty by default); a non-empty one opts a program out of the filter, only for one that talks to a daemon of the
     person (gpg with the socket folder of its home, git with its askpass folder and `SSH_AUTH_SOCK`) and for every
     policy with a network, which names the sockets of the name lookup that are there (nss-resolve and nscd; curl falls
     back to UDP only where it can read the resolver's files), each with a comment naming the reason.
   - **Hidden roots** (SEC-060, SEC-B13 I-14): the filter cannot say *which* socket, so a program with a non-empty
     allowlist could still reach every socket file of the person: the session bus (and from it `systemd --user`), the
     system bus (polkit), `docker.sock`, X11, tmux, an editor's server. It gets a user and mount namespace of its own
     (and a network namespace when it has no network; merged with the one of the offline policies): `/` is made
     recursively private, and a fresh tmpfs covers each hidden root, `/run`, `/var/run`, `/tmp`, the home and
     `$XDG_RUNTIME_DIR` (one inside another is covered with it). Below them only what the policy names exists: its
     `read` places are bound back read-only, its `write` places and the allowed sockets read-write, from `O_PATH`
     descriptors opened before the cover. Landlock is built as before and its rules are tied to inodes, so the binds
     keep working; hiding takes away only what Landlock cannot, the sockets. Everything that allocates is done before
     the fork (the plan: names, descriptors, the order of the binds); `pre_exec` makes system calls only, and enters
     the working directory again through the new tree (the old one would lead round the tmpfs with `..`). A program
     that is not Landlocked could undo the cover with `umount`; one that is cannot (Landlock refuses mount changes),
     and `/proc/<pid>/root` of Shale is refused by its ptrace rule. Where an ordinary user may not make the
     namespaces (user namespaces off, Ubuntu's AppArmor restriction), a probe child at first use says so; the program
     then starts as with the filter alone, `sandbox::support()` says "unix sockets of the desktop are reachable: user
     namespaces are off" and the one-time notice names the program. Not covered: abstract sockets before Landlock ABI
     6 for a policy with a network (the scope and, offline, the network namespace cover them otherwise), and the places
     that are not roots (`/var/tmp`, `/dev/shm`, `/mnt`).
   - **macOS**: `sandbox-exec -p <profile>` with an SBPL profile made from the policy, with `network-outbound` rules
     for the ports. The profile denies by default, which includes unix sockets (they are `network*` to it), so
     nothing else is needed there; each entry of `unix_sockets` adds `(allow network-outbound (remote unix-socket
     (path-literal "…")))` (or `(subpath "…")` for a folder), and a policy with the whole network gets
     `(deny network-outbound (remote unix-socket))` after `(allow network*)` first. No blanket unix-socket rule.
   - **Windows** (owner decision 2026-11-29): **low integrity** through a **trampoline**. `std::process::Command`
     cannot start a process with a token of its own, and a `Child` cannot be made from the handle that
     `CreateProcessAsUserW` returns, so `program::confined` returns a command that starts **Shale's own executable**
     as `shale --confine-exec [--write <folder>]… [--memory n] [--cpu n] -- <program>` (the caller's arguments
     follow the program; streams, environment, working directory and `CREATE_NO_WINDOW` are the caller's).
     `main` hands this start to `sandbox/windows.rs` before anything of the app, and the trampoline: (1) puts itself
     in a job object (`KILL_ON_JOB_CLOSE`, the budget's memory as the process limit, its CPU seconds as the job's
     user time limit); (2) labels each existing write folder low (`SetNamedSecurityInfoW`, `(ML;OICI;NW;;;LW)`) while
     it still has the medium token, which is why the trampoline does it and not the parent (no race with the start,
     and the policy stays the only thing the parent passes); (3) lowers its own token to `S-1-16-4096` (lowering
     one's own level is allowed and permanent) and disables all privileges; (4) starts the program with
     `std::process::Command`, which inherits token and job, and ends with its exit code (125 when a step failed,
     the program is then not started). A restricted token proper (`CreateRestrictedToken`) cannot be applied to a
     running process, so what the trampoline achieves is **low integrity and no privileges**, nothing more. This
     confines **writes** (a low process cannot write what has the medium level, which is every file, key and process
     of the person's by default), **not reads, not the network**, and the budget's file size has no counterpart. The
     label of a write folder stays and lets every process of low integrity on the computer (a browser's renderer, say)
     write there, so the trampoline is used **only when every write folder lies below `std::env::temp_dir()`**
     (`labels_allowed`: canonical paths, component by component; temp itself, a sibling, `..` and links out fail). A
     policy with any other write folder (the vault of the git sync, the TeX tree, `GNUPGHOME`) runs unconfined as
     before, and the notice names the program and says its write folder is not a temporary folder. An **AppContainer**
     (reads and network too) comes later.
   - Where a system cannot confine, the program runs as before, the About line says so, and the first such start of a
     session raises one notice naming the program.
5. **The reasons are in the code, not in a document**: a reader of a call sees the policy or the `Why`.

## Consequences

- Every new start of a program has to decide; a plain `Command::new` or a bare `unconfined` fails a test.
- `NotYetConfined` was a debt that was visible and counted; SEC-B13's later steps paid it down and the variant is gone (see Status below).
- The TeX policy and behaviour are unchanged; only the way the command is made moved into the chokepoint.
- **Windows confines writes only, and only programs whose writes all go to temporary folders**, through the trampoline above: `support()` reports `files` true, `network` false
  and the missing reads and network, so Settings → Help says "partly confined". A program started with the
  trampoline costs one more process start (Shale's own executable, which does nothing but the steps above).

## Status after SEC-B13

Every start of a program in Shale's code now has a policy (`program::confined`) or a named `Why` (`program::unconfined`);
`Why::NotYetConfined` is gone and `tests/no_console_window.rs` keeps it so. The importers have budgets and neutralisation
(SEC-056 to SEC-059). The caller table, the tests and what stays open (Windows confines writes only, the macOS profiles are
only text-tested, the fallback without user namespaces, abstract sockets below Landlock ABI 6, the programs that are
unconfined by reason, the Matrix SDK's missing streaming cap) are the spec row
[SEC-062](../spec/features.md), with SEC-060 and SEC-061 for the details.

SEC-B14 closed one of those gaps: under the hiding of the desktop's sockets, `ssh` found every root-owned file of its
system `Include` chain owned by nobody and refused it. `sandbox/overlay.rs` now binds a private, user-owned, read-only copy
of each such file over it (the whole chain, not only `ssh_config.d`; SEC-060). git and gpg check no owner of a system
configuration file, so they need nothing.

## Alternatives

- **A wrapper type that every caller must use for confinement, with a `Drop` check.** More code at every call
  site for the same guarantee a source scan gives.
- **AppContainer first on Windows.** Confines reads and the network too, but needs a package identity,
  capability SIDs and ACL changes on every folder the program reads; the restricted token with low integrity is
  the smaller first step.
