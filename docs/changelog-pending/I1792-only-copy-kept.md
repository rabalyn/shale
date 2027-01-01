### Fixed

- The text of an open note, drawing or text file that lost its file in a failed move could be dropped without a word when a new file came to the same place (a new note of that name, a sync, an update of the group lists) before Shale had looked at the folder again. Both texts are kept now, the open one as a conflict copy (#1792).
