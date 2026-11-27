# Spec: Command line (CLI)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target.
Format: [ADR-0001](../decisions/0001-spec-driven-development.md). Decision: [ADR-0050](../decisions/0050-cli.md) (#662, owner decisions 2026-11-26). Each command's own behaviour stays in its feature spec (BOOK, SITE, SYNC, UPD, MAIL); this file holds what they share: the layout, the exit codes, the output, where a command runs, the locks and the credentials.
Tests are named `file.rs::test_fn` (all under `src/`).

## Layout and parser

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| CLI-001 | **Verb groups.** `shale <group> <verb> …`: `export` (`pdf`, `docx`, `site`), `publish` (`site`), `import` (`files`), `sync` (`now`, `status`), `update` (`check`, `install`), `vault` (`check`), `mail` (`fetch`), and the single words `status`, `completions`, `help`; hidden `dev` (`screenshot`, `record`, `bench`). The dotted path (`export.site`) is the action's id everywhere (IPC, MCP). `shale [<path>]` keeps opening a vault. | SHOULD BE | `cli/` | |
| CLI-002 | **One table.** The commands, their arguments, options, help texts, `--dry-run` support and placement (CLI-016) are one hand-written table (`cli/table.rs`); the parser, `shale help <command>`, `--help`, the shell completions and the list of actions over IPC are read from it. There is no clap. The parser does no output and no exit, so it is tested. | SHOULD BE | `cli/table.rs`, `cli/parse.rs` | |
| CLI-003 | **Global options:** `--vault <folder>`, `--json`, `-q`, `--dry-run`, `--instance auto\|require\|never\|start`, `--wait`. An option a command does not support is a usage error (exit 2), never ignored silently; `--dry-run` on a command that cannot do one is exit 2. An unknown command or option, a missing value or argument, and a second vault folder are usage errors with the usage of that command on stderr. | SHOULD BE | `cli/parse.rs` | |
| CLI-004 | **Which vault a command acts on**, the first that applies: `--vault`; the vault that holds the source path; the vault that holds the current folder; the vault the running Shale has open; otherwise exit 2 naming the options. A command that changes a vault never falls back to the vault opened last. | SHOULD BE | `cli/vault.rs` | |
| CLI-005 | **The old forms** `shale --export-pdf <folder> <file>` and `shale export-site …` are rewritten to the new commands (`export pdf`, `export site`, `publish site`) and print one note on stderr that names the new form; after two releases they exit 2 and name the new form. | SHOULD BE | `cli/legacy.rs` | |

## Output and exit codes

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| CLI-006 | **stdout holds the result only.** Progress, warnings and errors go to stderr; `-q` silences progress and warnings, not errors. | SHOULD BE | `cli/mod.rs` | |
| CLI-007 | **`--json`** prints one JSON document on stdout, the same bytes as the reply over the socket: `{"result":{"action","dryRun","outcome","warnings","failed"}}` or `{"error":{"code","message","data":{"kind","exit"}}}`. | SHOULD BE | `cli/output.rs` | |
| CLI-008 | **Exit codes:** 0 done, 1 failed, 2 usage, 3 partly done, 4 needs a sign-in (or the keyring cannot be reached), 5 no running Shale with `--instance require` or a protocol version mismatch, 6 busy (a task or a lock is held), 7 refused (only the app can do it, or `SHALE_UPDATES=off`), 130 interrupted with Ctrl-C. They replace the exit codes of BUILD-019, SITE-012 and SITE-066. | SHOULD BE | `cli/exit.rs` | |
| CLI-009 | **Windows runs from a console.** A console launcher `shale.com` next to `shale.exe` starts it, waits for it and passes on its exit code; the child is held in a Job object so closing the console does not leave a sync running behind. Without it `cmd` does not wait for the windows-subsystem `shale.exe` (BUILD-042). | SHOULD BE | `src/bin/shale-com.rs`, `scripts/` | |

## Where a command runs

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| CLI-010 | **Placement.** Exports, `vault check`, `update check` and `sync status` run in the CLI process. `sync now` and `import files` go to the running Shale when it has the vault open, else run in the CLI under the vault lock (CLI-013). `publish site`, `update install`, `mail fetch` go through the running Shale, else run in the CLI under `instance.lock`. Sign-ins, wizards and SSH key creation are app only: exit 7 naming the place in the app. | SHOULD BE | `actions/` | |
| CLI-011 | **`--instance`.** `auto` (default) uses a running Shale where CLI-010 says so and runs headless otherwise, and never starts a window; `require` sends every command to the running Shale (exit 5 when none runs, after the window has saved unsaved typing); `never` runs headless even when a Shale runs; `start` opens the window when none runs and then sends the command (#754). | SHOULD BE | `cli/instance.rs` | |
| CLI-012 | **One core per action.** Each action has a typed request, outcome and failure in `actions/` and one core function that the window (`ShaleApp::run_action`, buffers and the open vault) and the CLI (files on disk, `Vault::open`) both call; a contract test per action checks that the headless run and the run through a fake instance give identical stdout, stderr and exit code. | SHOULD BE | `actions/` | |
| CLI-013 | **The vault lock.** A shared/exclusive lock file per vault in the device-local data folder, outside the synced tree. The window holds it shared while the vault is open; sync, import and vault fixes take it exclusive, in the window and headless alike. A window that opens a vault a headless sync holds says "Syncing from the command line…" and opens it when the lock is free; a command that finds the lock held is exit 6. | SHOULD BE | `fsutil.rs`, `actions/lock.rs` | |
| CLI-014 | **`instance.lock` guards per-user state only** (config, mail store, outbox, tokens, the installed program). A command that writes `config.toml` takes it; a sync of one vault from cron never keeps the window from starting. `sync status` runs git with `--no-optional-locks`. | SHOULD BE | `instance.rs` | |

## The socket

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| CLI-015 | **A user-only socket replaces the TCP hand-over port** (owner decision). Linux and macOS: a Unix domain socket `ctl.sock` in a folder with mode 0700 (`$XDG_RUNTIME_DIR/shale`, else the data folder); Windows: a named pipe of the user with a DACL for this user only, no remote clients, first instance only. Both ends check the kernel-reported peer user and refuse another one. `instance.port` and the secret in it are gone. | SHOULD BE | `instance/socket.rs` | |
| CLI-016 | **Newline-delimited JSON-RPC 2.0** with the methods `shale/hello` (protocol version, the open vault), `window/open` (what DATA-015 hands over), later `actions/list`, `actions/run`, `tasks/list`, `tasks/cancel`. A line over 64 KiB, a read that takes over 5 s, a connection over the cap of 8 and a line that is not JSON-RPC are dropped without an answer. A version mismatch is told as "restart Shale" (exit 5). | SHOULD BE | `instance/socket.rs` | |
| CLI-017 | **No method returns or accepts a secret.** Tokens, passwords and keys never cross the socket, the command line or the environment of a command. | SHOULD BE | `instance/socket.rs` | |
| CLI-018 | **A long job over the socket is a busy-registry task** (JOB-001): a CLI-started sync is the same task as **Sync now**, with progress and Cancel in the window. Ctrl-C cancels only a cancellable task that this connection started. | SHOULD BE | `actions/run.rs` | |

## Credentials and safety

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| CLI-019 | **No sign-in without a window.** A command never starts a sign-in (git hosting tokens, IMAP OAuth2, social tokens, SSH key creation): it refuses with exit 7 and names the settings page. Stored credentials are used: git through askpass and ssh-agent (`BatchMode=yes`, `GIT_TERMINAL_PROMPT=0`); a keyring that cannot be reached is exit 4. | SHOULD BE | `actions/` | |
| CLI-020 | **Process hardening runs first** (SEC-019), before the command is dispatched. | SHOULD BE | `main.rs` | |

## Commands

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| CLI-021 | `export site <out> [--dry-run]`, `publish site [--take-over] [--dry-run]`, `export pdf <note\|folder> -o <file>` and `export docx <note> -o <file>` do what SITE-009 to SITE-016, SITE-066, BOOK-011 and DOCX-0xx say, through CLI-002. | SHOULD BE | `actions/export.rs` | |
| CLI-022 | `vault check` prints the findings of VAULT-028 and ends 0 with none, 3 with findings; `--fix` (phase 3) renames through the routine of VAULT-016 under the vault lock. | SHOULD BE | `actions/vault.rs` | |
| CLI-023 | `update check` prints what UPD-001 finds and ends 0; `update install` goes through the running Shale or runs under `instance.lock`; with `SHALE_UPDATES=off` it is exit 7. | SHOULD BE | `actions/update.rs` | |
| CLI-024 | `sync now` runs the sync of SYNC-013 for the vault and prints what was uploaded and downloaded; `sync status` prints whether the vault is a repository, its remote, and what a sync would do, without taking a git lock. | SHOULD BE | `actions/sync.rs` | |
| CLI-025 | `import files <files…> --folder <f> [--tag <t>]` imports as the import dialog does (IMP-xxx) under the vault lock; `mail fetch` fetches IMAP into the mail store (owner decision: "mail import" means this). | SHOULD BE | `actions/import.rs`, `actions/mail.rs` | |
| CLI-026 | `status` prints the running Shale's version, vault and busy tasks, or says none runs (exit 5 with `--instance require`). | SHOULD BE | `actions/status.rs` | |
| CLI-027 | `completions <bash\|zsh\|fish\|powershell>` prints a completion script generated from the table. | SHOULD BE | `cli/completions.rs` | |

## MCP

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| CLI-028 | `shale mcp` is a stdio adapter that maps `tools/list` and `tools/call` onto the catalogue, written by hand with `serde_json` (no SDK, no HTTP). It forwards to the running Shale, or runs in-process. It answers the stateless current protocol and the legacy handshake. | SHOULD BE | `cli/mcp.rs` | |
| CLI-029 | **MCP is off by default** (a setting). A destructive tool is marked in the catalogue and needs a confirmation in the Shale window, never in the chat; the window shows when an AI tool is connected; with no window, MCP refuses destructive and app-only actions. | SHOULD BE | `cli/mcp.rs`, `app/` | |
| CLI-030 | The catalogue's own contract: every action has an entry in the table, a spec row in its feature spec, a contract test (CLI-012) and a line in the user guide. | SHOULD BE | `cli/table.rs` | |
