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
   `xcode-select`, `taskkill`), `TestOnly` (test builds and test support only), `DevTool` (the benchmark harness, BUILD-038: developer tooling on its own scratch repositories), and **`NotYetConfined`** for the programs that should get
   a policy and have none yet (`git`, `curl`, `pandoc`, `ffmpeg`, `gpg`, `tar`, `perl`, `tlmgr`). A test lists the
   files that still say `NotYetConfined`; the later steps of SEC-B13 convert them one by one and shorten the list, and
   a file cannot join it.
3. **The policy** (`sandbox::Policy`) is denied by default: `read`, `write`, `network`, plus `ports` (when the
   network is allowed, only these TCP ports), a `budget` (`cpu_secs`, `file_size`, `address_space` through
   `setrlimit` on Unix) and an `env` (`Inherit`, or `Clean(names)`: an empty environment with only the named
   variables).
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
     and a UDP query to a resolver. `Policy::unix_sockets` (default `false`) opts a program out of the filter, only
     for one that talks to a daemon of the person (gpg with gpg-agent, git with its askpass socket and ssh-agent), each
     with a comment naming the reason.
   - **macOS**: `sandbox-exec -p <profile>` with an SBPL profile made from the policy, with `network-outbound` rules
     for the ports. The profile denies by default, which includes unix sockets (they are `network*` to it), so
     nothing else is needed there; `unix_sockets` adds `(allow network-outbound (remote unix-socket))`.
   - **Windows** (owner decision 2026-11-29): a **restricted token** (`CreateRestrictedToken` with
     `DISABLE_MAX_PRIVILEGE`) at **low integrity** (`SetTokenInformation`, `TokenIntegrityLevel`, `S-1-16-4096`), the
     program started with that token (`CreateProcessAsUserW`). A write folder gets a low-integrity mandatory label
     (`SetNamedSecurityInfoW`, `LABEL_SECURITY_INFORMATION`) so that the program can write there. This confines
     **writes**, not reads, and not the network; an **AppContainer** (reads and network too) comes later.
   - Where a system cannot confine, the program runs as before, the About line says so, and the first such start of a
     session raises one notice naming the program.
5. **The reasons are in the code, not in a document**: a reader of a call sees the policy or the `Why`.

## Consequences

- Every new start of a program has to decide; a plain `Command::new` or a bare `unconfined` fails a test.
- `NotYetConfined` is a debt that is visible and counted. SEC-B13's later steps pay it down.
- The TeX policy and behaviour are unchanged; only the way the command is made moved into the chokepoint.
- **Windows is not confined yet in this step.** `std::process::Command` cannot start a program with a given
  token, and a `Child` cannot be made from a handle that `CreateProcessAsUserW` returns, so the backend needs either
  Shale's own spawn type for every caller or a small helper program that lowers its own token and then starts the
  target. That is the open point of this step; until it lands `support()` reports "not confined" on Windows with
  that reason, and the notice names the program.

## Alternatives

- **A wrapper type that every caller must use for confinement, with a `Drop` check.** More code at every call
  site for the same guarantee a source scan gives.
- **AppContainer first on Windows.** Confines reads and the network too, but needs a package identity,
  capability SIDs and ACL changes on every folder the program reads; the restricted token with low integrity is
  the smaller first step.
