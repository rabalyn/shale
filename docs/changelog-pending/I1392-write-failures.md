### Internal

- Tests make every step of the app's own file writes fail (an error, a full disk, a crash), with a read-only folder and with another program saving in between, and check that the text is in the window or whole in a file, that the window does not claim a save that did not happen, and that a new window opens the old or the new text (#1392, DATA-035).
