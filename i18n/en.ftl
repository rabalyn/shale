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
