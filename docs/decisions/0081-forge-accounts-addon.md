# ADR-0081: Forge accounts add-on: GitHub, Gitea, Forgejo and GitLab through plain REST, one add-on `forge`

- **Status**: Accepted (owner, 2026-12-14; all recommendations confirmed the same day)
- **Date**: 2026-12-14
- **Specs**: FRG-001 to FRG-279 ([`docs/spec/forges.md`](../spec/forges.md), all SHOULD BE); EXT-300 to EXT-307, EXT-310 to EXT-324, EXT-326 and EXT-327 (the protocol and host rows of this work, in [`docs/spec/addon-api.md`](../spec/addon-api.md))
- **Issues**: #1327 (epic), #1328 (this decision and the spec), #1329 (protocol), #1330 (host http), #1331 (helper and GitHub), #1332 (host UI), #1333 (Gitea and Forgejo), #1334 (GitLab), #1335 (writes), #1336 (index and links), #1337 (CI), #1338 (test stack), #1339 to #1341 (code view), #1342 (guide)
- **Builds on**: [ADR-0072](0072-matrix-out-of-process.md) (the pattern: UI in the host, protocol feature, helper), [ADR-0077](0077-addon-sdk-and-two-classes.md) (the SDK), [ADR-0056](0056-addon-api-source-protocol.md) (the protocol, no secret to an add-on), [ADR-0064](0064-network-allowlist-and-socket-relay.md) (allowlist)
- **Research**: the session "research-forges" of 2026-12-14, round 1 (CLIs, fit, linking, security) and round 2 (live measurements against GitHub and local containers, the UI proposal); the lab scripts and raw results are kept by the owner

## Context

