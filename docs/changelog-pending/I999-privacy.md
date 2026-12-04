### Changed

- **A file that a private note links counts as private** (#999, ADR-0063): the push check holds a picture or PDF that a ticket, mail or other private note links, wherever it lies (`z_media/`, `addons/shared/`), and publishing does not copy it with a public note that shares it, unless the private note is published too (ADDON-036). The Git LFS media patterns cover `addons/shared/` like all other folders (SYNC-101), and publishing copies the files a note links also when they lie outside the note's folder (SITE-097).
