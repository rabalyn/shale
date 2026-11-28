# matrix-seed

Seeds Shale's Matrix test stack (rabalyn/shale#757, epic #764) and plays "the other device" of the
verification tests. A crate of its own (own `Cargo.toml` and `Cargo.lock`, not a member of Shale's package).

## The stack

The real-server tests of the Matrix client (`matrix_env`, spec CHAT-240, `src/matrix/env_tests.rs`) run against a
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

Without them the tests print `SKIPPED`.

## Running

- `matrix-seed seed [--force]`, `status`, `verify-responder` (the other device of the verification tests),
  `check-restore`; `--help` says the rest.
- The suite: `.forgejo/scripts/env-tests.sh run` with `SHALE_ENV_TESTS_SUITES=matrix_env` sources the files, builds
  this tool (`cargo build --locked --manifest-path tools/matrix-seed/Cargo.toml`, into
  `SHALE_MATRIX_SEED_TARGET`, default `~/.cache/shale-test/matrix-seed-target`), sets `SHALE_MATRIX_TEST_SEED_BIN`
  to the binary and runs `cargo test --locked --features matrix -- --ignored matrix_env --test-threads=1`.
  Every test signs out the devices it made.
- `scripts/land.sh` and the CI check this crate's format, and its clippy when the change touches `tools/matrix-seed/`.
