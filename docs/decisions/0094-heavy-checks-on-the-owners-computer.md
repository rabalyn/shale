# ADR-0094: Heavy checks run on the owner's computer; Forgejo runs light checks, GitHub tests again

- **Status**: Accepted (*owner*, 2026-12-30). The ways to carry it out below are the *orchestrator's*.
- **Date**: 2026-12-30
- **Issues**: #1814, #1087
- **Specs**: FORGE-002, FORGE-042, BUILD-039, BUILD-084, BUILD-085, DEV-128 ([`docs/spec/engineering.md`](../spec/engineering.md))
- **Amended by**: [ADR-0095](0095-release-linux-x86-64-only.md) (a release waits for the Linux x86_64 tests alone for now)
- **Amends**: [ADR-0018](0018-tag-only-ci.md) (what a tag runs), [ADR-0025](0025-github-checks-main.md) (GitHub now tests Linux too)

## Context

The machine the Forgejo runner shares with other services has 24 GB. A job there may use at most 12 GB and no swap, so that it can
never stop those services; the runner refuses a workflow that asks for more.

Measured: one `rustc` of `shale` with its tests takes 12.1 to 13.2 GB, the coverage run 16.2 GB together, and in run 508 of
`v0.10.0-rc.1` one `rustc` of the `coverage` job took 16.5 GB. So the jobs that build `shale` do not fit, also not one compiler at a
time.

## Decision

1. **The full check of a tag runs on the owner's computer**: every test, the release tests, every real-server suite and the coverage
   (`scripts/land.sh --check-only --release --all-tests`).
2. **The tag carries the proof.** The release scripts write the tested commit into the annotated tag's message and refuse to tag
   without a record. Forgejo checks that this commit is in the tag's history and that since then only the files the release scripts
   write changed (FORGE-042).
3. **Forgejo runs light checks only** (release check, formatting, script and workflow tests, unused dependencies, the proof) and then
   passes `main` to GitHub. `build`, `coverage` and `env-tests` stay in the workflow for a manual run, at 12 GB or less, so they can
   come back after the crate split (#1633).
4. **GitHub is the clean second run**: `main-check.yml` tests `main` on Linux (x86_64 and arm64), macOS and Windows, and a release is
   built and tested there on all of them and is not published unless every test is green. The real-server suites and the coverage do
   not run on GitHub.

## What is lost

- Before `main` reaches GitHub there is no clean second run any more. A failure that only a fresh machine shows (a file that was not
  committed is caught by the tree of the record, but a tool or a cached state of the owner's computer is not) is found on GitHub,
  after `main` is public.
- Forgejo cannot verify that the full check ran: it reads the claim of the tag and checks the history and the difference.
- Forgejo's runs on arm64 as root, and the weekly run that rebuilt the TeX image from the current TeX Live and tried the real
  install, are gone until the jobs come back. The TeX install and template import now run in the full check before every tag.
- The real-server suites run on one computer only.

## Alternatives

- **A larger limit for the runner**: the services on the same machine come first.
- **Fewer compile jobs**: one compiler alone is already too large.
- **Splitting `shale` into crates first** (#1633): the lasting answer, but planned after the next release.
