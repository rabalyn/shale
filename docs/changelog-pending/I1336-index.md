### Added

- **Forges: an index of your followed repositories, and Follow** (#1336). For the repositories in an account's list, Shale keeps their open and recent issues and pull requests, the repositories, the last 100 commits and the CI state of the newest one in an index on your computer, brought up to date in the background (the account's new setting **Look for changes every (minutes)**, 5 by default) behind what you open and without using up the token's quota. **Follow** in the detail of an issue or a pull request makes one note of it in your vault, only when you click it and only after you allowed the forge add-on to write into its folder; it never writes to the forge, copies no comment and treats the description as text of a stranger (headings, tags, tasks, links, pictures from an address and formulas stay text). The button then says **Open the note**.

### Changed

- A sync token of an add-on may be 64 KiB instead of 4 KiB, a run can say in words what it did besides its counts, and an update of a note made by an add-on never makes a note that is not there any more, so a note you deleted stays deleted (#1336).
- Removing an account of an add-on takes its entries and its sync token out of the add-on's index, also while the add-on is not running (#1336).
