### Fixed

- An export that was told to replace a file no longer writes over a change that another program made to that file in between, even when the change left the size and the time of the file as they were: the export is saved beside it under a numbered name (#2038).
