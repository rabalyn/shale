# Shale-Oberflächentexte, Deutsch (LANG-001, ADR-0071).

language-name = Deutsch

# Zahlen: das Trennzeichen zwischen Dreiergruppen von Ziffern (LANG-011).
number-group = .

# Die Befehlspalette (LANG-014).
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

# Einstellungen → Erscheinungsbild → Sprache (LANG-009).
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

# templates #1215
palette-event-label = Termin
palette-event-field = Termin: …
palette-event-today = Heute
palette-event-all-day = ganztägig
palette-event-untitled = (ohne Titel)
palette-event-planner = Planer…
palette-event-planner-key = Tab
palette-event-none = Kein Termin
palette-event-refresh = Kalender aktualisieren
palette-event-as-of = Kalenderdaten von { $time }
palette-event-own = Deine Antworten: { $replies }
palette-event-keys = Tab öffnet den Planer, Enter wählt, Esc bricht ab
palette-planner-day = Tag
palette-planner-week = Woche
palette-planner-month = Monat
palette-planner-search = Termine suchen (±1 Jahr)…
palette-planner-no-match = Kein Termin passt
palette-planner-more = + { $shown } weitere
palette-planner-keys = Pfeile bewegen, Bild auf und Bild ab wechseln den Zeitraum, D W M wechseln die Ansicht, / sucht, Enter wählt, Esc geht zurück
palette-weekday-0 = Mo
palette-weekday-1 = Di
palette-weekday-2 = Mi
palette-weekday-3 = Do
palette-weekday-4 = Fr
palette-weekday-5 = Sa
palette-weekday-6 = So
palette-update-from-event = Notiz aus ihrem Kalendertermin aktualisieren
tpl-ph-event-title = der Titel des gewählten Kalendertermins
tpl-ph-event-start = wann der Termin beginnt, als Datum und Uhrzeit
tpl-ph-event-start-format = wann der Termin beginnt, in deinem eigenen Format
tpl-ph-event-end = wann der Termin endet, als Datum und Uhrzeit
tpl-ph-event-end-format = wann der Termin endet, in deinem eigenen Format
tpl-ph-event-date = der Tag, an dem der Termin beginnt
tpl-ph-event-time = die Uhrzeit, zu der der Termin beginnt
tpl-ph-event-location = der Ort des Termins
tpl-ph-event-organizer = wer den Termin organisiert, als Link, wenn du die Person kennst
tpl-ph-event-attendees = die Teilnehmenden, eine Zeile je Person, mit ihrer Antwort
tpl-ph-event-description = die Beschreibung des Termins
tpl-ph-event-url = der Link des Termins
tpl-ph-event-calendar = der Name des Kalenders
tpl-event-fallback-title = Besprechung
tpl-event-reply-accepted = zugesagt
tpl-event-reply-declined = abgesagt
tpl-event-reply-tentative = vorläufig
tpl-event-reply-none = keine Antwort
tpl-event-update = Aus Termin aktualisieren
tpl-event-update-title = Aktualisieren aus "{ $title }"
tpl-event-update-no-key = Diese Notiz hat keinen Kalendertermin
tpl-event-update-missing = Der Termin dieser Notiz wurde in den angezeigten Kalendern nicht gefunden
tpl-event-update-same = Der Termin hat sich seit dem Anlegen dieser Notiz nicht geändert
tpl-event-update-nothing = Der Termin hat sich geändert, aber an den Eigenschaften der Notiz muss nichts angepasst werden
calendar-meeting-note = Besprechungsnotiz
calendar-meeting-note-hover = Die Notiz öffnen, die aus diesem Termin angelegt wurde
settings-own-addresses = Deine weiteren Adressen
settings-own-addresses-hint = Gemeinsame oder Funktionsadressen, an die Einladungen gehen, je CalDAV-Konto, durch Kommas getrennt. Ein Termin gilt nur dann als abgesagt, wenn jede eingeladene Adresse von dir abgesagt hat.
settings-own-addresses-example = gemeinsam@example.com, team@example.com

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
start-create-examples = Vault mit Beispielen anlegen
start-create-examples-hover = Ein neuer Vault mit Beispielvorlagen für Personen, Besprechungen, ein Tages- und ein Wochenjournal und Schnellnotizen
start-create-empty = Leeren Vault anlegen
start-create-empty-hover = Ein neuer Vault ohne Inhalt

