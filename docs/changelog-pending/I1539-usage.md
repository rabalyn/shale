### Fixed

- **A sync right after an add-on started or while the data usage opens** (#1539): a sync or cleanup asked for in the moment in which Shale asked the add-on for the size of its caches stopped with "busy: a run is going on". It now waits for that answer and then runs.
