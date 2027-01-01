### Fixed

- **A new drive inside the vault is known as soon as a sync committed its files** (#1933), also when the sync then fails at the push, so the next sync does not take them for deleted if the drive is gone by then.
- **A drive inside the vault stays known while it is away** (#1933), also when new drives are added meanwhile. When its files were copied to the disk and the drive is gone for good, say once that the folder is meant to go: its files stay and are not taken for deleted.
- **A drive inside the vault that is connected but empty is not taken for deleted** (#1933): sync, history, site and chat clean-up wait and say "connected but empty". A person who emptied it on purpose says so once with "It is meant to go" or `shale sync drop-folder`.
- **A chat deletion keeps the saved file when a drive goes while the notes are searched** (#1933).
- **The notice of a replaced vault folder cannot be dismissed while something is not saved** (#1933), so the way to take the folder and save stays; its buttons work by keyboard.
- **A push is not worked out while a drive inside the vault is away** (#1933), as for a site.
