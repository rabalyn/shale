# Paperless-ngx test environment

A local Paperless-ngx 3.x with Valkey (the Redis-compatible broker) and SQLite, seeded with fictional documents, to test Shale's
Paperless client end to end (DMS-006 to DMS-009, ADR-0061). It is an own stack: the tests never use the owner's production
instance. Everything listens on `127.0.0.1` only; the credentials below are test values.

Needs `podman-compose` (or `docker compose`), `curl` and `python3` (standard library only, for the seed). The images are pinned by
tag and digest: `ghcr.io/paperless-ngx/paperless-ngx:3.5.1` (about 2.5 GB), `valkey/valkey:9.1.2-alpine`; the opt-in profile adds
`gotenberg/gotenberg:8.40.0` and `apache/tika:3.4.0.0`.

## Start and stop

```sh
tests/paperless-env/paperless-env.sh up          # containers, wait for the API, seed
tests/paperless-env/paperless-env.sh up office   # the same with Tika and Gotenberg (opt-in, see below)
tests/paperless-env/paperless-env.sh seed        # run the seed again (it adds only what is missing)
tests/paperless-env/paperless-env.sh status
tests/paperless-env/paperless-env.sh down        # stop (the documents stay in the volumes)
tests/paperless-env/paperless-env.sh reset       # stop and delete the volumes; the next `up` seeds again
```

`SHALE_PAPERLESS_ENV_COMPOSE="docker compose"` selects Docker. `up` takes the machine-wide lock of the podman stacks (DEV-034) and
starts the containers under the time limit `SHALE_ENV_UP_TIMEOUT` (DEV-095, 180 s by default); a cold machine that still has to pull
the 2.5 GB image should set it higher (`SHALE_ENV_UP_TIMEOUT=900`). The first start of Paperless runs its migrations, so `up`
then waits up to five minutes for the API.

## The account and the address

| | |
|---|---|
| Address | `http://127.0.0.1:18100` (container port 8000) |
| User | `admin`, password `shale-test-pw` |
| API | version 10: send `Accept: application/json; version=10`; sign in with basic authentication, or get a token with `POST /api/token/` (`username`, `password`) and send `Authorization: Token <token>` |

OCR is off (`PAPERLESS_OCR_MODE=off`): the seed's PDFs carry a line of text but are not read, so a consumed document is ready in
about a second and its title, correspondent and tags are exactly what the seed set. There is no archived PDF/A, so
`/api/documents/<id>/download/` returns the original.

## The seed (DMS-007)

`seed_paperless.py` uploads 14 fictional documents through `POST /api/documents/post_document/` and waits for each task. Every one has a
fixed **archive serial number** (1 to 14), which is how a second run finds it: nothing is uploaded twice.

| Kind | What |
|---|---|
| Titles | accents and `&` (`Rechnung Müller & Söhne März 2024`, `Café Zürich – Quittung`), double and single quotes and `§`, a title of exactly 127 characters (the longest one Paperless keeps; it cuts a longer one), HTML (`<script>alert("x")</script> & <img …>`), Markdown (`**Fett** [Link](…) \`Code\` # Titel`), wiki brackets (`[[Wikilink]] und ]] Klammern [[`), CJK and Cyrillic |
| Document types | Rechnung, Vertrag, Bescheid, Kontoauszug, Quittung (5) |
| Correspondents | `Müller & Söhne GmbH`, `Finanzamt Mitte`, `Stadtwerke "Nord" AG`, `O'Brien Ltd` (4) |
| Tags | `finanzen`, `2024`, `wichtig`, `Wohnung`, `<b>markup</b>` (5) |
| Files | 13 one-page PDFs and one `text/plain` note (document 13); several documents have no correspondent, type or tag |
| The duplicate | document 14, `Rechnung Müller (Zweitkopie)`, is document 1 uploaded again, byte for byte: the same checksum, for the duplicate check of DMS-020 (`?checksum__iexact=<sha256>`; the checksum is a filter, not a field of the document in API version 10: the document lists its duplicates in `duplicate_documents`) |

Dates (`created`) are fixed, so a list ordered by date is the same every time. Correspondents, types and tags are made without automatic
matching, so nothing is assigned by the server's own rules.

## Tika and Gotenberg (DMS-008)

`up office` also starts Tika and Gotenberg (about 2 GB of images, more memory) and sets `PAPERLESS_TIKA_ENABLED=1`, so Paperless
accepts Office files (`.docx`, `.odt`, `.xlsx`) and converts them itself. It is **not** part of the default env-test run: `env-tests.sh`
starts a plain `up`, and a test that needs Office uploads is skipped, not failed, when the profile is down. `down` and `reset` remove
the Office containers too.

## Tests

`cargo test -- --ignored paperless::env_tests --test-threads=1` (the ignored tests of `src/paperless/env_tests.rs`) needs the stack
up. `.forgejo/scripts/env-tests.sh` knows the suite `paperless::env_tests`; `scripts/land.sh` runs it when `src/paperless/` or
`tests/paperless-env/` change (DMS-009). The first test, `dms_006_the_stack_answers_api_version_10_and_holds_the_seed`, checks that
the API answers version 10 and that the counts above are there.
