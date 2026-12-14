### Added

- The export dialog of a note or a folder warns when a note has the properties of a book (`order:`, `latex-template:`, `bibliography:`, `thesis-part:`, `subtitle:`, `logo:`) but is not its folder's note, so they are not used (#1294). The button **Make it the folder's note** adds `folder-note: true`. A `bibliography:` that names a file the vault does not have is pointed out too, with the `.bib` files the folder has.
