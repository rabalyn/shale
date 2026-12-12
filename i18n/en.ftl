# Shale interface texts, English: the source of truth (I18N-001, ADR-0071).
# One message per text. Copy this file to translate (docs/userguide/Translating Shale.md).

language-name = English

# Numbers: the separator between groups of three digits (I18N-011).
number-group = ,

# The command palette (I18N-014).
palette-title = Command palette
palette-hint = Type a command…
palette-no-match = Nothing matches
palette-group-global = Global
palette-matches =
    { $count ->
        [one] { $shown } match
       *[other] { $shown } matches
    }
palette-hint-item = { $key } { $what }
palette-key-next = next
palette-key-previous = previous
palette-key-next-group = next group
palette-key-previous-group = previous group
palette-key-run = run
palette-key-close = close

# Settings → Appearance → Language (I18N-009).
settings-language = Language
settings-language-system = System
settings-language-not-found = { $tag } (not found)
settings-language-failed = { $file }: { $reason }

# templates #1207
tpl-ph-title = the name of the new note
tpl-ph-date = today's date, as 2026-12-03
tpl-ph-time = the time now, as 09:05
tpl-ph-date-format = today's date in your own format
tpl-ph-cursor = where the cursor goes
tpl-ph-selection = the text selected in the open note
tpl-ph-clipboard = the text on the clipboard
tpl-ph-link = a link to the note that was open
tpl-ph-prompt = a question, your answer goes here
tpl-ph-prompt-choices = a question with choices, the first is the default
tpl-ph-prompt-again = the answer to an earlier question, once more
tpl-letter-year4 = year, four digits
tpl-letter-year2 = year, two digits
tpl-letter-month = month
tpl-letter-day = day
tpl-letter-hour = hour, 00 to 23
tpl-letter-minute = minute
tpl-letter-second = second
tpl-unknown-placeholder = not a placeholder: stays as written
