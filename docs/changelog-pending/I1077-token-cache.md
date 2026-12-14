### Fixed

- A sync of an add-on account, such as Zammad, no longer asks the system keyring for the access token again before every web request (#1077). The token is now read once at the start of a sync or action, kept in memory only and wiped when it ends, so an empty sync is fast. A token you type again while a sync is running is used from the next sync on.
