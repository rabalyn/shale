### Fixed

- **A finished add-on sync no longer looks as if it went on**: the "Syncing … (0 of 0)" entry of the busy list stayed for two minutes after the run had ended, and Cancel on it did not reach the Zammad add-on (the host named the task `sync:<account>`, the add-on reported `sync-<account>`). The host now ends the task when the run is answered, and both sides use the same key (EXT-058, EXT-105).

- A request of an add-on that the host answers only after 10 s or more is written to the log with its method, so the next sync that seems to hang names the call it waited for (EXT-055).
