### Fixed

- **Linux: fetching over the connection broker no longer fails at random with "Operation not permitted"** (#1575): with many files and connections open, starting a program such as git or curl could fail.
