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

# templates #1203
palette-person-typed = Use “{ $name }” as typed
palette-person-none = Nobody picked yet
palette-person-picked = Picked: { $names }
palette-person-end = Enter on an empty field ends the list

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
