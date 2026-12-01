# UI tests: scenarios and the runner

The scenarios of the UI tests (DEV-088 .. DEV-093, #885, epic #888) are the sections of `tests/ui/<area>.conf`.
`scripts/ui-tests.sh` runs them, each one alone in the fence of [`tests/ui-env/`](../ui-env/README.md) (an internal network, a fresh
profile, only its test stacks reachable), and writes a report.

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
| `stacks` | the test stacks it talks to: `mail`, `caldav`, `forgejo` (reached by name inside the fence, DEV-085) |
| `reset` | `yes` when it changes the data of its stacks: they are reset to their seeded data before the next scenario that needs them |

The checks of a script (DEV-080, DEV-081) are what make a scenario a test:

- `expect:@label`, `absent:@label`, `waitfor:@label` (the label is drawn / is not; tried again until `timeout:N`, default 20 s)
- `expect-file:path`, `expect-file:path~text`, `absent-file:path` (a vault-relative path with `/`)
- `timeout:N` sets the timeout of the waits and checks after it; `dump` lists every drawn text to the log, to find a label

A run passes when shale exits with 0 and the result file says `"ok":true`; otherwise the report shows the failed step, what was
expected and what was seen, the picture of the window when it failed and the log. A scenario that passes only sometimes is a bug
(DEV-058): find the missing wait, do not retry it.

Every scenario names at least one spec row it covers. Add a scenario when you add a behaviour, and read
`scripts/ui-tests.sh --coverage` to find rows that have none yet.
