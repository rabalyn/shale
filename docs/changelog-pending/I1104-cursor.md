### Changed

- **The text cursor rests after 10 seconds** (#1104): a blinking cursor, in a note and in every other text field, stops blinking after 10 seconds without a key, a click, the wheel or the window getting the focus, and stays shown; the next input shows it at once and it blinks again. The blink drew the whole window twice a second, which was all a resting window with the cursor in a note still cost. "Blinking cursor" off and screenshots behave as before (EDIT-041, PERF-020).
