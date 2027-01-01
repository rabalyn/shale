### Fixed

- **Deleting a chat message waits for a drive inside the vault that is not connected** (#1933): the saved file of the message stays until Shale can see whether a note there uses it, the report names it, and the file history is cleaned when the drive is back. Before, a file that only a note on that drive still used was deleted.
