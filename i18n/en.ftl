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
tpl-ph-people = a question for people, one line per person
tpl-ph-people-again = the people of an earlier question, once more
tpl-letter-year4 = year, four digits
tpl-letter-year2 = year, two digits
tpl-letter-month = month
tpl-letter-day = day
tpl-letter-hour = hour, 00 to 23
tpl-letter-minute = minute
tpl-letter-second = second
tpl-unknown-placeholder = not a placeholder: stays as written

# templates #1203
palette-person-typed = Use “{ $name }” as typed
palette-person-none = Nobody picked yet
palette-person-picked = Picked: { $names }
palette-person-end = Enter on an empty field ends the list

# templates #1211
tpl-merge-title = Insert "{ $template }"
tpl-merge-header = { $title } · key { $i } of { $n } that differ
tpl-merge-field = { $key }: keep { $old } or use { $new }?
tpl-merge-keep = Keep { $old }
tpl-merge-overwrite = Overwrite with { $new }
tpl-merge-add = Add the new entries of { $new }
tpl-merge-keep-rest = Keep all the rest
tpl-merge-overwrite-rest = Overwrite all the rest
tpl-merge-empty = (empty)
tpl-merge-added = Added: { $keys }
tpl-merge-same = Same: { $keys }
tpl-merge-kept = Kept: { $keys }
tpl-merge-kept-created = created ({ $date })
tpl-merge-kept-created-undated = created
tpl-merge-kept-owned = { $key } (owned by { $owner })
tpl-merge-owner-shale = Shale
tpl-merge-closed = The note is not open for editing any more, so nothing was inserted

# templates #1204
link-make-title = Make “{ $name }”
link-make-use = Use { $name } ({ $why })
link-make-same-email = same e-mail
link-make-same-name = same name
link-make-person = New person in { $book } (no date prefix)
link-make-note = New note in { $folder }
link-make-another = New note in another folder…
link-make-folder = Make “{ $name }” in
link-make-root = the top of the vault
link-attendees-heading = Attendees
person-created-failed = Could not write the date it was made into “{ $name }”: { $why }
person-move-taken = “{ $folder }” already has a “{ $name }”

# templates #1206
example-group = Examples
example-name-person = Person
example-name-meeting = Meeting
example-name-daily = Daily
example-name-weekly = Weekly
example-name-quick = Quick note
example-name-journal-entry = Journal entry
example-name-todo = Todo this week
example-dir-addressbook = Addressbook
example-dir-meetings = Meetings
example-dir-journal = Journal
example-dir-daily = Daily
example-dir-weekly = Weekly
example-dir-inbox = Inbox
example-h-notes = Notes
example-h-attendees = Attendees
example-h-agenda = Agenda
example-h-decisions = Decisions
example-h-actions = Action items
example-h-plan = Plan
example-h-log = Log
example-h-done = Done
example-h-goals = Goals
example-h-todos = Todos
example-h-review = Review
example-label-topic = Topic
example-label-todo = Todo
templates-examples-title = Example templates
templates-examples-hint = Adds a Person, a Meeting, a Daily, a Weekly and a Quick note template, and the captures for a journal entry and a todo of the week, to the group Examples. Files that are there are skipped; nothing is overwritten.
templates-examples-rules = Also add the folder rules for them (a folder that has a rule keeps it)
templates-examples-book = Also add the address book Addressbook
templates-examples-button = Add the example templates
templates-examples-done = Example templates: { $files } written, { $skipped } skipped (already there), { $rules } folder rules and { $book } address book added
templates-examples-failed = Could not add the example templates: { $reason }
tpl-ph-week-start = the first day of this week, as 2026-12-07
tpl-ph-week-end = the last day of this week, as 2026-12-13
tpl-ph-week-start-format = the first day of this week in your own format
tpl-ph-week-end-format = the last day of this week in your own format
tpl-letter-iso-year = year of the ISO week, four digits
tpl-letter-iso-week = ISO week, two digits
