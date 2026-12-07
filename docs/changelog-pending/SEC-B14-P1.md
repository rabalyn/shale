### Fixed

- Word import and export: pandoc's data folders are found for cabal and stack installs too (read only), and a test shows that pandoc never uses the person's own user data folder (templates, filters) under the confinement.
