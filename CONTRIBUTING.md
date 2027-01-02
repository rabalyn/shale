# Contributing

Shale is built entirely by AI coding agents; the owner decides what it does, sets the specs and
reviews the changes. Read the notice at the top of the [README](README.md) first. If you do not
want to take part in a project made this way, that is a fair choice.

Reports, ideas and changes from other people are welcome. The rules below are the rules the agents
follow too ([`docs/spec/engineering.md`](docs/spec/engineering.md), FORGE, DEV and BUILD).

## Reporting bugs and ideas

Use the issue forms on GitHub: <https://github.com/rabalyn/shale/issues/new/choose>. There is a
form for a bug and one for a feature request. One problem or idea per issue. Look for an open
issue first and add to it when there is one.

Every open to-do of Shale is a GitHub issue (FORGE-004), so the issue list is the plan. Do not
report a security problem there, see Security below.

## How changes are made

- **Issue first.** Work starts from an issue (FORGE-005). Commits name it: `Refs #N`, or
  `Closes #N` in the change that finishes it. `no-issue:` is only for a typo or a formatting fix.
  `scripts/land.sh` refuses a commit without one (FORGE-008).
- **Spec first** ([ADR-0001](docs/decisions/0001-spec-driven-development.md)). The behaviour is
  written as a row in [`docs/spec/`](docs/spec/README.md) before the code. The row is `SHOULD BE`
  while planned and becomes `IS NOW`, with the test name, in the change that makes it true. A test
  that checks a rule carries its ID in the name or in a `// spec: ID` comment.
- **No warnings** (DEV-001, BUILD-004). `cargo fmt --check`,
  `cargo clippy --all-targets --locked -- -D warnings`, the same with `--features bench` (the benchmark harness, BUILD-035) and `cargo test --locked` must be clean. Run tests with empty XDG folders (DEV-047): `T=$(mktemp -d); XDG_CONFIG_HOME=$T/config XDG_DATA_HOME=$T/data XDG_CACHE_HOME=$T/cache XDG_STATE_HOME=$T/state cargo test --locked`; test builds never use your real folders either way.
  Do not silence a warning with `#[allow]`; ask instead.
- **Every code path gets a sensible test** (DEV-003). Mail and CalDAV are tested against real
  servers in podman test stacks (DEV-005). If a good test is hard to write, propose developer
  tooling in an issue first (DEV-004).
  The real window is tested by scenarios in `tests/ui/` (`scripts/ui-tests.sh`, in a podman fence); run them on demand
  when you change a screen: `scripts/land.sh` and the Forgejo CI do not (DEV-097, `tests/ui/README.md`).
  When a rule holds for all inputs (a round trip, a bound, "never leaves the vault"), write it
  once as a property test (`proptest`, set up by `src/property_test_support.rs`, DEV-042) instead
  of adding more examples; keep example tests for specific cases. A change to a property of a spec
  rule changes the rule's row in `docs/spec/` too, or a commit message says
  `rule-unchanged: <ID> <why>` (a rename, a faster generator); `scripts/land.sh` checks it (DEV-043).
- **Docs in the same change** (DEV-006, DEV-018). Check the README, `docs/FEATURES.md`, the specs,
  the user guide in `docs/userguide` and the screenshots, and update what the change made stale.
  Add an entry to `docs/changelog-pending/` (not to `CHANGELOG.md`).
  The guide's media have limits (BUILD-044): a picture is lossless WebP made by `docs/screenshots/regen.sh`, at most 1920 x 1200 pixels (so no recipe `size =` beyond that), 200 KiB and 14 MiB all together; a clip (`docs/screenshots/clips.conf`) is at most 1280 x 720 and 1 MiB, and clips and sounds together stay under 3 MiB. A medium that does not fit is made smaller or shorter.
- **Lines of code.** `cargo run --example loc_report -- --out target/loc-report.md` writes a
  Markdown report of the lines of code of the project (production and test code, comments, blank
  lines, per feature and featureset, the share of tests, and a chart of the lines per tag) from the
  module tree of `src/main.rs` (DEV-044, DEV-046). A new top-level module goes into a `[[set]]` of `tools/loc-report/featuresets.toml`,
  or the report lists it under "Other" and its test fails. The big features that came with a tag are
  named by hand in `tools/loc-report/milestones.toml` (DEV-129); the chart shows them as numbered markers. `scripts/land.sh` keeps
  [`docs/loc-report.md`](docs/loc-report.md), `docs/loc-history.svg`,
  `docs/loc-history.tsv` and `docs/loc-features.tsv` current (DEV-045: every landing commits fresh ones), so
  nobody commits these files by hand.
- **Binary size.** [`docs/size-report.md`](docs/size-report.md) shows what occupies the Linux release
  binary, by crate group, with a pie chart and a history per version (BUILD-045). `scripts/make-tag.sh` and
  `scripts/make-release.sh` make it (`scripts/size-report.sh` builds with a linker map, which takes minutes), so
  nobody commits those files by hand.

## Translations

A language is one file, `i18n/<tag>.ftl`; copy `i18n/en.ftl`, translate it and send it as a pull request. The guide
note [Translating Shale](docs/userguide/Translating%20Shale.md) says how to try it before.

## Pull requests

Pull requests are welcome, and optional. Shale's git and CI live on the owner's own Forgejo, and
the `main` on GitHub is a mirror of it, so a pull request is not merged on GitHub. The owner takes
your branch and lands it with `scripts/land.sh`, which merges it, runs the checks and pushes
`main` (FORGE-011, [ADR-0016](docs/decisions/0016-local-landing.md)); all its checks run even after
one failed, so you hear about every failure at once (`scripts/land.sh --check-only <branch>` is the
same check without landing, FORGE-024). Your commits and their authorship stay in the history. The pull request is then closed with a note.

The [pull request template](.github/pull_request_template.md) lists the checks. An issue with a
clear description is often as useful as a pull request.

## Labels

- `bug`: something does not work. `kind/feature`: user-visible behaviour. `kind/engineering`:
  code quality, tests, CI, tooling. `kind/process`: how the project works.
- `area/*`: the part of Shale (editor, mail, calendar, search, and so on).
- `platform/windows`: only on Windows. `performance`: speed and memory. `accessibility`: a barrier
  for people with disabilities.
- `security`: a security finding, such as one from `cargo audit` (BUILD-021).
- `question`: waits for the owner's decision.
- `proposal/tooling` and `tooling/accepted`: a tooling proposal and its acceptance (DEV-004).
- `forgejo-pr`: a pull request of the Forgejo era, imported as an issue (FORGE-012).

## Licence

Shale is free software under the GPL-3.0-or-later ([`LICENSE`](LICENSE),
[ADR-0024](docs/decisions/0024-gpl-licence.md)). Your contribution is under the same licence.

## Conduct

Be kind and civil. See the [code of conduct](CODE_OF_CONDUCT.md).

## Security

Report a vulnerability privately, not in a public issue. See [SECURITY.md](SECURITY.md).
