### Changed

- **Git LFS transfers keep their own network until #1244** (Linux and macOS): git LFS cannot use the connection broker yet, so a transfer runs as git did before the broker, with network access to the server and port of its remote. *Settings, Help* names the exception.
- **No network for curl and git on Windows until #1250**: there is no connection broker on Windows yet, so sandboxed downloads, calendars, feeds and git sync (Git LFS included) fail there with a message that says so, instead of using the network on their own. *Settings, Help* says the broker is missing (#1042).
