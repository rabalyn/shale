### Fixed

- **The git sync waits for a drive or share inside the vault that is not connected** (#1933): it names the folder and goes on when it is back. Before, a sync at that moment recorded the files of the folder as deleted and sent that to the remote, where their versions stay in the history. The file history and the site do the same, also in a vault that does not sync. When the folder is meant to go, say so once in Settings → Add-ons → Sync or with `shale sync drop-folder`.
