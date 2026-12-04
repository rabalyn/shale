### Fixed

- **A confined program could resolve server names again in the app on Linux**: the app is not dumpable, which kept a confined program from writing the user maps of its namespace, so it ran as an unmapped user, lost the resolver's files and failed with "the server's name could not be found" (for example the Zammad sync). The maps are written now, and a namespace whose maps cannot be written is not used (SEC-060).
