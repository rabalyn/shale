# ADR-0055: Confinement at the program chokepoint: every start has a policy or a reason

- **Status**: Accepted (2026-11-29: the owner decided the Windows backend)
- **Date**: 2026-11-29
- **Specs**: SEC-060, SEC-061, SEC-062 ([`docs/spec/features.md`](../spec/features.md)), SEC-037 (the TeX sandbox), BUILD-043
- **Issues**: SEC-B13, SEC-B14 (embargoed batches, no public issue yet)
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
     nothing else is needed there (an extension helper's profile is narrower still: only a listed set of Mach services,
     and the network outbound only, EXT-079); each entry of `unix_sockets` adds `(allow network-outbound (remote unix-socket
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
     before, and the notice names the program and says its write folder is not a temporary folder. **D1 revised (SEC-B14):** an
     **AppContainer** (reads and network too) now runs every program that can run in one, and this low integrity trampoline is
     the fallback for the rest and where the container cannot be made; see "AppContainer (SEC-B14)" below.
   - Where a system cannot confine, the program runs as before, the About line says so, and the first such start of a
     session raises one notice naming the program.
5. **The reasons are in the code, not in a document**: a reader of a call sees the policy or the `Why`.

## Consequences

- Every new start of a program has to decide; a plain `Command::new` or a bare `unconfined` fails a test.
- `NotYetConfined` was a debt that was visible and counted; SEC-B13's later steps paid it down and the variant is gone (see Status below).
- The TeX policy and behaviour are unchanged; only the way the command is made moved into the chokepoint.
- **Windows (SEC-B14)**: a program whose writes all go to temporary folders runs in an AppContainer (reads, writes and the network confined) where its policy allows, else through the low integrity trampoline above (writes only: `support()` reports `files` true, `network` false
  and the missing reads and network), and Settings → Help says "partly confined" either way. A program started with the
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

## AppContainer (SEC-B14)

D1 chose low integrity for Windows "first" and said an AppContainer comes later. SEC-B14 makes it: a program on Windows
now runs in **an AppContainer of Shale's own** where its policy allows, which confines **reads and the network** too, and
at the low integrity level of D1 only where it cannot (each case is named below, in SEC-060 and in the SEC-062 caller
table). The low integrity trampoline stays as it is (`--confine-exec` without `--appcontainer`); it is the fallback.

**Which kind of container: the ordinary AppContainer, not a Less-Privileged AppContainer (LPAC).** An LPAC drops the
`ALL APPLICATION PACKAGES` group from the token, so a program can read none of the system's folders (`System32`,
Program Files, the runtime libraries) unless each is granted to the LPAC's own SID, and a program of the person's
(pandoc, ffmpeg, `curl.exe`) loads dozens of system DLLs and the certificate store. The ordinary container reads those
by default (the Windows and Program Files folders carry an `ALL APPLICATION PACKAGES` read and execute entry) and
still has nothing of the person's: their profile, documents, keys and the registry's `HKCU` carry no entry for it.
Using an LPAC would mean a long list of permissions on system folders and a list that breaks with a Windows update;
the gain (system files that are not secret anyway) is small. Recorded as a later hardening if a program shows it is
worth it.

**The profile**: one per person, `Shale.Confined` (`appcontainer::PROFILE`) for every confined program except an
extension helper (which has its own, see the exception below), made with `CreateAppContainerProfile` on
the first use and reused (`ERROR_ALREADY_EXISTS` is "use it"); the SID is a function of the name
(`DeriveAppContainerSidFromAppContainerName`), so Shale, the trampoline and the cleanup agree without keeping it. The
profile has no capabilities of its own and holds no data; it is never deleted (a reinstall of Shale finds it). That it
could be made is looked at once per run of Shale (`container::profile_status`), and `sandbox::support()` says it.

**Capabilities** (`appcontainer::capabilities`): none for a policy without the network. With the network, by the kind of
address the connection goes to (`Policy::target`, below): `internetClient` (`S-1-15-3-1`) for the public internet,
`privateNetworkClientServer` (`S-1-15-3-3`) **alone** for a server of the local network (least permission: it
cannot then reach the internet, and the target is one address). The ports of a policy are not kept on Windows
(Landlock and the macOS profile keep them; a container has no rule for a port). An AppContainer cannot connect to
**this computer**: the loopback is closed to every container, and Microsoft's own guidance allows an app to use it only
as a development exemption (`CheckNetIsolation.exe LoopbackExempt`, `NetworkIsolationSetAppContainerConfig`, "used for
debugging purposes"): a setting of the whole computer's firewall that every program of that container would share and
that is made with an elevated tool. Shale does **not** make a loopback exemption and nothing in it needs administrator
rights. A policy with the network and *no named ports* (an http address for this computer, a pretend server of a
test) stays at the low integrity level, as does one whose target is the loopback.

**The target of a connection (`Policy::target`, SEC-060)**: `Public` (the default), `Private` or `Loopback`, set by the
caller from **the address the request is pinned to**, never from the URL's text: `netguard::classify` (the same
address classification as `is_public`, SEC-050: private, shared 100.64.0.0/10, link-local and unique local addresses
are private, 127.0.0.0/8, `::1`, an IPv4 loopback in an IPv6 address and the unspecified address are the loopback). The
requests for a stranger's address (`request_bytes_public`) are pinned to a public address and stay `Public`. The
CalDAV and CardDAV requests to the person's own server are pinned on Windows to the address the server's name
resolves to (`--resolve`, `netguard::pinned_target`, `dav::local_pin`), so the address that was classified is the one
curl connects to, and a name that resolves to a private address is private only for that address. A name with several addresses is pinned to the first one. A run behind a proxy (`https_proxy` for https, `http_proxy` for
http, then `all_proxy`, unless `no_proxy` names the host; `curl::proxy_for`): the connection goes to the proxy, so
the proxy's host is pinned and classified instead of the server's (a proxy on the loopback keeps the low integrity level).
Not classified (`Public`, as before): a name with no address. **Linux and macOS ignore the field**: no pin is made there and nothing
about their confinement changes (Landlock and the macOS profile name ports, not networks).

**How the program is started**: through the existing trampoline, which now starts the program with `CreateProcessW`
and `STARTUPINFOEX` with `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES` (the profile's SID, the capabilities) and a
`PROC_THREAD_ATTRIBUTE_HANDLE_LIST` of exactly the three standard handles, suspended, puts the process in the job object
(`KILL_ON_JOB_CLOSE`, the budget's memory and CPU limits) and resumes it. A direct start from Shale was the other
choice; it was rejected for the same reason D1 gave for the trampoline (`std::process::Command` cannot do it, and a
`Child` cannot be made from the handle of a `CreateProcessW` call), and because the trampoline is where the permissions
are added before the program starts and taken off after it ends, with the job closing in between whatever happens.
The trampoline stays outside the container and the job (it is Shale's own code at the person's rights); its death closes
the job and kills the program, so **kill on close keeps working**. After the program exits, the trampoline ends the job
(`TerminateJobObject`: no process of the program outlives its permissions) and then cleans up. The program gets the
caller's environment (the policy's clean environment is applied to the trampoline, which passes it on), the
caller's standard streams, and `CREATE_NO_WINDOW`; its working directory is the caller's when the container may enter
it, else the first write folder or the program's own folder (`appcontainer::child_cwd`).

**Files: permissions for the container's SID.** A container opens a file only where the access check also passes for its
SID (or `ALL APPLICATION PACKAGES`); the person's own folders have neither. So Shale adds explicit entries
(`GRANT_ACCESS` through `SetEntriesInAcl` and `SetNamedSecurityInfo`) for the SID, **for the time of a run**, and
takes them off again (`REVOKE_ACCESS`). This is a change of the ACL of the person's own files, which is persistent
if it is not undone, so the design is built round three rules:

1. **Narrowest first.** A file the policy names (the Word file to import, the one video to play, an archive) gets a
   read entry **on the file alone**, no inheritance. A folder gets an inherited entry only where it is a folder of
   Shale's (below the temporary folder: the work folder, written; an input folder it made, read) or the **install
   folder of the program** (read and execute), and never a broad one (`appcontainer::too_broad`: a drive, the
   profile or a parent of it, a folder directly in the profile such as Documents or the vault's usual home). Below the
   profile the install folder must also look like the program's own (`appcontainer::install_refusal`): a package
   manager's layout (`scoop\apps\<x>`, `AppData\Local\Programs\<x>`, `AppData\Local\Pandoc`,
   `AppData\Local\Microsoft\WinGet\Packages\<x>`) or a folder named like the program (`pandoc*`, `ffmpeg-7\bin`); never
   `AppData` and the folders directly in its `Local`, `Roaming` and `LocalLow` (browser profiles, Shale's own data), and
   Documents, Desktop, Downloads and OneDrive only below a folder named like the program. More than 20 000 entries is
   also too much. Anything refused runs at the low integrity level with the reason named. A
   permission on a folder goes onto **every file in it**, one by one (`SetNamedSecurityInfo` rewrites the inherited
   entries below), so a folder that may hold the person's thousands of notes is not an option; that is why `git` and the
   Word export, which read the vault, are not in the container (below). What `ALL APPLICATION PACKAGES` already reads
   (below `%SystemRoot%` and the Program Files folders) gets no entry at all. Copying an input into a folder of
   Shale's was considered and rejected as the default: it costs time and space for a long video, and a copy of a
   confidential file is itself a leftover; the file-alone entry reaches the same effect, is removed right after, and
   leaves the file's bytes where they were. (Where a later program needs a whole tree that is too big to grant, a copy
   into a run folder is the way, with the copy removed after the run.)
2. **Only for the run, and shared runs do not undo each other.** Before a run adds anything it writes a **lease** (a
   file in `%LOCALAPPDATA%\Shale\confine` naming the process id, the process's start time and the paths), and only
   then adds the entries; the entry on a path comes off when the run ends **only if no other live run's lease names
   the path** (two imports of one install folder at once), all with a named mutex held (`LedgerLock`), so a run
   cannot read the leases between another's check and its removal. The inheritance protection of a folder is not
   touched (neither the protected nor the unprotected flag is passed).
3. **A crash does not leave it for good.** A run killed (the trampoline's own death, a power cut) leaves its lease and
   its entries; the next run of any program in the container, and Shale at its start (`container::sweep_stale`, on a
   thread), find the leases whose process is gone (process id and start time both compared), take the entries off those
   paths that no live lease holds, and delete the lease. An entry that cannot be taken off (the file is locked) keeps its
   lease for the next try. The window in which the person's file carries an entry that is not wanted is the time of a
   run, or until the next start of Shale after a crash; the entry gives the container's SID, which no other program
   uses, access to the file.

Write permission is given **only below the temporary folder** (`write_reason`, the same rule as D1's label, and for the
same reason: what is written stays there), and the trampoline checks again that every path it is given is absolute and no
inherited entry goes on a broad folder (`check_grants`); the check that a write folder is below the temporary folder
is the parent's, because the trampoline's own environment is the program's (a private `TEMP`). A permission that
cannot be given (the path is gone, the file system keeps no permissions: FAT, some network shares) **fails the start with
125 and the program does not run**, as with every step of the trampoline (it does not run less confined).

One exception, decided on 2026-12-03 (#1019, EXT-068): the data folder of an extension, exactly `<data>/shale/addons/<id>`
(`Policy::kept`, `kept_refusal`), is written and stays after the run. It gets no label and no lease: the container's SID has an
entry on it for good (read, write, delete, inherited), which the trampoline checks at each start and makes again when it is
missing. Shale made that folder and nothing of the person's is in it, so the reason for the rule above does not apply to it.
The entry is for the SID of the extension's own profile, `Shale.Addon.<id>` (EXT-078, #1031), not for the shared
`Shale.Confined`, so one extension's container cannot reach another's folder; the trampoline gets the name as `--profile`
and accepts only the profile of the one folder it keeps, each lease records its profile so the sweep takes entries off
for the right SID, and the profile is deleted when the extension is removed.

**Per policy**, as the policies are today (the caller table of SEC-062 names each):

| Program | Windows | Why |
|---|---|---|
| `curl` (downloads, update check, CTAN, mirror probe) with a port | container, `internetClient` | reads the system and the person's certificate file (one file entry), writes its output folder only when that is a temporary folder |
| `curl` of CalDAV/CardDAV, pinned to a private address (RFC 1918, shared, link-local, unique local) | container, `privateNetworkClientServer` only | the person's server on the local network (SEC-B14, `Policy::target`) |
| `curl` of CalDAV/CardDAV behind a proxy | the capability of the proxy's address (private: `privateNetworkClientServer`, public: `internetClient`) | the connection goes to the proxy, which is pinned and classified instead of the server (`curl::proxy_for`); a proxy on this computer is low integrity |
| a program whose input file's permissions the person cannot change | low integrity ("cannot give the container access to ...") | a read-only share, another owner's file or a network drive without the right to change permissions; decided before the start |
| a program in a folder that is not its own install (`AppData\Local`, Downloads, Documents ...) or with over 20 000 entries | low integrity ("a folder of the apps' data", "of the person's own files", "a folder with more than 20000 files") | a permission on a folder goes onto every file in it |
| `curl` of CalDAV/CardDAV, pinned to the loopback (127.0.0.1, `::1`) | low integrity ("its server ... is on this computer ...") | a container cannot connect to the loopback without an exemption that needs administrator rights, which Shale does not make |
| `curl` with no named port (an http address for this computer) | low integrity | a container cannot connect to the loopback |
| `tar` (TeX archives) | container, no capability | one archive file (read), the target folder (write, temporary) |
| pandoc, the Word import and the version check | container, no capability | the Word file (one file entry), the filter, the install folder (read), the work folder (write) |
| ffmpeg and ffprobe, the player | container, no capability | one input file (read), the install folder (read); no output |
| pandoc, the Word export | low integrity | reads the vault for the pictures: a permission on the vault would rewrite every file's entries |
| the TeX engines (`lualatex`, `tlmgr`, `kpsewhich`, `biber`, `luaotfload-tool`) | low integrity | read the whole TeX tree (tens of thousands of files); the managed tree's install writes outside the temporary folder: unconfined |
| the screen recorder's ffmpeg | low integrity if its folder is temporary, else unconfined | captures the screen (`Policy::desktop`), which an AppContainer has no access to |
| git (sync, history, LFS, publish) | unconfined (writes the vault) | writes outside the temporary folder: D1's rule, unchanged. git's `--version` probe has no vault: in the container when git is installed below Program Files, else low integrity |
| gpg, gpgconf (the throw-away home, the person's keys) | low integrity or unconfined | talk to `gpg-agent` over a loopback connection (Windows' unix-socket stand-in), which a container cannot make; the person's `GNUPGHOME` is a write folder outside temporary |
| Shale's own helper `shale --mermaid-layout` (SEC-064) | container, no capability | reads the system fonts and its own install folder, writes its font cache, which on Windows is `<temp folder>/shale/mermaid/` (MERM-021, owner decision 2026-12-01: a cache folder outside temporary would mean no confinement) |
| a script (`.bat`, `.cmd`: the TeX Live installer) | low integrity or unconfined | needs `cmd.exe` and the files of the person |

The decision is `appcontainer::decide(policy, facts)` (pure, tested on Linux with a made-up computer), made in the
parent at `launch` time so the notice and `support()` agree with what runs. `Policy::desktop` and `Policy::target` are the only fields this
adds; the rest is derived from `read`, `write`, `network`, `ports` and `unix_sockets`. A write folder outside the
temporary folder still means **no confinement** (the permission would stay on a folder of the person's), a program
that is not found or not an `.exe` goes low, and `/dev/null` (which the policies of the other systems put in `write`)
is ignored on Windows: with it counted, no policy ever passed the temporary-folder rule, so D1's low integrity level
was in effect used by none; it now is, for the policies that are otherwise temporary.

**Fallback**: where the profile cannot be made (`CreateAppContainerProfile` fails: a locked-down computer, a policy that
forbids it) every start takes the low integrity path of D1 and `sandbox::support()` says so: `how` "low integrity level,
writes only", `missing` "AppContainer is not available (the call and its error); reading files and the network are not
confined". With the container working, `how` is "AppContainer: files outside the policy and the network refused" and
`missing` names the programs that stay low or unconfined, so Settings → Help says "partly confined (…)" either way
(SEC-061). A permission that cannot be given at run time is not a fallback but a failed start (above).

**What is unverified until the first Windows run** (the code is written against the documented API and compiled and
clippy-checked for Windows, but only GitHub's Windows check runs it): that a container's token bypasses traverse
checking, so a granted file deep in a folder that carries no entry is reached; that `icacls` listings differ before,
during and after as the tests expect; that `CreateProcessW` with `lpCurrentDirectory` and the handle list works with the
std pipes of `Command`; that a console program in the container with `CREATE_NO_WINDOW` writes to the inherited pipes; and
the exact behaviour of the programs themselves (pandoc and ffmpeg in a container, `curl.exe` with Schannel and
`internetClient`). Windows runs `tests/windows_confinement.rs` (reads, writes, the network, the exit code and arguments,
the failed start, the cleanup after a normal end and after a killed trampoline, two runs that share a folder).

## Alternatives

- **A wrapper type that every caller must use for confinement, with a `Drop` check.** More code at every call
  site for the same guarantee a source scan gives.
- **AppContainer first on Windows.** Confines reads and the network too, but needs capability SIDs and ACL changes on every
  folder the program reads; the restricted token with low integrity was the smaller first step (D1), and SEC-B14 made the
  container once the leases and the cleanup were designed.
- **A Less-Privileged AppContainer, a copy of every input into a run folder, a permission on the vault, a permanent
  profile folder with the permissions in place.** Each weighed in "AppContainer (SEC-B14)" above.

## Amendment 2026-12-16: `/etc` is not read whole by curl and git (#1246)

The policies of this decision give every program the system folders, `/etc` among them. For `curl` and `git` that is
narrowed: they read the named entries of `/etc` that they use and not the folder (SEC-101, ADR-0065 amendment of the
same date). The other programs (pandoc, ffmpeg, gpg, the TeX tools, extension programs) keep the system folders as
decided here.

## Amendment 2026-12-30: the permissions of a run belong to a capability, not to the container (#1807)

A run's entries in the access lists of Windows named the container's own SID. Windows refuses a file whose list names one
container to every program at the low integrity level, also when the list allows it to the person. Shale's connection broker is
Shale's program at that level, and a git that signs in to a server may read Shale's program (it is the sign-in helper), so no other
run with a broker could start until the sync was over.

The entries now name **a capability of Shale's own for that profile** (`<profile>.Access`), which the start puts into the program's
token beside the capabilities for the network. Who gets in is the same as before: only a program that a process with the
person's rights starts with that very identity, and such a process could name the profile as well. Each profile has its own, so
extensions stay apart (EXT-078), and a folder that an extension keeps (EXT-068) stays with the container's own SID.

Not chosen: opening Shale's program to all app packages (wider than needed), a copy of Shale's whole program for
each run (time and disk space at every sync), and trying again (a sync can take minutes).
