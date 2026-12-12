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
