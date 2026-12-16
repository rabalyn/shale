# UI tests: scenarios and the runner

The scenarios of the UI tests (DEV-088 .. DEV-093, #885, epic #888) are the sections of `tests/ui/<area>.conf`.
`scripts/ui-tests.sh` runs them, each one alone in the fence of [`tests/ui-env/`](../ui-env/README.md) (an internal network, a fresh
profile, only its test stacks reachable), and writes a report.

## When it runs

On demand only (DEV-097, [ADR-0060](../../docs/decisions/0060-ui-tests-of-the-real-window.md)): you or a session run
`scripts/ui-tests.sh` when you want the answer, for example before a change of a screen and before a release. `scripts/land.sh` and
the Forgejo CI do not run it. What they run, when the files of the fence, the runner or the scenarios change, is the podman suite
`ui_env` (the tests of the fence and the runner, with a smoke run). Linux and podman only; the UI of macOS and Windows stays manual.

## Running

```sh
cargo build --release                          # the runner builds nothing
scripts/ui-tests.sh                            # every scenario
scripts/ui-tests.sh smoke                      # an area (tests/ui/smoke.conf)
scripts/ui-tests.sh demo-vault-opens           # one scenario
scripts/ui-tests.sh DEV-080                    # the scenarios that cover a spec row
scripts/ui-tests.sh --list [SELECTION]         # what would run (area, name, stacks, spec IDs; tab separated)
scripts/ui-tests.sh --coverage                 # the spec rows with and without a scenario (markdown)
scripts/ui-tests.sh --repeat 20 smoke          # hunt a flake; a scenario is never retried on its own
scripts/ui-tests.sh --shale FILE --out DIR --time-limit 60
```

The report goes to `target/ui-report/` (emptied first, when it is empty or holds an earlier report): `report.html` (a static page),
`report.md`, `junit.xml`, and per run its `.log`, `.json` (the `--result` file, DEV-083), `.png` and, on a failure, `-failed.png`
(DEV-082). The exit code is 0 when every run passed, 1 when one failed, 2 for a usage or scenario error (a file that does not parse is
named with its line). It needs podman, the image of `tests/ui-env/` (built by the first run) and `jq`. The stacks that the picked
scenarios name are started once (`tests/<stack>-env/<stack>-env.sh up`) and stopped at the end, also after Ctrl+C; stacks that were
running before stay up. The tests of the runner itself are `tests/ui_tests_script.rs`; its run of `smoke` is in suite `ui_env`
(`.forgejo/scripts/env-tests.sh`).

## Reading the report

Open `target/ui-report/report.html` (or `report.md`). It lists the counts, then per run its area, name, result, duration and spec
IDs; a failed run shows the failed step, what was expected and what was seen, and links its log and `-failed.png` (the window when
the check failed). CI tools read `junit.xml`. The last table is the spec coverage: per spec file, the rows a scenario names and the
IDs that none does. A failed run: look at the picture and the log, add `dump` before the step to list every drawn text, fix the
app or the label; run `scripts/ui-tests.sh --repeat 20 <name>` to see whether it is a flake, then add the missing `waitfor:`.

## Writing a scenario

```ini
# tests/ui/<area>.conf: the format of docs/screenshots/recipes.conf
[a-name]
# the name: letters, digits and -, unique across all areas
steps = waitfor:@Some label|click:@Some label|expect:@Another label
spec  = DEV-080 DEV-081
```

| key | meaning |
|---|---|
| `steps` | **required**: the `--keys` script (BUILD-007, `src/script.rs`): steps joined by `\|`; a target is `x,y` or `@label` (a text drawn in the window; `@label#2` the second) |
| `spec` | **required**: the spec rows (IDs of `docs/spec/*.md`) the scenario checks, separated by spaces or commas; the coverage table counts them |
| `view` | `--view`, a view to open (see `docs/screenshots/recipes.conf`) |
| `size` | window size, default `1360x840` |
| `vault` | a folder below `tests/ui/fixtures/` that is copied for the run (`dot-git` becomes `.git`, `dot-gitignore` `.gitignore`); default: the demo vault |
| `env` | `NAME=value` words; `_` is a space. `TZ=UTC` and `SHALE_FAKE_NOW=2026-11-15T10:00:00` are always set, a scenario may override them |
| `config` | a file below `tests/ui/fixtures/` (for example `config/keybinding.toml`) that is the `config.toml` of the fresh profile, and the run keeps its settings file (DEV-101): bad TOML, an edit from outside and keybindings of the file can be tested. Without it a script run keeps no settings file |
| `remote` | a folder below `tests/ui/fixtures/` that holds a **bare repository** (DEV-110): it is copied fresh for the run and mounted read-write at `/remote`, so the scenario can use the absolute path `/remote` as the remote of git sync (SYNC-004) and test push, pull and conflict copies without a stack. Fixtures: `remote-notes` (two commits, `Alpha.md` "remote text", `Second.md`, `Server note.md`) and `remote-empty`. The vault should have no `.git` of its own (a foreign `.git` is not trusted, SYNC-076); the wizard and Advanced → Connect make one. `env = SHALE_UI_NO_GIT=1` runs the scenario on a computer without git (DEV-108) |
| `events` | patterns that the **event log** of the run (DEV-132) must hold, **in this order**, other events may lie between them, separated by ` ; `; a pattern is `key=value` words that one log line must all match: `kind=ui what=modal id=settings open=true ; kind=ui what=modal id=settings open=false`. A value is compared as the log writes it (`open=true`, `f=35`) and has no space and no `;`. The run gets `--events /out/<name>.jsonl` and the log stays in the report folder (DEV-138). The log of a run without content has no typed text, no note names and no toast text, so patterns check kinds and ids (`kind=ui what=toast`, `kind=state what=note_saved`, `kind=vim mode=insert`) |
| `never` | patterns in the same syntax that **no** event may match (a dialog that must not flash open, `kind=ui what=toast`); either key makes the run write the log, and a failure says "event log: ..." with the pattern and the last events |
| `events-content` | `yes` (needs `events` or `never`): the log also holds typed text, note paths and toast texts (`--events-content`, DEV-135), so patterns can name them; default `no` |
| `stacks` | the test stacks it talks to: `mail`, `caldav`, `forgejo` (reached by name inside the fence, DEV-085) |
| `mail-oauth` | `<account id> <user name>` (needs `stacks = mail`): the runner signs the user in at the mail stack's pretend OAuth2 provider just before the run (`mail-env.sh oauth-token`) and seeds the refresh token into that account of the settings file (DEV-112, DEV-115). **A debug binary only**: run with `--shale target/debug/shale`; a release binary never accepts a seeded token. The account itself comes from `config` (`config/mail-oauth.toml`, token address `http://localhost:18080/default/token`, which the fence forwards to the provider, DEV-114) |
| `mail-oauth-revoked` | `yes` (needs `mail-oauth`): the provider is restarted after the token was made (`mail-env.sh revoke`), so the token is dead when the run starts. No `reset = yes` is needed: the stack's mail is not changed |
| `server` | `<name> <stack> <verb> [word…]`, repeatable: a command the runner may run for the step `server:<name>` (DEV-105, DEV-106); see below. Needs `reset = yes` and the stack in `stacks` |
| `reset` | `yes` when it changes the data of its stacks: they are reset to their seeded data before the next scenario that needs them, or at the end of the run when none does (also after Ctrl+C), so no later run or other suite starts from the changed data |

The checks of a script (DEV-080, DEV-081) are what make a scenario a test:

- `expect:@label`, `absent:@label`, `waitfor:@label` (the label is drawn / is not; tried again until `timeout:N`, default 20 s)
- `expect-config:text`, `absent-config:text` check the settings file of the profile (`\n` in the text is a line break); `write-config:text` replaces it, as another program would (CFG-013). They need `config` (DEV-102)
- `expect-file:path`, `expect-file:path~text`, `absent-file:path` (a vault-relative path with `/`), `absent-file:path~text` (the file exists and does not hold the text; a missing file fails it, so use `absent-file:path` for no file)
- `expect-pdf:path~text`, `absent-pdf:path~text` check the **text of the pages** of a PDF of the built-in export (DEV-116): its deflated page streams are read back, so the words of a note can be checked (`expect-pdf:exports/Report.pdf~Numbers`). The text must stand on one line of the page; the Typst engine (glyph numbers) and text drawn as outlines (math, the hand-drawn font) give none. A missing file fails `absent-pdf`
- a `|` inside a step is written `\|` (`text:[[a\|b]]`, `expect-file:T.md~\| a \| b \|`) and a backslash `\\`; a backslash before another character stays as it is (DEV-081)
- `timeout:N` sets the timeout of the waits and checks after it; `dump` lists every drawn text to the log, to find a label
- `wait:N` only waits: it does not repaint the window, so a result that arrives meanwhile may be missing from the picture; wait for a label with `waitfor:@…` instead

Past the dialogs of an export (DEV-117 to DEV-120, #965, `exports.conf` has the examples):

- **Word**: the image has the real pandoc at `/opt/pandoc/pandoc`, not on the default `PATH` (a run finds none). `env = PATH=/opt/pandoc:/usr/local/bin:/usr/bin:/bin` makes it found; a .docx is checked by its zip names (`expect-file:exports/Report.docx~word/document.xml`).
- **Site**: `vault = site-publish-vault` (publish address `/remote`, a fixed vault ID) with `remote = remote-empty` (or `remote-notes`, a branch of another author) and `env = XDG_DATA_HOME=/vault/.data SHALE_FAKE_DATA_DIR=/vault/.data` puts the publish repository inside the vault (a script run has no data folder of its own: the publish repository goes to a temporary one unless `SHALE_FAKE_DATA_DIR` names it): the site is `.data/shale/vaults/<id>/publish/content/…` (the ID is in `.shale/history-id` of the fixture). The remote itself cannot be read.
- **LaTeX**: `vault = export-tex-vault` and `env = SHALE_FAKE_DATA_DIR=/vault/.texdata` make the pretend TeX of the screenshots (TEX-034) the managed TeX Live; the "compile" writes a one-page pretend PDF (`%PDF-1.4`).
- **A running export**: `env = SHALE_UI_SLOW_JOBS=30000` makes every task that the indicator lists at once wait that many milliseconds (at most 60000) before its job starts, in a `--keys` script run only (DEV-117). The dialog shows the running export; Esc (or Cancel) stops it at once and the next one can start. Without a cancel the scenario would wait the whole time, so cancel every scenario that sets it.

A scenario may start a second process (DEV-103, DEV-104): `env = SHALE_SCRIPT_INSTANCE=1` makes the window the running Shale of its profile (it takes the lock and the socket like a normal start), and the step
`spawn-mcp:{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"export.site","arguments":{"out":"/tmp/site","vault":"/vault"}}}` starts `shale mcp` (the binary under test, in the same
profile and fence) and sends it that request, a line of JSON without `|`; it stays connected until the run ends. `shale mcp` runs only when the settings file has `mcp_enabled = true`
(`config`). The window then asks "Let an AI tool run this?" for a tool that changes things (CLI-029); the next steps answer it (`waitfor:@Allow`, `click:@Deny`). What `shale mcp` answers is not read: the
scenario checks what the window shows. See `settings.conf` for the examples.

A scenario may change the data of a test server while the window runs, for a conflict (an event changed on the server and in Shale, CAL-004). The window is in the fence and cannot run
the stack scripts, so it asks the runner: the scenario prepares a command with a key, and the step `server:<name>` asks for it and holds the script until the runner has run it.

```ini
server = rename-lunch caldav change-event work Server_lunch Server_lunch_by_others   # a _ in a word is a space
steps  = …|timeout:60|server:rename-lunch|timeout:20|click:@10:00 Server lunch|…
```

- The runner runs `tests/<stack>-env/<stack>-env.sh <verb> <words>` (under the stacks' lock, DEV-034). Only the commands in the table `SERVER_VERBS` of `scripts/ui-tests.sh` can be prepared
  (now `caldav:change-event <calendar> <title> <new title>`, DEV-107, and `forgejo:add-key`, DEV-170: it registers the public key that the wizard made in the run, which the scenario puts in the request folder with `env = HOME=/server/home`; the runner gives the command the host path of that folder as `SHALE_UI_SERVER_DIR`); a key never holds a command of its own. To offer another, add the verb to
  the stack script with its tests, then to the table.
- The step carries only the name. The window writes `<n>.req` into a folder of its own (`SHALE_UI_SERVER_DIR`, mounted at `/server`), the runner compares the name with the scenario's keys,
  runs the command and writes `<n>.done` (`ok`, or `failed (exit N)` and the end of its output, which fails the run). At most 20 requests per run. What a command printed is in `<name>.server.log` of the report.
- The step waits up to `timeout:N` (default 20 s) for the answer; the stack script may wait for the lock, so use `timeout:60` for the step and put the usual timeout back after it.
- The command changes the stack, so the scenario needs `reset = yes` and the stack in `stacks`; a mistake in the key or a step without a key is exit 2 before anything runs.
- A step `server:` outside a run of this runner fails the run (there is no runner to answer), so the step is harmless in a person's own window.

A run passes when shale exits with 0 and the result file says `"ok":true`; otherwise the report shows the failed step, what was
expected and what was seen, the picture of the window when it failed and the log. A scenario that passes only sometimes is a bug
(DEV-058): find the missing wait, do not retry it.

To add one: pick the area file (or make `tests/ui/<area>.conf`), write the section, check it with
`scripts/ui-tests.sh --list <name>`, run it with `scripts/ui-tests.sh <name>`, and open the picture of the report to see that it shows
what you meant. A scenario needs no new test of its own: the runner's tests (`tests/ui_tests_script.rs`) check the files, and
`dev_093_the_real_scenarios_name_only_rows_that_exist` checks the spec IDs.

Every scenario names at least one spec row it covers. Add a scenario when you add a behaviour, and read
`scripts/ui-tests.sh --coverage` to find rows that have none yet.

## Replaying an event log

`shale --screenshot out.png --replay events.jsonl` (or `--record`; never together with `--keys`) feeds the **input** of a `shale-events`
log (DEV-132) back into the window, frame by frame (DEV-147): keys, pointer moves and buttons, scroll, focus, and typed text when the
log was made with `--events-content` (else as many `x`, with a note on stderr). The `ui`, `state`, `step` and other lines of the file
do nothing, so a log from outside can do no more than input. **A log you did not make yourself is untrusted:** replay it only in the
fence (`tests/ui-env/ui-env.sh run … -- --screenshot /out/x.png --replay /logs/e.jsonl`, with the file mounted read-only), which has no
network and a fresh profile. Another format or version is refused before a window opens (exit code 2); the run's own `--events` and
`--result` work as usual.
