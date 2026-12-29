### Changed

- **Typing costs the open note, not the whole vault**: a key no longer makes the file list's rows again, counts the open tasks of every note for the status bar, takes a snapshot of the vault for query blocks that are not there, or builds the thesis view of a note again for each change elsewhere; the scans of the open note (code fences, front matter, alignment wrappers) are made once per change of its text, not once for each place that asks. Nothing looks different (PERF-030 to PERF-035, #1104).
