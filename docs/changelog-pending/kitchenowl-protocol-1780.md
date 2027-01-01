### Internal

- **The add-on protocol gains shared lists and texts of add-ons** (#1780, #1230): the features `shared-lists` and `texts`, their plain types with checks, and in the add-on SDK the builders for texts and a test of an add-on's language files. It is additive: an older add-on or host works as before. Shale does not use it yet.

### Added

- **Search finds the texts of add-ons in English too** (#1230, #1793): with the window in another language, the settings search and the command palette find an add-on's translated labels and name by their English words as well, and show them in the chosen language. That goes for the commands that insert a link or a file from an add-on's source, too.
