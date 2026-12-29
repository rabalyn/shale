---
features:
  - "Interface languages"
created: 2026-12-12T12:00:00+01:00
---
Settings → Appearance → **Language** sets the language of the window. **System** uses the language of your computer
(English when Shale has no text for it), **English** and **Deutsch** are part of Shale, and every extra language file
you added is listed by its own name. A change shows at once; nothing needs a restart.

The command palette is the first area that is translated: the words of the box itself (its hint, the group names and the
questions it asks). The names of the commands in it are still English, and so are the other areas; they follow one at a
time. What is never translated: the content of your notes, the names you made, the ids of keybindings and the log lines.
A text that a language lacks shows in English, per text, so a half-finished translation is fine.

# Adding a language

A language is one plain text file in the [Fluent](https://projectfluent.org) format, named after its language tag
(`fr.ftl`, `pt-BR.ftl`).

1. Copy `i18n/en.ftl` from the Shale repository (<https://github.com/rabalyn/shale>). The left side of every line is the
   key and stays as it is; translate the right side.
2. Name the language in the file with the message `language-name`, written in that language (`language-name = Français`).
   Without it the file is not used.
3. Put the file into the `i18n` folder next to your settings file (`~/.config/shale/i18n/` on Linux), then start Shale.
4. Pick the language in Settings → Appearance → **Language**. A file with the tag of a built-in language (`de.ftl`)
   replaces it, which is the way to tweak a translation.
5. Happy with it? Send it as a pull request that adds `i18n/<tag>.ftl`; it then comes with the next release.

Words in curly braces are filled in by Shale (`{ $count }`, `{ $key }`): keep them. A text with a count has one line per
plural form of your language (`[one]`, `[few]`, `[other]` and so on, as in `palette-matches`); the last line, marked
with `*`, is the one used when no other fits. The key `number-group` (the mark between groups of three digits, `,` in English, `.` in German) is part of the file too.

# What Shale checks

A language file comes from outside, so Shale reads it as text only, never as a program:

- it is at most 256 KiB, valid UTF-8, has at most 5000 messages and nests braces at most 16 deep; a file that breaks one
  of these is not used at all;
- a line it cannot read is skipped and the rest of the file is used; a text that cannot be filled in (it refers to
  itself, to something that does not exist or has too many parts) shows in English;
- a file has no functions and cannot reach your files or your computer; a text is cut at 16 KiB.

A file that is not used is listed under the Language setting with its name and the reason, and the log has the same line.
The settings file keeps your choice as `language` (see [[Settings reference]]). Back to [[Start here]].