# templates #1215 (people of Update from event)
tpl-event-removed = aus dem Termin entfernt
tpl-event-person-header = { $title } · Person { $i } von { $n }
tpl-event-person-added = { $name } ist jetzt eingeladen: zu den Teilnehmenden hinzufügen?
tpl-event-person-add = Zu den Teilnehmenden hinzufügen
tpl-event-person-skip = Überspringen
tpl-event-person-removed = { $name } ist nicht mehr eingeladen: was passiert mit der Zeile?
tpl-event-person-strike = Zeile durchstreichen
tpl-event-person-remove = Zeile entfernen
tpl-event-person-keep = Zeile behalten
tpl-event-person-missing = Nicht mehr in der Notiz: { $names }

# add-on pages #1093 (Einstellungen → Add-ons und die Seite jedes Add-ons)
addon-page-open-link = Seite von { $name } öffnen
addon-page-add-ons-note = Die Einstellungen eines Add-ons stehen auf seiner eigenen Seite unterhalb von Add-ons.
addon-page-not-installed-line = { $name } ist nicht installiert
addon-page-switch-line = Schalter und Berechtigungen:
addon-page-switch-link = Einstellungen → Add-ons
addon-page-off-note = { $name } ist ausgeschaltet. Die Einstellungen werden so gezeigt, wie sie gespeichert sind, und lassen sich erst ändern, wenn es an ist.
addon-page-off-button = Hier klicken, um { $name } einzuschalten
addon-page-missing-note = { $name } ist nicht installiert.
addon-page-missing-button = Hier klicken, um { $name } zu installieren
addon-page-no-settings = { $name } hat keine Einstellungen.
addon-page-publishing-line = Die Einstellungen von { $sink } stehen auf der Seite seines Add-ons.
addon-page-links-refused = Nicht angezeigte Links:
addon-page-link-refused = { $name }: { $reason }
addon-page-links-refused-more = und { $count } weitere
importer-page-read-from = Lesen aus
importer-page-into-folder = In einen neuen Ordner
importer-page-cancel = Abbrechen
importer-page-another = Noch einen importieren
importer-page-no-vault = Öffne zuerst einen Vault: Die Notizen kommen in einen neuen Ordner darin.

# Links der Add-ons an den Stellen des Programms #1240 (Import-Dialog und -Seite, Menü Neue Notiz, Chat-Ansicht, Seite Add-ons)
import-more-ways = Weitere Wege zum Import
addon-link-tip = Add-on { $name }
addon-links-more = und { $count } weitere…
addon-links-more-tip = Es gibt mehr Links von Add-ons, als hier Platz haben: siehe Einstellungen → Add-ons

# Seite des Web-Clippers #1093 (Einstellungen → Web-Clipper, unterhalb von Add-ons)
clipper-page-name = Web-Clipper
clipper-page-extension-title = Browser-Erweiterung
clipper-page-extension-get = Die Erweiterung wird im Browser installiert: über den Store-Eintrag des Browsers oder über das Paket der Erweiterung in jeder Shale-Version. Danach unten den Browser ankreuzen, damit er gespeicherte Seiten an Shale übergeben kann.
clipper-page-extension-options = Was ein Speichern übernimmt (den Artikel oder die ganze Seite) und wie Bilder gespeichert werden, wird im Browser eingestellt, auf der Einstellungsseite der Erweiterung, nicht hier.
