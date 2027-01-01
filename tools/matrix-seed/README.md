# matrix-seed

Seeds Shale's Matrix test stack (rabalyn/shale#757, epic #764) and plays "the other device" of the
verification tests. A crate of its own (own `Cargo.toml` and `Cargo.lock`, not a member of Shale's package).

## The stack

The real-server tests of the Matrix client (`matrix_env`, spec CHAT-240, `crates/shale-addon-matrix/src/env_tests.rs`) run against a
persistent stack on the homelab, not a podman stack (owner decision, ADR-0045): Synapse, the Matrix
Authentication Service (MAS) and Keycloak as the upstream login, behind Caddy, on `matrix-test.`, `auth-test.`
and `sso-test.home.rabalyn.de`. LAN only, no federation, registration closed, seeded test users. It is deployed
by the gaia-ansible role `matrix_test`, whose playbooks are

- `playbooks/matrix-test-reset.yml`: wipes the stack,
- `playbooks/matrix-test-seed.yml`: runs `matrix-seed seed` (users, encrypted rooms, history, key backup),
- `playbooks/matrix-test-reseed.yml`: reset, then seed.

## Test values (never committed, never printed)

- `~/.config/shale-test/matrix-env.env`: written by the role: the servers and the test accounts
  (`SHALE_MATRIX_TEST_*`, with the MAS admin client the seeder uses).
- `~/.config/shale-test/matrix-seed.env` (and the recovery key file, the manifest): written by `matrix-seed`.
- In the Forgejo CI job container the same files are `/etc/shale-test/matrix-env.env` and
  `/etc/shale-test/seed/matrix-seed.env`.
- The tool finds them by `--env-file` and `--config-dir`, or by `SHALE_MATRIX_TEST_ENV_FILE` and
  `SHALE_MATRIX_TEST_CONFIG_DIR` (which `.forgejo/scripts/env-tests.sh` sets to the files it sourced, #975), or
  else in `~/.config/shale-test`.

Without them the tests print `SKIPPED`.

The Forgejo CI has a tenant of its own (#1103, CHAT-560): other users (`alice-ci`, `bob-ci`, `carol-ci`, named by the
`matrix-env.env` the runner mounts), so its devices are never the developer's. Its sessions are kept in
`/etc/shale-test/ci/state` (`SHALE_MATRIX_TEST_STATE_DIR` or `--state-dir`), its manifest and recovery key in
`/etc/shale-test/ci/seed` and its accounts in `/etc/shale-test/ci/matrix-env.env`: one kept folder that the runner's configuration mounts. Seed it once from a checkout on the runner's host:
`SHALE_TEST_ETC_DIR=<the folder that holds matrix-env.env, seed/ and state/> sh .forgejo/scripts/env-tests.sh matrix-seed seed`.

## Running

- `matrix-seed seed [--force]`, `status`, `verify-responder` (the other device of the verification tests),
  `sign-device` (that device signs another one without a comparison),
  `check-restore`; `--help` says the rest.
- The local stack of `tests/matrix-env` (DEV-178, #1349): `SHALE_MATRIX_TEST_LOGIN=password` in the env file (with `SHALE_MATRIX_TEST_<NAME>_PASSWORD` for alice,
  bob and carol, who are `anna`, `tom` and `grace` there) makes the tool log in with the homeserver's password login instead of the MAS admin API;
  `matrix-env.sh` writes that file into its own git-ignored folder, and `seed-stack` makes only what a real client must do there (cross-signing, key
  backup, one encrypted room). The behaviour for the homelab stack is unchanged (no `LOGIN` value: MAS).
- `seed-send` (#862; `seed` includes it; idempotent, only what is missing): the sending tests' stack. Bob gets
  cross-signing and alice (SEEDALICE) signs his identity, so a new device of alice that unlocks her keys counts him as
  verified (CHAT-516); bob gets a second device `SEEDBOB2` that nobody signs (manifest user `bob2`); the rooms
  `send_second` ("Seed: Second", encrypted) and `send_open` ("Seed: Open") are made. The stack's Synapse no longer
  encrypts rooms by default (gaia-ansible role `matrix_test`, `encryption_enabled_by_default_for_room_type: off`, #920),
  so `send_open` is made. On a server that still encrypts every room, the seeder writes the note `unencrypted_room`
  into `send_second` and does not try again until that note is deleted.
- `seed-bulk --plan FILE` (#1448, not built or run when it was written): the encrypted rooms and messages of the large seeding of the memory measurement (`scripts/perf-memory/seed/seed.py matrix`) from a JSON plan
  (rooms, messages wanted, messages the server already has, `max_new`); needs `seed-stack` first; exit status 3 when `max_new` ran out.
- `receipt-seen --room R --event E [--wait-secs N]` (#862): bob's client waits for alice's **public** read receipt on
  the event and prints `receipt: seen` or `receipt: none` (bob never sees a private one), the observer of CHAT-517.
- The suite: `.forgejo/scripts/env-tests.sh run` with `SHALE_ENV_TESTS_SUITES=matrix_env` sources the files, builds
  this tool (`cargo build --locked --manifest-path tools/matrix-seed/Cargo.toml`, into
  `SHALE_MATRIX_SEED_TARGET`, default `<target dir of the checkout>/matrix-seed`, so every checkout has its own binary, #921; `env-tests.sh seed-target` prints it), sets `SHALE_MATRIX_TEST_SEED_BIN`
  to the binary and runs `cargo test --locked -- --ignored matrix_env --test-threads=1`.
  Every test signs out the devices it made. Every Matrix run holds one machine-wide lock; to run this tool's
  sub-commands (or a single `matrix_env` test) by hand, build first, then start them with
  `.forgejo/scripts/env-tests.sh matrix-exec <binary> <sub-command> ...` (#921).
- `scripts/land.sh` and the CI check this crate's format, and its clippy when the change touches `tools/matrix-seed/`.
