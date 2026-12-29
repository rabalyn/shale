### Fixed

- When Shale changed the text of the open note by itself (a property, a card of a board, a picture that arrived) and its first save added the `created:` and `modified:` dates at the same moment, the cursor stayed behind and what was typed next could land inside those dates. The cursor now stays in its words (#1584).