The owner wants "a git view for an account": the projects, issues, pull requests, commits and CI state of their forge accounts, readable and answerable inside Shale, linkable from notes with fuzzy completion, searchable, with several accounts on several instances. Four forges matter: GitHub, GitLab, Forgejo (the owner's homelab) and Gitea; Codeberg is a Forgejo instance.

Two questions had to be settled: how Shale talks to the forges, and how much of their data Shale keeps. Both were measured on 2026-12-14 against a private GitHub repo and local containers (Forgejo 17.0.3, Forgejo 15.0.13 LTS, Gitea 1.27.3, GitLab CE 19.6.3), seeded with the same data (150 issues, 37 with comments, 4 hostile ones, 5 pull requests, 61 commits).

## Decision

Decided by the owner, 2026-12-14 (confirmed the same day: "yes, take all recommendations and keep the lab for now"). The eleven decisions D1 to D11 of #1328, as listed there:

- **D1 Transport**: REST through the host's `http/request` (not the CLIs).
- **D2 Shape**: one `forge` add-on with backends github, gitea (Gitea, Forgejo, Codeberg) and gitlab.
- **D3 Storage**: a host index plus notes on demand (no mirroring of every issue).
- **D4 Links in notes**: plain https URLs recognised by the host.
- **D5 Index scope**: all open items plus items updated in the last 12 months; commits of followed repos only.
- **D6 First family**: GitHub first (P1), then the Gitea family (P1b).
- **D7 Writes**: behind compose, preview and confirm, and a per-account write permission, off by default.
- **D8 Existing CLI logins**: Shale never reads other programs' secrets; the person pastes a token.
- **D9 Shared logins**: the git-sync wizard's forge tokens go into the logins registry (EXT-194).
- **D10 Opt-in add-on**, like Matrix.
- **D11 Tests**: recorded fixtures and an opt-in GitHub smoke test; a podman stack (GitLab CE weekly).
- Secrets stay in the OS keyring; only Shale sends requests.

The numbered decisions below give the reasons and the details.

1. **Plain REST through the host's `http/request`, not the CLIs** (`gh`, `glab`, `tea`, `fj`).
   - The CLIs are clients of the same APIs; they do not shield Shale from API changes and change faster than the APIs do (`glab` got JSON output in 1.89, `tea` has it on some views, `fj` 0.7.0 has none). Driving them would mean four extra programs to install, four output formats, and the APIs behind them anyway.
   - Each CLI keeps its own token store and starts as a program; helpers start no programs, and secrets live only in Shale's keyring (EXT-018, EXT-094). With `http/request` the host adds the keyring token and the add-on never sees it: **only Shale sends requests**.
   - The APIs are the stable contract: GitHub REST is versioned by date (`X-GitHub-Api-Version: 2022-11-28`), GitLab has been on `/api/v4` for years, Gitea and Forgejo `/api/v1` change additively.
   - `Authorization: Bearer` works with personal tokens on all four (verified live), so the manifest's `scheme = "bearer"` fits everywhere.
2. **One add-on, `forge`, with three backends** behind one `Backend` trait: `github`, `gitea` (Gitea, Forgejo and Codeberg share one client) and `gitlab`. Accounts, the cache, the index, the views, linking and the confirmations are shared; only the wire mapping differs. Several accounts per kind and per instance.
3. **The Matrix pattern** (ADR-0072), with the SDK of ADR-0077:
   - the host UI in `src/forge/`, with plain types and no add-on types, a `ForgeSource` trait the window sends commands to and drains updates from every frame without waiting, and a `fake` source for tests, demo and screenshots;
   - the seam `src/extension/forge.rs` maps `ForgeSource` calls to protocol requests;
   - the protocol feature `forge` in `shale-source-protocol` (plain serde types and checks, no I/O);
   - the helper `crates/shale-addon-forge` (binary `shale-source-forge`) on `shale-addon-sdk`.
   The add-on has no `network` capability (the Zammad precedent): it asks the host for every request, and the grant covers the API host (`api.github.com` differs from `github.com`).
4. **Live views, an in-memory cache with prefetch in the helper, a small host index, notes only on Follow.** Neither syncing everything into the vault nor pure live lookups, but three layers:
   - *Live requests with a cache and prefetch* for lists, detail, comments and CI. The cache is in the helper (it parses the JSON anyway and sees no secret): LRU of about 2,000 entries or 32 MB, lists fresh for 60 s, details for 5 min, stale-while-revalidate, dropped after the person's own writes. When a list page is served, the helper fetches the next page and the comments of every item on it that has comments, at most 4 requests in flight, cancelled when the view changes. `ETag`/`If-None-Match` on GitHub and GitLab (it saves quota, not time); Gitea and Forgejo send no ETag, so `since` polling there.
   - *A host index* (EXT-021 `changes`) of the followed repos: number, title, state, labels, author, updated, comment count, URL, CI state, no comments. It powers offline fuzzy search (`g:`), `[[g ` completion (EXT-024) and link chips; without it completion would wait on 300 to 800 ms round trips.
   - *Notes only on Follow*: one note per followed item with owned front matter and the person's own part kept. Mirroring every issue (the Zammad way) would put thousands of notes into the vault, churn git sync and fill the vault with strangers' text.
   Links to forge items in notes are **plain https URLs**: portable, independent of the add-on, and they name the instance. No custom scheme (`check_url` refuses them).
5. **Writes** (comment, react, create issue, close and reopen, create pull request, edit labels) go behind compose, preview and confirm: Shale's editor, a preview of exactly what goes out (account, target, rendered body), then Send. A **write permission per account, off by default**; a token with read scopes only is the suggested setup. Text that looks like a secret (`ghp_`, `github_pat_`, `glpat-`, ...) is warned about before sending. A scheduled sync never writes.
6. **Hostile content.** Every string from a forge is untrusted (measured: GitHub and Forgejo return bidi overrides, zero-width characters, BEL, `<script>` and a 60 KB body unchanged). One-line fields lose control and bidi characters and are length-capped; bodies go through `remote_text`/`neutralise` (EXT-116) and Shale's Markdown; raw HTML is shown as text; images follow `web_images`; links only through `check_url`; `@user` and `#12` are never vault links.
7. **Supported versions**: GitHub REST `2022-11-28`; Forgejo the current release and the LTS (17 and 15 today; the LTS runs to 2027-07-15); Gitea the current release (1.27; Gitea has no LTS); GitLab CE the current release (19.6; GitLab has no LTS). The matrix is re-checked when a version ships.
8. **Tests.** Fake servers with fixtures recorded from the lab repo for the helper; a podman stack `tests/forge-env` with Forgejo (current and LTS), Gitea and GitLab (weekly only: about 4 GB of RAM and 5 min to boot), seeded alike including the hostile items, with an artificial delay equal to GitHub's measured median (510 ms) for latency checks; an **opt-in GitHub live smoke test** against the private repo `rabalyn/shale-forge-api-lab`, token from the keyring or the environment, never in argv, never in a normal run. No other test calls a real forge.
9. **GitHub first, then the Gitea family** (D6, owner 2026-12-14): P1 is GitHub read-only with several accounts, fixtures recorded from the lab repo; the Gitea backend follows as P1b, tested against the containers; GitLab after. **The code view comes last** (repo tree, file view, diffs, review comments: #1339 to #1341), reusing the text view, `history::diff` and the syntax colours; the views, writes, index and CI come first. GitHub is built first and is the first read backend.
10. **Logins** (D8, D9, D10): Shale never reads the CLIs' token stores (`gh`, `glab`, `tea`, `fj`) or any other program's secrets; the person pastes a token into the account form. The forge tokens of the git-sync wizard go into the shared logins registry (EXT-194) so one login is entered once. The add-on is opt-in, installed like Matrix, so the base `shale` stays small.

## Measured numbers behind decisions 1 and 4

- Server time, median (one curl per request): GitHub 510 ms over all 240 requests (30 issues 771 ms, 100 issues 1018 ms, one issue 362 ms); Forgejo 17.0.3 10 ms (13 ms for 30 issues, 5 ms for one); Forgejo 15.0.13 LTS 10 ms (14, 5); Gitea 1.27.3 16 ms (28, 13); GitLab CE 19.6.3 42 ms (70, 29). Codeberg answers one issue in 89 ms.
- One `curl` per request was no slower than a kept-alive connection (362 ms against 399 ms), so no persistent connection and no HTTP crate is needed.
- A scripted 11-step browsing session, waiting in ms: GitHub 8,799 without a cache, 5,543 with a cache alone, **1,861 with cache and prefetch** (12 to 15 requests); the local forges with +510 ms per request 5.7 s, 5.2 s, **1.6 s** (12 to 20 requests). A cache alone helps only "back"; prefetch is the win. The misses left are the first list, an item beyond the prefetched ones and a cold link: one round trip each.
- ETags: a GitHub 304 is not faster (629 against 760 ms) but does not count against the 5,000 requests an hour; GitLab answers 304 to its weak ETags; Gitea and Forgejo send neither ETag nor Last-Modified.
- Index of one repo, 150 issues: 2 to 4 list requests, 1.3 to 2.2 s; an incremental `since` poll 0.4 to 0.7 s. Comments of 37 issues: 3 to 6 s, so comments are fetched on view, never indexed.
- Paging: GitHub sends `Link`; Gitea and Forgejo `Link` and `x-total-count`; GitLab `Link`, `x-next-page`, `x-total`. The host passed only `X-*` headers to add-ons, so the work includes passing `Link` and a typed 304 (#1330).

## Consequences

- One add-on serves four forges; the Gitea backend covers three instance kinds.
- The base `shale` gains only the UI and the seam (no HTTP client beyond what exists); the helper is compiled only where the add-on is installed.
- The cache is the add-on's, so the host stays free of forge types, and a stopped helper means no live data; the index and followed notes are the offline copy.
- The host protocol grows additively (feature `forge`, `Link`, a typed 304); the version is still soft until the freeze (ADR-0077 decision 4).
- A weekly contract run against the containers catches API drift before users do; GitLab is not run on every tag because of its size. Until the CI runner was tried with the stack, neither suite is in a CI list: `forge_env` runs at the landing of a change of the add-on, GitLab by name only (#1522).
- The write path is the largest risk (a message sent to the wrong place): hence the preview with account and target, the per-account switch and no write from a scheduled run.

## Open questions

1. Whether the lab repo `rabalyn/shale-forge-api-lab` stays as the home of the opt-in smoke test (the owner decides when it can go).

