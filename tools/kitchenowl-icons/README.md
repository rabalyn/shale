# Pictures for the icon names of KitchenOwl

The sources of the icon pack of the add-on `kitchenowl` (#1782, KOW-002, KOW-003, KOW-020, KOW-021 in
[`docs/spec/kitchenowl.md`](../../docs/spec/kitchenowl.md)). Nothing reads them yet. The folder moves into the add-on's crate when that exists:
a folder below `crates/` needs a `Cargo.toml`.

- **`icons.tsv`**: one line for each of the 404 icon names of KitchenOwl 0.9.1 (`kitchenowl/lib/item_icons.dart` at tag `v0.9.1`), sorted by use.
  - `name`: the official name, the only one ever written to a server.
  - `items`: how many of the 655 items that KitchenOwl supplies use it.
  - `source` and `picture`: `own` (a file in `own/`), `tabler` (a picture of Tabler Icons 3.53.0) or `-` (none).
  - `quality`: `fits`, `close`, `stand_in` (shows only the kind of thing) or `none`. The chooser says the last two in words.
- **`own/`**: 44 drawings made for Shale: the 17 names without a picture that supplied items use, then the 27 most used ones that had only a
  stand-in. Drawn from the meaning of the word, not from KitchenOwl's pictures, which belong to icons8 and may not be passed on.
- **`LICENSE-MIT`**: the licence of `own/` and `icons.tsv`. Tabler Icons (MIT, Paweł Kuna) are not in this folder yet.

Of the 514 supplied items that name an icon, 403 get a picture that fits or is close, 111 a stand-in, none is without. The 27 names without a
picture are used by no supplied item.

**Rules for a drawing** (EXT-574): a grid of 24 by 24, lines of 1.5 with round ends, no fill; only the commands `M L H V C Z` with absolute
numbers from 0 to 24, at most 200 commands and 4 KiB. It has to be readable at 16 points, in light and dark.
