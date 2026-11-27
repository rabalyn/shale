---
features:
  - "Command line"
---
Shale can do some of its work without a window, from a terminal, a script or a cron job: write a PDF, write or
publish the site, check the names of a vault, ask for updates, look at the state of git sync. Back to [[Start here]].

`shale help` lists the commands and `shale help export site` explains one. Everything is read from one table, so
the help, the usage lines and the error messages always match.

# The commands

| Command | What it does |
|---|---|
| `shale export pdf <note or folder> -o <file.pdf>` | a note as a PDF, or a folder as a book ([[PDF]]) |
| `shale export site <output folder> [--dry-run]` | the vault as a Hugo site, without pushing it ([[Publishing a vault]]) |
| `shale publish site [--take-over]` | the site, pushed to the publish remote of the vault ([[Publishing a vault]]) |
| `shale vault check` | the files and folders whose names break on another system |
| `shale update check` | whether a newer Shale was released ([[Updates]]) |
| `shale sync now` | syncs the vault with git: commit, fetch, merge and push, like **Sync now** in the window ([[Git sync]]) |
| `shale sync status` | whether the vault is a git repository, and what a sync would do ([[Git sync]]) |

`shale <folder>` and the window's own options (`--screenshot`, `--size`) work as before. A folder that is named
like a command is opened as `shale ./export`.

# Which vault

A command that acts on a vault takes, in this order:

1. `--vault <folder>`;
2. the vault that holds the path you gave (`export pdf Notes/Plan.md`): the nearest folder above it with a
   `.shale` or `.obsidian` folder; a folder with none above it is a vault itself;
3. the vault that holds the folder you are in;
4. the vault that a running Shale window has open (not with `--instance never`).

Shale never falls back to the vault it opened last, so a job that runs from cron cannot touch the wrong one. When
none applies, the command ends with exit code 2 and says so.

# A running Shale, and the vault lock

Only one Shale window runs for you. A command finds it over a socket that only you can use (a Unix socket in your
runtime folder, a named pipe on Windows; no network port is opened). `--instance` says what to do with it:

| `--instance` | What it does |
|---|---|
| `auto` (the default) | uses the window where it helps (today: the vault it has open, rule 4 above) and works without one. It never starts a window, so cron and ssh never open a GUI. |
| `require` | needs a running Shale: exit code 5 when none runs, or when it is another version of the protocol ("restart Shale") |
| `start` | opens the window when none runs (the way a double click does, with the `--vault` folder if you gave one), waits for it and goes on as `require`. Needs a desktop session; exit code 5 when it cannot be started. See also **Start Shale when I log in** in [[Vault settings]]. |
| `never` | ignores a running Shale |

A vault has a lock that lives in your data folder, never in the vault. The window holds it while the vault is open,
and `sync now` needs it alone. So `shale sync now` while the window has the vault open ends with exit code 6 (busy);
with `--wait` it waits until the window lets go. In the other direction a window that opens a vault while a sync from
the command line runs waits for it ("Opening … (waiting for a sync from the command line)"), and Cancel stops the wait.

# Output, `--json` and exit codes

The result is on standard output. Progress and warnings are on standard error, and `-q` silences them (errors stay).
`--json` prints one JSON document instead of text: `{"result": {"action", "dryRun", "outcome", "warnings", "failed"}}`,
or `{"error": {"code", "message", "data": {"kind", "exit"}}}` when the command did not work.

| Exit code | Meaning |
|---|---|
| 0 | done |
| 1 | failed, with the reason on standard error |
| 2 | the command line does not fit (an unknown command or option, a missing value or argument) |
| 3 | partly done: `vault check` found names to fix |
| 4 | needs a sign-in, or the keyring cannot be reached |
| 5 | no running Shale, with `--instance require`, or a window of another version |
| 6 | busy: a task or a lock is held |
| 7 | refused: only the app can do it, or updates are off (`SHALE_UPDATES=off` or the setting) |
| 130 | interrupted with Ctrl-C |

`--dry-run` is accepted by the commands that can do one (`export site`) and is an error for the others.

# The old forms

`shale --export-pdf <folder> <file.pdf>` and `shale export-site <vault> <output folder>` (with `--dry-run` or
`--publish`) still work for two more releases: they are rewritten to the new commands and say so on standard error.
After that they end with exit code 2 and name the new command.

# On Windows

`shale.exe` has no console of its own, so `cmd.exe` would not wait for it and `%ERRORLEVEL%` would be wrong. The
download has a small console program, `shale.com`, next to it: it starts `shale.exe`, waits for it and passes its exit
code on. Typing `shale` in a console starts it (`.com` comes before `.exe`).

#userguide
