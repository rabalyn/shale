### Changed

- **An idle window draws no frame without a reason**: the repaint every 3 seconds and the poll while a note is unsaved are gone. A window with nothing to do wakes once a minute. Autosave, the session state, the undo files, the settings tab and the change of the day each ask for a frame at their due time, and a change of `config.toml` by another program is picked up from a file-watching event instead of a look every second (PERF-020 to PERF-024, CFG-013, #1104).
