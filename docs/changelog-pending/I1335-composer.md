### Added

- **Forges: write to your forge accounts from Shale** (#1335). For an account with the new switch **May write** on (off by default), the issue and pull request views have a comment box with a preview, Close and Reopen, Labels and reactions, and the list has New issue and New pull request. Nothing is sent by a key: the Send of the preview sends exactly the previewed text, close, reopen, labels and reactions ask one line or one click, and text that looks like a password or a token needs a second click. When Shale cannot tell whether a write arrived, it turns Send off and offers to look on the forge instead of sending it twice. Unsent texts are kept in a file of Shale's own folder (owner only, not encrypted, never in a vault) and saved before anything is sent; removing an account tells you about its unsent texts first.

### Fixed

- Forge views: a comment you just posted stays on a long thread until the page that has it is loaded, and an older answer of a list or an item can no longer cover a newer one, so a comment you just wrote does not vanish from view (#1335).
- Forge views: a comment, issue or pull request you were writing is saved when Shale ends, also when the computer logs out; when it cannot be saved there, the text goes to the recovery folder. A text that is too long to be sent is refused in words instead of "may have been sent" (#1335).
