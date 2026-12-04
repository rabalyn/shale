### Changed

- **Zammad is an add-on now** (#1020, EXT-106 to EXT-108): the tickets of your helpdesk are synced by the add-on `shale-source-zammad`, which ships next to the Shale program (inside the app on macOS) with its manifest, and you switch it on in Settings → Add-ons → Zammad. On Linux it runs in the sandbox of every add-on with no network of its own (it reaches Zammad only through Shale, which adds your token); on Windows and macOS it runs inside the program for now (#1046). The tab Settings → Zammad is gone: the accounts, their queries and their folder are on the add-on's page, drawn from its manifest.
- **An install of the built-in Zammad moves over by itself, once**: at the first start your accounts become accounts of the add-on (the account name stays its id, so the notes and their folder stay as they are), each token moves in the keyring to `shale-addon/zammad/<account>/token` (the old entry goes only after the new one reads back), the files Shale remembered of the syncs and the retired tickets move to the add-on's folder, the settings of the vault (the computer that syncs, the salt of the pseudonyms) move to the add-on's keys, the retention settings become the table `caches.addons."zammad/tickets"`, and the add-on is switched on and may write into the vault, since you allowed the sync before. A part that cannot move (a keyring that refuses the new entry) keeps its old data and is tried again at the next start.
- **The first note an add-on writes into a vault asks you** (EXT-020, EXT-033): a window names the add-on and the folders it would write into, with Allow and Not now; Allow is kept with the vault and **Revoke** in Settings → Add-ons takes it back.
- **The cleanup of the data usage asks the add-on** (USE-029, EXT-102): the retention of the Zammad tickets (keep for N months, move to the trash or anonymize, the yes it waits for, the fetch window) is the table of the add-on's cache, and the scheduled cleanup, a change of the setting and "Clean up now" send the add-on one `usage/prune` for each account; the notes are retired by Shale. The row "Zammad sync state" and the line of the retired tickets are gone; the add-on counts its own files in its row.
- **Two add-ons whose note layouts collide are not started** (EXT-095): an identity, hash or frozen key that is another's, or lies inside another's prefix, is refused with the reason.

### Added

- The release downloads, the macOS app, the installer script and the AUR package carry the helper and its manifest next to the program (`scripts/ship-helpers.sh`).

### Removed

- The built-in Zammad (`src/zammad/` as part of the program, its settings tab, its keyring functions and its fields in `config.toml`); `caches.zammad_*` and `zammad_accounts` are read once for the move and then dropped from the file.
