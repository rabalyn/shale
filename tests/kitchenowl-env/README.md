# KitchenOwl test environment

KitchenOwl 0.9.1 (one container with SQLite), pinned by tag and digest, on `http://127.0.0.1:18145`, limited to 1 GB of memory. The suite
`kitchenowl_env` (below) uses it. All data is invented, and the stack never talks to anybody's own KitchenOwl.

```sh
tests/kitchenowl-env/kitchenowl-env.sh up       # start and seed
tests/kitchenowl-env/kitchenowl-env.sh seed     # add what is missing, make the tokens anew
tests/kitchenowl-env/kitchenowl-env.sh down     # stop; the data stays
tests/kitchenowl-env/kitchenowl-env.sh reset    # remove the container, the volume and the tokens
```

## The suite `kitchenowl_env`

It has two parts (DEV-243). `crates/shale-addon-kitchenowl/tests/env.rs`: the add-on's code, in the test's process, reads this stack through a stand-in
for the host that lets only `GET` and the writing forms of the add-on's manifest to this address through, with the tokens below.
It expects the data of the seed; the cases that write (KOW-024 to KOW-026) put back what they change.
`src/link_env_tests/kitchenowl_env.rs`: the real helper `shale-source-kitchenowl`, started by the real host, with the window's source of
shared lists; a small proxy (`switch.rs`) cuts the connection or loses an answer. Each case that writes makes a household of its own for
Anna and Ben and takes it away again.

`.forgejo/scripts/env-tests.sh` runs it (suite `kitchenowl_env`) when the add-on,
the host's side of shared lists or this folder changed; by hand:

```sh
tests/kitchenowl-env/kitchenowl-env.sh up
cargo test -p shale-addon-kitchenowl --test env -- --ignored kitchenowl_env --test-threads=1
cargo build -p shale-addon-kitchenowl && cargo test -p shale -- --ignored kitchenowl_env --test-threads=1
tests/kitchenowl-env/kitchenowl-env.sh reset
```

## Side by side with the official app

`side_by_side.py` leads through KOW-011 (#1794): Anna works in Shale, Ben in the web version of the official app, on the same lists. It
says what each does next, cuts the connection or loses an answer where a step needs it, and after each step compares everything the server
holds, field by field, with what may have changed, and Shale's writing requests with those the step allows. 18 steps: `side_by_side.py
list`. It covers what Shale can change today (add, tick off, put back, amount); pictures, categories and recipes come with their steps.

```sh
tests/kitchenowl-env/kitchenowl-env.sh reset && tests/kitchenowl-env/kitchenowl-env.sh up   # the steps expect the seed's data
cd tests/kitchenowl-env
python3 side_by_side.py relay &                                   # http://localhost:18146, between Shale and the server
sh side-by-side-shale.sh <target folder>/debug/shale &            # Anna's Shale, with a profile and a pretend keyring of its own
python3 side_by_side.py start
python3 side_by_side.py next                                      # again and again; --play does Ben's part without the app
./kitchenowl-env.sh reset                                         # at the end; the relay and Shale are stopped before
```

Before `start`: in Shale switch on the KitchenOwl add-on, add an account with the address `http://localhost:18146` and the token
`KITCHENOWL_ANNA` of `.work/tokens.env`, and press "Check the account"; open `http://localhost:18145` in a browser and sign in as `ben`.
A run with the app comes first, a run with `--play` shows that the requests sent for Ben do the same. The report is
`.work/side/report.txt`; keep it before `reset`, which removes `.work`. `next` compares for up to 90 seconds, since Shale asks every 30.

The program itself is tested without a server: `python3 side_by_side_test.py`.

## Accounts

The seed makes them through the API; the passwords are test values of this stack.

| User | Password | Households |
| --- | --- | --- |
| `anna` (server admin) | `Shale-Test-Anna-Pw-1` | Home of Anna and Ben, Allotment |
| `ben` | `Shale-Test-Ben-Pw-1` | Home of Anna and Ben |
| `carl` | `Shale-Test-Carl-Pw-1` | Home of Anna and Ben |
| `dana` | `Shale-Test-Dana-Pw-1` | Allotment |

The same address serves the web version of the official app, for a look at what another member sees (KOW-011): sign in as one of them.

## The data

- **Home of Anna and Ben** (language `en`, so the server supplies its items and categories; currency `de`, that is euro: KitchenOwl keeps a locale there): the lists "Groceries" (12 entries with
  different amounts, one added by Ben, an item without icon, one without category, one with an icon name no client knows; 4 ticked
  off) and "Hardware store"; 12 recipes (3 with a picture; one with text that looks like markup and a name of 128 characters); a meal
  plan of 5 entries, one undated; 40 expenses in 3 categories.
- **Allotment** (no language, expenses off): the list "Seeds" and a few own items.

Meal plan and expenses count from 2026-03-02.

## Tokens

Each run of the seed writes new long-lived tokens to `.work/tokens.env` (mode 0600, git-ignored, removed by `down` and `reset`):
`KITCHENOWL_ANNA`, `KITCHENOWL_BEN`, `KITCHENOWL_DANA` and `KITCHENOWL_REVOKED` (made and revoked again), and the ids of the
households and lists. A token of KitchenOwl has no limits: it can do everything its user can, and Anna's, the server admin's, can
do everything on the server.

`SHALE_KITCHENOWL_ENV_COMPOSE` overrides the compose command, `SHALE_KITCHENOWL_ENV_WAIT` the seconds `up` waits for KitchenOwl (120).
