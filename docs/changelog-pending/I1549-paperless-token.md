### Fixed

- **The Paperless token is no longer lost when the vault's settings could not be saved** (#1549): **Remove the server**, saving another address and confirming that a server moved took the old token out of the system keyring **at once**, before `.shale/settings.json` was written. Now the token goes only after the file holds the change. Because the keyring entry belongs to the server and not to the vault, it also stays while another known vault uses the same server or cannot be looked at, and Shale says which one. A token that could not be removed is told too.
