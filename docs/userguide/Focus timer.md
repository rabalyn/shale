---
features:
  - "Focus timer"
created: 2026-11-27T16:37:34+01:00
---
![[focus-timer.webp]]

A timer for work and breaks, in the right sidebar (the stopwatch icon). Pick a preset, press **Start**, and Shale
counts down the phases one after the other: 25 minutes of focus, 5 minutes of break, again and again. Back to [[Start here]];
every setting is in [[Settings reference]] (`focus_timer`).

# The widget

- **Preset**: the picker lists your presets with a line on the chosen one ("25 min focus, 5 min break, endless").
  The three that come with Shale are *Pomodoro 25/5*, *Long focus 50/10* and *Micro-breaks 10 min / 30 s*.
- **Start** runs the first phase. Then the widget shows the phase, the time left, the round and what comes next, with
  **Pause** (and **Resume**), **Skip** (the next phase starts now, with its whole time) and **Reset** (stops the timer).
- While the timer runs or is paused the status bar says it too: "Focus 24:10 · Write". A click on it shows the widget.
- The keys: **Ctrl+Alt+P** starts the chosen preset, pauses or goes on; **Ctrl+Shift+S** skips the phase (Cmd on macOS; Ctrl+Shift+P is the
  [[Command palette]]). On Windows Ctrl+Alt+P has no default key, because Windows reads Ctrl+Alt plus a character as AltGr: start the timer
  from the command palette, or give it a key in Settings → Keybindings (`global.focus_toggle`, `global.focus_skip`).
- The timer keeps its time over a restart: a timer that ran while Shale was closed shows the right time left, and one
  that was paused stays paused. It is kept on this computer, not in the vault, so it does not travel with your notes.

# When a phase ends

- A **notification** says that the phase ended and what comes next (the bell and a banner, see [[Notifications]]; Settings →
  Notifications → **Focus timer** switches it off). It does not depend on the sound.
- A **sound** plays: Shale's chime, an audio file of yours, or nothing, as the phase says (Settings → Focus timer). The
  switch in the widget (or the setting `focus_timer.sound`) turns all of them off; **Volume** is in Settings.
- A phase can **dim the window** (the break overlay): the whole window goes dark and shows the name of the phase, the time
  left, a picture of your choice and a button **Skip break**. **Esc** skips the break too. The overlay only covers the window: your notes keep saving by
  themselves, and what you type still reaches the note. Skipping a phase makes no sound.

![[focus-break.webp]]

# Presets

Settings → **Focus timer** edits the presets. A preset has a name, any number of **phases** and a number of rounds (or
"Repeat until stopped"). A phase has a name, a length in minutes and seconds (30 seconds is fine), a kind (work or
break), the sound it plays when it ends, and whether it dims the window, with an optional picture.

- **Audio file** and **Picture**: choose them with **Browse…** (the file picker of [[Search and pickers]]) or type the path.
  **Play** tries the sound. Shale plays what its player plays (mp3, ogg, opus, m4a, aac, wav, flac); a file that cannot be
  played is replaced by the chime. A picture that cannot be read leaves the overlay without one.
- The files stay where they are: the settings keep their paths on this computer.
- **Add phase**, **Remove phase**, **Add preset**, **Remove preset**; **Add the built-in presets** brings back those that are missing.
- A timer that is running keeps its own copy of the preset: changing the preset takes effect the next time you press Start.

![[settings-focus-timer.webp]]

#userguide #focus
