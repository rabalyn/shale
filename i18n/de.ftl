# Shale-Oberflächentexte, Deutsch (I18N-001, ADR-0071).

language-name = Deutsch

# Zahlen: das Trennzeichen zwischen Dreiergruppen von Ziffern (I18N-011).
number-group = .

# Die Befehlspalette (I18N-014).
palette-title = Befehlspalette
palette-hint = Befehl eingeben…
palette-no-match = Nichts passt
palette-group-global = Allgemein
palette-matches =
    { $count ->
        [one] { $shown } Treffer
       *[other] { $shown } Treffer
    }
palette-hint-item = { $key } { $what }
palette-key-next = weiter
palette-key-previous = zurück
palette-key-next-group = nächste Gruppe
palette-key-previous-group = vorherige Gruppe
palette-key-run = ausführen
palette-key-close = schließen

# Einstellungen → Erscheinungsbild → Sprache (I18N-009).
settings-language = Sprache
settings-language-system = System
settings-language-not-found = { $tag } (nicht gefunden)
settings-language-failed = { $file }: { $reason }

# templates #1203
palette-person-typed = „{ $name }“ so übernehmen
palette-person-none = Noch niemand gewählt
palette-person-picked = Gewählt: { $names }
palette-person-end = Enter bei leerem Feld beendet die Liste

# templates #1206
example-group = Beispiele
example-name-person = Person
example-name-meeting = Besprechung
example-name-daily = Tagesnotiz
example-name-weekly = Wochennotiz
example-name-quick = Schnellnotiz
example-name-journal-entry = Journal-Eintrag
example-name-todo = Aufgabe diese Woche
example-dir-addressbook = Adressbuch
example-dir-meetings = Besprechungen
example-dir-journal = Journal
example-dir-daily = Täglich
example-dir-weekly = Wöchentlich
example-dir-inbox = Eingang
example-h-notes = Notizen
example-h-attendees = Teilnehmer
example-h-agenda = Tagesordnung
example-h-decisions = Beschlüsse
example-h-actions = Aufgaben
example-h-plan = Plan
example-h-log = Verlauf
example-h-done = Erledigt
example-h-goals = Ziele
example-h-todos = To-dos
example-h-review = Rückblick
example-label-topic = Thema
example-label-todo = Aufgabe
templates-examples-title = Beispielvorlagen
templates-examples-hint = Fügt der Gruppe Beispiele Vorlagen für Person, Besprechung, Tagesnotiz, Wochennotiz und Schnellnotiz hinzu, dazu die Schnellerfassung für einen Journal-Eintrag und eine Aufgabe der Woche. Vorhandene Dateien werden übersprungen; nichts wird überschrieben.
templates-examples-rules = Auch die Ordnerregeln dafür hinzufügen (ein Ordner mit Regel behält sie)
templates-examples-book = Auch das Adressbuch „Adressbuch“ hinzufügen
templates-examples-button = Beispielvorlagen hinzufügen
templates-examples-done = Beispielvorlagen: { $files } geschrieben, { $skipped } übersprungen (schon vorhanden), { $rules } Ordnerregeln und { $book } Adressbuch hinzugefügt
templates-examples-failed = Die Beispielvorlagen konnten nicht hinzugefügt werden: { $reason }
