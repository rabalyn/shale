### Changed

- **Calendar files and board notice written link-safe**: the local calendar files and the note behind the board's `file:` notice are no longer written through a symbolic link, so a link planted in a synced or imported vault cannot make Shale write outside it (SEC-056). A calendar file inside the open vault is checked from the vault root, so a linked folder of the vault is refused too.
