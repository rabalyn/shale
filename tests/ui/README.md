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
| `stacks` | the test stacks it talks to: `mail`, `caldav`, `forgejo` (reached by name inside the fence, DEV-085) |
| `mail-oauth` | `<account id> <user name>` (needs `stacks = mail`): the runner signs the user in at the mail stack's pretend OAuth2 provider just before the run (`mail-env.sh oauth-token`) and seeds the refresh token into that account of the settings file (DEV-112, DEV-115). **A debug binary only**: run with `--shale target/debug/shale`; a release binary never accepts a seeded token. The account itself comes from `config` (`config/mail-oauth.toml`, token address `http://localhost:18080/default/token`, which the fence forwards to the provider, DEV-114) |
| `mail-oauth-revoked` | `yes` (needs `mail-oauth`): the provider is restarted after the token was made (`mail-env.sh revoke`), so the token is dead when the run starts. No `reset = yes` is needed: the stack's mail is not changed |
| `reset` | `yes` when it changes the data of its stacks: they are reset to their seeded data before the next scenario that needs them, or at the end of the run when none does (also after Ctrl+C), so no later run or other suite starts from the changed data |

The checks of a script (DEV-080, DEV-081) are what make a scenario a test:

- `expect:@label`, `absent:@label`, `waitfor:@label` (the label is drawn / is not; tried again until `timeout:N`, default 20 s)
- `expect-config:text`, `absent-config:text` check the settings file of the profile (`\n` in the text is a line break); `write-config:text` replaces it, as another program would (CFG-013). They need `config` (DEV-102)
- `expect-file:path`, `expect-file:path~text`, `absent-file:path` (a vault-relative path with `/`), `absent-file:path~text` (the file exists and does not hold the text; a missing file fails it, so use `absent-file:path` for no file)
- a `|` inside a step is written `\|` (`text:[[a\|b]]`, `expect-file:T.md~\| a \| b \|`) and a backslash `\\`; a backslash before another character stays as it is (DEV-081)
- `timeout:N` sets the timeout of the waits and checks after it; `dump` lists every drawn text to the log, to find a label
- `wait:N` only waits: it does not repaint the window, so a result that arrives meanwhile may be missing from the picture; wait for a label with `waitfor:@…` instead

A scenario may start a second process (DEV-103, DEV-104): `env = SHALE_SCRIPT_INSTANCE=1` makes the window the running Shale of its profile (it takes the lock and the socket like a normal start), and the step
`spawn-mcp:{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"export.site","arguments":{"out":"/tmp/site","vault":"/vault"}}}` starts `shale mcp` (the binary under test, in the same
profile and fence) and sends it that request, a line of JSON without `|`; it stays connected until the run ends. `shale mcp` runs only when the settings file has `mcp_enabled = true`
(`config`). The window then asks "Let an AI tool run this?" for a tool that changes things (CLI-029); the next steps answer it (`waitfor:@Allow`, `click:@Deny`). What `shale mcp` answers is not read: the
scenario checks what the window shows. See `settings.conf` for the examples.

A run passes when shale exits with 0 and the result file says `"ok":true`; otherwise the report shows the failed step, what was
expected and what was seen, the picture of the window when it failed and the log. A scenario that passes only sometimes is a bug
(DEV-058): find the missing wait, do not retry it.

To add one: pick the area file (or make `tests/ui/<area>.conf`), write the section, check it with
`scripts/ui-tests.sh --list <name>`, run it with `scripts/ui-tests.sh <name>`, and open the picture of the report to see that it shows
what you meant. A scenario needs no new test of its own: the runner's tests (`tests/ui_tests_script.rs`) check the files, and
`dev_093_the_real_scenarios_name_only_rows_that_exist` checks the spec IDs.

Every scenario names at least one spec row it covers. Add a scenario when you add a behaviour, and read
`scripts/ui-tests.sh --coverage` to find rows that have none yet.
