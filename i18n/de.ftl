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

# templates #1207
tpl-ph-title = der Name der neuen Notiz
tpl-ph-date = das heutige Datum, als 2026-12-03
tpl-ph-time = die Uhrzeit jetzt, als 09:05
tpl-ph-date-format = das heutige Datum in eigenem Format
tpl-ph-cursor = wohin der Cursor kommt
tpl-ph-selection = der markierte Text der geöffneten Notiz
tpl-ph-clipboard = der Text der Zwischenablage
tpl-ph-link = ein Link auf die zuvor geöffnete Notiz
tpl-ph-prompt = eine Frage, die Antwort kommt hierher
tpl-ph-prompt-choices = eine Frage mit Auswahl, die erste ist die Vorgabe
tpl-ph-prompt-again = die Antwort auf eine frühere Frage, noch einmal
tpl-ph-people = eine Frage nach Personen, eine Zeile je Person
tpl-ph-people-again = die Personen einer früheren Frage, noch einmal
tpl-letter-year4 = Jahr, vierstellig
tpl-letter-year2 = Jahr, zweistellig
tpl-letter-month = Monat
tpl-letter-day = Tag
tpl-letter-hour = Stunde, 00 bis 23
tpl-letter-minute = Minute
tpl-letter-second = Sekunde
tpl-unknown-placeholder = kein Platzhalter: bleibt wie geschrieben

# templates #1203
palette-person-typed = „{ $name }“ so übernehmen
palette-person-none = Noch niemand gewählt
palette-person-picked = Gewählt: { $names }
palette-person-end = Enter bei leerem Feld beendet die Liste

# templates #1211
tpl-merge-title = „{ $template }“ einfügen
tpl-merge-header = { $title } · Schlüssel { $i } von { $n }, die sich unterscheiden
tpl-merge-field = { $key }: { $old } behalten oder { $new } nehmen?
tpl-merge-keep = { $old } behalten
tpl-merge-overwrite = Mit { $new } überschreiben
tpl-merge-add = Neue Einträge von { $new } hinzufügen
tpl-merge-keep-rest = Alle übrigen behalten
tpl-merge-overwrite-rest = Alle übrigen überschreiben
tpl-merge-empty = (leer)
tpl-merge-added = Hinzugefügt: { $keys }
tpl-merge-same = Gleich: { $keys }
tpl-merge-kept = Behalten: { $keys }
tpl-merge-kept-created = created ({ $date })
tpl-merge-kept-created-undated = created
tpl-merge-kept-owned = { $key } (verwaltet von { $owner })
tpl-merge-owner-shale = Shale
tpl-merge-closed = Die Notiz ist nicht mehr zum Bearbeiten geöffnet, daher wurde nichts eingefügt

# templates #1204
link-make-title = „{ $name }“ anlegen
link-make-use = { $name } verwenden ({ $why })
link-make-same-email = gleiche E-Mail-Adresse
link-make-same-name = gleicher Name
link-make-person = Neue Person in { $book } (ohne Datumspräfix)
link-make-note = Neue Notiz in { $folder }
link-make-another = Neue Notiz in einem anderen Ordner…
link-make-folder = „{ $name }“ anlegen in
link-make-root = oberste Ebene des Vaults
link-attendees-heading = Teilnehmer
person-created-failed = Das Datum der Erstellung konnte nicht in „{ $name }“ geschrieben werden: { $why }
person-move-taken = „{ $folder }“ enthält schon eine Datei „{ $name }“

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
tpl-ph-week-start = der erste Tag dieser Woche, etwa 2026-12-07
tpl-ph-week-end = der letzte Tag dieser Woche, etwa 2026-12-13
tpl-ph-week-start-format = der erste Tag dieser Woche im eigenen Format
tpl-ph-week-end-format = der letzte Tag dieser Woche im eigenen Format
tpl-letter-iso-year = Jahr der ISO-Woche, vier Ziffern
tpl-letter-iso-week = ISO-Woche, zwei Ziffern
