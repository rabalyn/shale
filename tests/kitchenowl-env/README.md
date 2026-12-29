# KitchenOwl test environment

KitchenOwl 0.9.1 (one container with SQLite), pinned by tag and digest, on `http://127.0.0.1:18145`, limited to 1 GB of memory. No
test suite uses it yet. All data is invented, and the stack never talks to anybody's own KitchenOwl.

```sh
tests/kitchenowl-env/kitchenowl-env.sh up       # start and seed
tests/kitchenowl-env/kitchenowl-env.sh seed     # add what is missing, make the tokens anew
tests/kitchenowl-env/kitchenowl-env.sh down     # stop; the data stays
tests/kitchenowl-env/kitchenowl-env.sh reset    # remove the container, the volume and the tokens
```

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
