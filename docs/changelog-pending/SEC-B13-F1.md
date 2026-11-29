### Changed

- **Git sync checks links out as plain files**: every git call of Shale sets `core.symlinks=false`, so a symbolic link that arrives from another computer (a `z_media` that points out of the vault) becomes a plain file holding its target instead of a link. Saving a note or another vault file now fails when the file itself is a link, as it already did for a link in a folder of its path, and the other writes of Shale into a vault (rewritten links, a conflict copy, formula SVGs, the tag list, the history id) never follow a link (SEC-056).

### Fixed

- Saving a picture or file into `z_media` no longer loops forever when the next free name is a link that points nowhere; the free-name searches see a link as taken, and give up with an error after 10 000 names (SEC-056).
