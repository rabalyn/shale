# Pictures for the icon names of KitchenOwl

The sources of the icon pack of the add-on `kitchenowl` (#1782, KOW-002, KOW-003, KOW-020, KOW-021 in
[`docs/spec/kitchenowl.md`](../../docs/spec/kitchenowl.md)). Nothing reads them yet. The folder moves into the add-on's crate when that exists:
a folder below `crates/` needs a `Cargo.toml`.

- **`icons.tsv`**: one line for each of the 404 icon names of KitchenOwl 0.9.1 (`kitchenowl/lib/item_icons.dart` at tag `v0.9.1`), sorted by use.
  - `name`: the official name, the only one ever written to a server.
  - `items`: how many of the 655 items that KitchenOwl supplies use it.
  - `source` and `picture`: `own` (a file in `own/`), `tabler` (a picture of Tabler Icons 3.53.0) or `-` (none).
  - `quality`: `fits`, `close`, `stand_in` (shows only the kind of thing) or `none`. The chooser says the last two in words.
- **`own/`**: 54 drawings made for Shale: the 17 names without a picture that supplied items use, the 27 most used ones that had only a
  stand-in, and ten more of those. Drawn from the meaning of the word, not from KitchenOwl's pictures, which belong to icons8 and may not be passed on.
  Some serve several names, for example `can_soup` for `tin_can` too.
- **`tabler.json`**: the Tabler drawings that the table uses, as path data. Only used drawings are kept.
- **`icon_pack.py`**: makes `tabler.json` and the pack, and checks the limits of EXT-574.
- **`pack/`**: the made files, not edited by hand: `icons.json` (the pack of EXT-572, one entry for each of the 404 names) and
  `LICENSES.txt`.
- **`LICENSE-MIT`**: the licence of `own/` and `icons.tsv`.
- **`LICENSE-tabler`**: the licence of Tabler Icons (MIT, Paweł Kuna), copied unchanged from the package.

Of the 514 supplied items that name an icon, 445 get a picture that fits or is close, 69 a stand-in, none is without. The 28 names without a
picture are used by no supplied item.

**Rules for a drawing** (EXT-574): a grid of 24 by 24, lines of 1.5 with round ends, no fill; only the commands `M L H V C Z` with absolute
numbers from 0 to 24, at most 200 commands and 4 KiB. It has to be readable at 16 points, in light and dark.

## Making the pack

```sh
python3 -I icon_pack.py import <archive>   # only for a new table entry or package version
python3 -I icon_pack.py pack               # after any change of the table or a drawing
```

The `import` command reads the npm package `@tabler/icons` 3.53.0, fetched by hand with `curl`, never with `npm install`; nothing of it is run.

- Source: `https://registry.npmjs.org/@tabler/icons/-/icons-3.53.0.tgz`
- Integrity: `sha512-7V77PESErZob7+Ie4ibDs9tjRoMmZyjr3RpxRK3KLJejwggzxrkhVunbQ7xGYewjwdUyPc6dHpMvvft0prkkzQ==`

An archive with another checksum is refused. Two files are read from it: the licence and the outline drawings, which are turned into the
commands `M L H V C Z`. A curve with a control point outside the grid is split in two, which keeps its shape; the command prints the
picture (today `carambola`). A picture that still breaks a limit stops the command. Both commands give the same bytes when run again.
