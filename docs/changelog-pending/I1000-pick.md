### Internal

- The test of the Browse button in the PDF, book and Word export dialogs waits until the dialog stopped changing its layout (no job running, the fonts line not waiting, the button in the same place twice) instead of a count of frames (#1000).
