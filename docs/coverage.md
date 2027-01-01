# Test coverage and gaps

Spec: DEV-003 (coverage is measured and the gaps are tracked), DEV-010 (the ratchet), DEV-128 (the local check before a tag). Measured on
2026-11-21 on the branch of #463 with `cargo llvm-cov` 0.9.1 on Rust 1.100.0, the normal `cargo test`
(2,519 tests run, 2,426 of them in the main binary; the 64 ignored ones, the real-server suites of
DEV-005, are not run) and no `notes/` test vault. Functions come from the lcov file; it holds no
regions, so there is no Regions row (`cargo llvm-cov report` prints them).

| | Covered | Total | Percent |
|---|---:|---:|---:|
| **Lines** | 86,102 | 90,955 | **94.66 %** |
| Functions | 13,588 | 14,494 | 93.75 % |

## How it is measured

- CI: the `coverage` job of `.forgejo/workflows/ci.yml`, started by hand only (ADR-0094: it does not fit the memory limit of the
  runner for now). It installs `cargo-llvm-cov`, runs the tests, prints the table per file into the log, writes `lcov.info`
  (no artifact: upload-artifact is a JavaScript action, which the job containers do not run) and checks the ratchet. The
  coverage of a tag is measured on the owner's computer (below).
- Locally (needs `rustup component add llvm-tools-preview` and `cargo install cargo-llvm-cov --version 0.9.1 --locked`;
  about 10 to 15 minutes): `scripts/coverage-check.sh`. The CI job runs the same script, so the options (the ignore regex of
  #1121 among them) are in one place. It builds the programs before it runs the tests, so that two compilers of `shale` never
  run at once (BUILD-084). It prints the table per file, writes `lcov.info`, and checks the ratchet: the total, the limit
  (baseline minus 0.5), the distance to it, a warning below 0.2 points above the limit (CI runs on arm64 in a container, its number
  differs a little: add tests first) and, when it fails or warns, the files with the most uncovered lines. For a browsable report:

  ```sh
  cargo llvm-cov report --html --ignore-filename-regex '_tests/'   # target/llvm-cov/html/index.html, line by line
  ```

- Test code is not counted: `cargo llvm-cov` leaves out `*_tests.rs` and `tests/` itself, the option `--ignore-filename-regex '_tests/'` the files in
  folders like `src/addon_caldav/env_tests/` (#1121).
- The numbers are the unit and UI tests only. The ignored suites against real servers
  (`addon_caldav::env_tests`, `mail_env`) are not in them; they reach more of the network code (see "Biggest
  gaps"). `cargo llvm-cov --locked -- --ignored addon_caldav::env_tests` with the stacks up measures them.

## The local check before a tag (DEV-128)

No CI job of a tag measures the total (ADR-0094; before, one did, and a total below the limit stopped a release after its tag was
made: v0.9.0, 94.08 %, 94.16 % needed). So the check is made on the owner's computer:

- `scripts/land.sh` (landing and `--check-only`) measures the total when the change touches `*.rs`, a `Cargo.toml` or `Cargo.lock`
  and fails below the limit, directly after the instrumented test run. That run replaces the normal `nextest run` step (the tests run
  once; it uses `cargo nextest run` in the environment of `cargo llvm-cov show-env --sh`, target folder `<git dir>/land/target-cov`;
  the profile file name is show-env's without its `%p`, one pooled file per test binary and merge slot: nextest starts a process per
  test and a file per process would be about 8,800 files; the report is made in the same environment; the test times of that run are
  not kept). The instrumented build comes first; the normal `nextest build` follows it only when real-server suites will run (they need
  the normal binaries and start then), so two compiles never run at once. `LAND_COVERAGE_MODE=separate` keeps the normal step and runs the instrumented one before it.
  The report counts every program it finds in the target folder, also one of an earlier build with other sources, as code never
  run. So the instrumented build first removes the programs of the workspace and the profile data (`coverage-check.sh with-env
  --clean`; the built dependencies stay), and the run of the tests removes old profile data only (`with-env --fresh`) (#1907).
  Not needed for documents or scripts, not repeated for code that has a passed record, skipped (with a note, no record) for a change
  of add-on crates only, and `--skip-coverage` leaves it out for the owner's word. A missing `cargo-llvm-cov` is an error with the
  install command.
- A pass is recorded in `<git dir>/land/coverage-passed.tsv` by a hash of the code (`*.rs`, `Cargo.toml`, `Cargo.lock`,
  `rust-toolchain*`, the baseline; not the package version), so the version bump of a tag, the changelog and documents keep it valid.
  `scripts/coverage-check.sh passed [REF]` shows it.
- `scripts/make-tag.sh` and `scripts/make-release.sh` stop, before they change anything, when `origin/main` has no such record, and
  name the command. After an add-on-only landing, or a code change that was landed with `--skip-coverage`, run
  `scripts/coverage-check.sh` in a checkout of `origin/main` first.

## Diff coverage, a report (DEV-098)

The ratchet looks at the total only, so a branch can land a few hundred untested lines unseen. `scripts/land.sh
--coverage-report <branch>` (also with `--check-only`) therefore runs the tests once more instrumented
(`cargo llvm-cov nextest --lcov`, its own target folder) and `scripts/diff-coverage.sh` lists, per file, the new or
changed lines of `src/**/*.rs` that no test ran. By hand, with the `lcov.info` of the commands above: `bash scripts/diff-coverage.sh lcov.info origin/main HEAD`. It is a report: it never fails a landing, and it is skipped with a note when `cargo llvm-cov` is
missing. It is opt-in because the instrumented run is an extra run of the tests (#882); when the coverage check of DEV-128 measured in the
same landing it reuses that run's lcov file and runs nothing more.

## The ratchet (DEV-010)

`.forgejo/coverage-baseline` holds one number, the total line coverage in percent. The job fails
when the total is more than 0.5 points below it (the half point absorbs differences between machines
and tests that depend on timing). The job log says when the total is a point or more above the
baseline. To raise it, in the same change that added the tests:

1. run `scripts/coverage-check.sh`,
2. write the printed total (two decimals) into `.forgejo/coverage-baseline`,
3. update the table above and the date of this page when the change is large.

Lowering the number needs a reason in the commit message (code that is deleted, or code that cannot
be tested without tooling and an issue for it).

## Coverage per file

Lowest first (the 25 lowest of 215 files; 18 files are at 100 %). The lowest files are test helpers
that only the ignored podman suites run, the `--screenshot`/`--record`/`--keys` tooling, process
start-up and real OS calls (see "What remains" below).

| File | Lines | Missed | Line coverage |
|---|---:|---:|---:|
| `src/app/screenshot.rs` | 125 | 65 | 48.00 % |
| `src/settings/data.rs` | 27 | 14 | 48.15 % |
| `src/env_lock.rs` | 60 | 31 | 48.33 % |
| `src/pdf/tex/pdf_text.rs` | 152 | 75 | 50.66 % |
| `src/settings/help.rs` | 25 | 12 | 52.00 % |
| `src/data_usage/cleanup.rs` | 42 | 8 | 80.95 % |
| `src/secrets.rs` | 483 | 90 | 81.37 % |
| `src/main.rs` | 222 | 41 | 81.53 % |
| `src/media/output.rs` | 101 | 17 | 83.17 % |
| `src/app.rs` | 2,802 | 436 | 84.44 % |
| `src/app/mail.rs` | 162 | 25 | 84.57 % |
| `src/social/images.rs` | 130 | 20 | 84.62 % |
| `src/social/demo.rs` | 147 | 22 | 85.03 % |
| `src/app/tex_setup.rs` | 124 | 18 | 85.48 % |
| `src/pdf/tex/import.rs` | 317 | 46 | 85.49 % |
| `src/script.rs` | 354 | 49 | 86.16 % |
| `src/data_usage/dialog.rs` | 198 | 27 | 86.36 % |
| `src/pdf/tex/archive.rs` | 286 | 37 | 87.06 % |
| `src/social/markup.rs` | 252 | 32 | 87.30 % |
| `src/pdf/tex/ctan.rs` | 105 | 13 | 87.62 % |
| `src/pdf/tex/settings_ui.rs` | 281 | 34 | 87.90 % |
| `src/layout.rs` | 918 | 111 | 87.91 % |
| `src/link_assist.rs` | 520 | 59 | 88.65 % |
| `src/instance.rs` | 236 | 26 | 88.98 % |
| `src/social/feed_ui.rs` | 819 | 89 | 89.13 % |

## Biggest gaps

**What remains (2026-11-21, 94.66 %).** What is still uncovered is mostly test helpers that only the
ignored podman suites run (`env_lock.rs`, `pdf/tex/pdf_text.rs`, `wl_drop/fake_compositor.rs`,
`social/fake_server.rs`), the `--screenshot`, `--record` and `--keys` tooling (`app/screenshot.rs`,
`script.rs`, `recorder.rs`, the `--view` demo set-up in `app.rs`), process start-up (`main.rs`,
`instance.rs`) and real OS calls (the `secret-tool` keyring backend in `secrets.rs`, the sound card
output in `media/output.rs`). The numbered list below is the history of the earlier gaps.

The first ten are ordered by how much a silent bug costs (data loss, wrong mail or calendar state),
not by line count. **Tooling** means a plain test is not sensible and a helper (DEV-004) should be
proposed to the owner first; **test** means a plain unit or UI test is enough.

1. **Closed (#56): `vault.rs` `relocate` / `rewrite_drawing` (link rewrite, VAULT-016), 39 lines**: tests now cover a note changed after the scan, an unreadable note and a drawing that cannot be written; `trash` and `restore` onto a taken name were already tested. Original gap: the
   `failed_rewrites` branches (lines 914, 929, 951 to 952: a note or drawing that changes on disk
   between planning and writing, a write that fails) have no test, and neither do `trash` and
   `restore` when the name is taken (1056 to 1088: "already there; the trashed copy stays"). Test:
   rename a note whose referrer is made read-only or edited meanwhile, and check `failed_rewrites`,
   that the other files are rewritten and that nothing is lost; restore into an occupied name. Kind: test.
2. **Closed (#56): `fsutil.rs` `rename_noreplace` fallback (now `rename_noreplace_fallback`, tested directly) and `open_private_log`**; original gap: the
   path for systems without `renameat2` (hard link, then the exists check) is never run, yet every
   rename, trash and restore relies on its guarantee. Test: split the fallback into a function that
   takes "renameat2 unavailable" as an argument and check the three outcomes (new name, name taken,
   directory). Kind: test (small refactor).
3. **`mail/ops.rs` `exec_move`, `copy_then_delete`, `exec_expunge`**: closed (#58, DEV-004). The
   pretend IMAP server has the switches `move_cap`, `uidplus`, `no_copyuid` and `fail_every`
   (every `COPY`, `STORE` or `EXPUNGE` answered `NO`); `mail/ops.rs` tests cover the copy that the
   server refuses, the mark and the expunge that fail (the mail then exists in both folders and
   the mark is undone), verification by Message-ID with one mail not found, and "delete forever"
   without UIDPLUS. A Dovecot variant was not needed: the fake reaches the same client branches.
4. **`mail/imap_client.rs` response parsing (`skip_value`, `skip_value_open`, `parse_fetch`,
   `parse_untagged`) and `append`**: closed (#57, MAIL-220, MAIL-221). Unit tests feed the parser
   odd but legal answers (literals, nested lists, NIL, escaped strings) and broken ones (also cut
   off after every byte, in a thread that must finish); a loopback `Wire` tests literals, NUL bytes,
   long lines and early ends; the pretend server has the switches `append_noise`,
   `append_cut_before_plus` and `append_answer` for the APPEND failures. One real gap found: a
   line longer than the limit passed when it arrived in one chunk; fixed.
5. **`mail/imap_sync.rs` `real_factory`, `connector_for_account`, `connect_with_retry` and `mail/send.rs`
   `connector_for_account`, `connect_with_retry`, `smtp_settings`**: closed (#57, MAIL-222,
   MAIL-223), except the keyring paths. Counting auth factories test the retry; loopback ports
   (`closed_port`) and the pretend servers test refused connections and untrusted certificates;
   the settings mapping is checked. Not tested: `auth_factory` for a password account without a
   session password (it asks the real keyring; a fake keyring seam in `secrets.rs` would be
   needed) and the OAuth2 token fetch itself (covered in `mail/oauth.rs`).
6. **`calendar/dav.rs` `discover`, `request_bytes_opts`, `write_error`, `delete_event`** (the file is gone): closed (#59, CAL-019, CAL-020).
   The client has since left the host (#1023, EXT-199): its cases are the CalDAV add-on's, run on a fake host with a pretend server
   in `crates/shale-addon-caldav/src/*_tests.rs`, and the curl-level ones (a raw socket that is not HTTP, a redirect loop, a cut-short answer) are in
   `http_curl.rs` against the scripted loopback server `http_curl::tests::mock_http_with`. Originally: well-known and principal discovery with redirects and the words
   for 401, 403, 412 and 5xx are reached mainly by the ignored `addon_caldav::env_tests` suite. Test: a scripted
   HTTP server for the status and redirect cases (the "redirect and certificate rules" test of
   CALENV-002 shows the shape). Kind: test.
7. **`calendar/store.rs` `delete_occurrence`, `save_event`, `poll`, `default_trash_dir` (139 to 638)**:
   closed (#59, CAL-021, CAL-022): `calendar/store_failure_tests.rs`, with write failures made by a folder
   where the file should be (also holds for root, so no seam was needed). Originally: removing one date of a repeating event in a local calendar, saving to a read-only or missing
   directory, and the polling refresh. Test: a local calendar in a temp dir, delete one occurrence,
   save with the folder made read-only, poll after an outside change. Kind: test.
8. **`mail/gpg.rs` `trust_words`, `inv_recp_words`, `op_failure`, `signatures`, `decrypt` (301 to 691) and
   `mail/crypto.rs` `analyze`, `classify_entity`, `rank` (184 to 664), 135 lines together**: the words
   shown for an expired, revoked or untrusted key, a missing recipient key, a bad signature and an
   unsupported entity. A wrong word here misleads the person about whether a mail is safe. Test: with
   the GnuPG test kit make an expired key, a revoked key and a corrupted signature, and check each
   message. Kind: test. Done in #60 (DEV-012): status-line tests for the words and verdicts
   (`signatures`, `decrypt_failure`, `inv_recp_words`, `op_failure`, `trust_words`), real-key tests
   for good, bad, unknown, expired-key, expired-signature and revoked signatures and for
   encrypting to or signing with an expired or revoked key (the test kit's `pgp_sign_expiring`),
   `classify_entity` for odd and nested mails, and `best_key`.
9. **`app/drops.rs` `handle_drops` (291 to 447, 46 % covered before) and `import/wl_drop.rs` `event` (264 to 397,
   45 %)**: dropping files, folders and mails from other programs (Wayland data offers, MIME kinds,
   the import dialog). Done in #61 (DEV-012): `import/wl_drop.rs` is split into a protocol-free part
   (`Drag`, `Landing`, `is_repeat`) with unit tests and a thin Wayland glue; `app/drops_tests.rs` feeds
   `DropEvent`s and window-system files to `handle_drops` in the headless window (drop on a folder, a
   note, the editor, nowhere; into an open dialog; hover, refusal and busy hints; unusable drops; no
   vault; a drag inside the file list); the `--keys` step `drop:T:/a;;/b` drops files at a place.
   Done in #75: the drag of a calendar event (`CalDrag`) is fed the same way (payload plus pointer
   in the headless window): onto a folder, a note, the editor and nowhere, with and without a
   title, dropped back on the calendar (nothing imported), into an open Import dialog, with no vault
   and with no pointer; the tests check the event, calendar name and `.ics` the dialog holds and the
   note that Import writes. There is no write to the calendar in this branch (a dragged event is
   only imported), so there is no failure path of that kind. Done in #89: dragging in the file list
   (`app/tree_ui_tests.rs`: into a folder, next to a note, to the top, into itself or its child,
   where it already is, a name that is taken, off the list, a closed folder opening). What stays
   outside the tests is the Wayland glue itself (the calls on a real data offer). Measured on
   2026-11-15 on `99e8a6e` plus the tests of #75 and #89 (`cargo llvm-cov --locked --lcov`, 988
   tests): `app/drops.rs` 403 lines, 42 missed, **89.58 %** (before: 216 missed, 46.40 %); the total
   is 52,421 lines, 48,408 covered, **92.34 %** (functions 7,171 of 7,812, 91.79 %; regions 87,332
   of 94,673, 92.25 %). The total includes the other waves merged into `99e8a6e`, not only these
   tests. Measured again on 2026-11-16 with main (#90, #92) merged, 1020 tests: **92.39 %**.
   `.forgejo/coverage-baseline` is raised from 88.75 to 92.0, a little below the measured figure.
10. **`drawing.rs` `continue_drag`, `begin_drag`, `end_drag`, `click` (1450 to 1815), 270 lines, and
    `panels.rs` `modals`, `tasks_view`, `tree` (218 to 1110), 330 lines**: moving, resizing and
    rotating elements, the modal dialogs, the task list view and the folder tree. Test: headless UI
    tests with scripted pointer events as in `drawing/ui_tests.rs` (drag a rectangle, resize by a
    handle, shift-drag to constrain, drag after zoom), and one test per modal that opens it by its
    key, changes a value and closes it with Esc. Kind: test (large; split into issues per area).
    Done in #62: `drawing/pointer_tests.rs` (16 tests, DRAW-019) drives `begin_drag`,
    `continue_drag`, `end_drag` and `click` with real pointer events (select, Shift, move, zoomed
    drag, frame, corner resize with turn-over, text and scribbles, arrow ends, every shape tool,
    snapping, 45-degree lock, pencil, eraser, hand and Space pan, double-click editing) and found a
    bug (an arrow end dragged off its shape sprang back). `panels_ui_tests.rs` (8 tests,
    VAULT-023, VAULT-024, TASK-005) drives the quick switcher, Rename, New folder, Move to trash
    and Settings dialogs, the task list and the file tree. Done in #89: `dialogs_ui_tests.rs` (9
    tests) drives the file list's sort menu (name, modified, created; both directions), the
    Calendars dialog (add a local calendar, sample events, a bad and a good CalDAV address, Done,
    Cancel, Esc), the Event dialog (new event typed and saved, changed in place, Cancel, a date
    that does not exist, an end before the start), Export (the PDF on disk, an unwritable place, no
    place, Cancel), Import (a wrong folder, adding a file by path, the notes and the remembered
    folder and tags, Cancel), the mail accounts dialog (each wrong entry explained, a good
    account and the read settings saved, Cancel, Remove) and "Convert again" of the canvas
    question; `app/tree_ui_tests.rs` (5 tests) drives drag-and-drop in the file tree. Not done:
    the feed accounts dialog (already driven against pretend servers in `social/ui_tests.rs`, #63),
    the keyring and the real sign-in parts of the mail dialog (`mail/ui_tests.rs`), saving the sort
    choice to the settings file (the tests run without one), and the linear branch of the resize
    code, which only scribbles reach. Measured: `panels.rs` 1,553 lines, 137 missed, 91.18 %
    (before: 469 missed, 68.88 %).

More, in the order of the table:

- **`main.rs` `main`, `instance.rs` `show_already_running`: closed for everything that can be run
  without a window** (#63 part 2). The command line is read by `parse_args` (DEV-013, 7 tests), the
  lock check by `instance::claim` (DATA-012: owner, second start refused, stale file after a crash,
  broken data folder) and the start dialog is driven through the headless harness
  (`start_dialog_tests.rs`, VAULT-021, VAULT-022). What stays uncovered is `main` itself (the real
  window and event loop) and the little window of `show_already_running`: both need a real display.
  There is no hand-over of a second start's arguments to the running Shale (the second one only
  says it is running); that is a missing feature, not a missing test.
- **`reader.rs` `embed` (380 to 462, 63 %), `layout.rs` `welcome`, `view_header`,
  `paint_recovery_notice` (242 to 817), `graph.rs` `ui` (164 to 322, 68 %), `app.rs`
  `calendar_action`, `calendar_dialog_action`, `shortcuts`, `process_actions` (1420 to 1807),
  `mail/ui.rs` `handle`, `apply_compose_out`, `compose_send` (680 to 2301), `app/sync.rs`
  `after_sync`, `sync_tick` (84 to 223), `app/mail.rs` `mail_dialog_action` (56 to 143),
  `link_assist.rs` `after` (219 to 393, 83 %), `social/accounts_ui.rs` `sign_in`, `poll` (110 to
  161, 76 %)**: the app-level glue and the views. Test: UI tests that drive the action and check
  the state (the pattern of `mail/ui_tests.rs`). Kind: test. **Closed for the sign-in of the Feeds
  dialog and `mail/oauth.rs` `sign_in` / `wait_for_code` (#63):** the pretend browser
  (`mail/oauth_fake_tests.rs::pretend_browser`, `social/fake_server.rs::pretend_browser`) opens the login
  URL like a person would (approve, deny, wrong state, never answers); the Feeds dialog is tested
  against a pretend Mastodon and Bluesky server.
- **`opener.rs` `launch`, `open_url`, `open_recovery_folder` (17 to 293)**: starting the desktop's
  opener. Kind: tooling. **Closed (#63):** `FakeXdgOpen` is a recording fake `xdg-open` for one test
  thread (it never touches `PATH`); `opener.rs::real_opener_tests` check every SEC-006 rule through
  the real opener. **Closed (#77):** the same tests run on macOS (the fake replaces `open` like
  `xdg-open`) and on Windows (the fake takes the place of the `ShellExecuteW` call and records the
  file, SEC-022). Windows: compiled and linted from Linux, run only on the GitHub `windows` job.
- **Closed (#56): `config.rs` `save`, `load`, `config_path` (a test-only path seam) and `vault_state.rs` `reload_settings`** (`adopt_legacy` was tested already). Original gap: reading and writing the settings file and the first-start
  migration. Test: point `XDG_CONFIG_HOME` at a temp dir; save, load, a corrupt file, a read-only
  directory. Kind: test.
- **`import/tb_store.rs`: closed** (#63 part 2). `import/tb_fixture_tests.rs` generates Thunderbird profiles
  (`profiles.ini`, `prefs.js`, mbox and maildir folders, `.sbd` nesting, non-ASCII names, `.msf`
  indexes, flags, large and broken files); `import/tb_store/fixture_tests.rs` has 21 tests on them (IMP-018).
- **`mail.rs` `entity` (372 to 409), `parse_date` (349 to 363), `decode_charset` (108 to 126),
  `html_to_text`**: HTML entities, odd date formats and charsets in incoming mail. Test: table tests
  with real-world strings. Kind: test.
- **`social/images.rs`, `social/markup.rs`, `social/note.rs`, `social/bluesky.rs`**: 80 to 92 %; the
  picture cache workers and the error branches of the feed fetchers. Test: a scripted HTTP server as
  for the CalDAV status cases. Kind: test.
- **Keys and the sidebar** are at 97 to 100 %: `keys.rs` `reserved` (line 40), `sidebar_ui.rs`
  `cue_at`, `side_drag_tick` (75 to 263). Kind: test.
