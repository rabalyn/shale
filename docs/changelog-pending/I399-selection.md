### Changed

- **Select all and a very large selection no longer make the editor's text box larger** (#399, ADR-0035 step 3, EDIT-260 to EDIT-267): the selection is the note's, copy, cut, typing, paste, Enter, Backspace, Delete, Tab, an input method's text and Left/Right work on all of it also where it is outside the view, the text in view is shown as selected, and Select all in a note of a hundred thousand lines costs what a jump to the end costs. Keys that go to an end of the note (Ctrl+Home, Ctrl+End, Ctrl+A) take effect in the order you typed them, a burst of hundreds of cursor keys is done over a few frames, and a key that acts on a cursor far from the view waits one frame for the view instead of showing a blank one. Select all scrolls to the end of the note, as it does in a short note.

### Fixed

- **A Shift+click, a drag or a Shift+arrow with the cursor far from the view kept the wrong end of the selection** (#399): the cursor stays the other end of the selection however far the view is; typing over it replaced the wrong text.
- **A click or a Down key with the cursor in an unfinished `[[` link far from the view moves the cursor** (#399): the list of notes is not drawn at the end of the shown part of the note, over the text you click on.
