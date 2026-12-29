### Changed

- **No network for curl and git on Windows until #1250**: there is no connection broker on Windows yet, so sandboxed downloads, calendars, feeds and git sync (Git LFS included) fail there with a message that says so, instead of using the network on their own. *Settings, Help* says the broker is missing (#1042).
