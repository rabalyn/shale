# Shale-Oberflächentexte, Deutsch (LANG-001, ADR-0071).

language-name = Deutsch

# Zahlen: das Trennzeichen zwischen Dreiergruppen von Ziffern (LANG-011).
number-group = .
number-decimal = ,

# Daten: die Namen der Monate und Wochentage und die Muster, in denen sie stehen (LANG-011).
date-month-1 = Januar
date-month-2 = Februar
date-month-3 = März
date-month-4 = April
date-month-5 = Mai
date-month-6 = Juni
date-month-7 = Juli
date-month-8 = August
date-month-9 = September
date-month-10 = Oktober
date-month-11 = November
date-month-12 = Dezember
date-month-short-1 = Jan.
date-month-short-2 = Feb.
date-month-short-3 = März
date-month-short-4 = Apr.
date-month-short-5 = Mai
date-month-short-6 = Juni
date-month-short-7 = Juli
date-month-short-8 = Aug.
date-month-short-9 = Sept.
date-month-short-10 = Okt.
date-month-short-11 = Nov.
date-month-short-12 = Dez.
date-weekday-1 = Montag
date-weekday-2 = Dienstag
date-weekday-3 = Mittwoch
date-weekday-4 = Donnerstag
date-weekday-5 = Freitag
date-weekday-6 = Samstag
date-weekday-7 = Sonntag
date-weekday-short-1 = Mo.
date-weekday-short-2 = Di.
date-weekday-short-3 = Mi.
date-weekday-short-4 = Do.
date-weekday-short-5 = Fr.
date-weekday-short-6 = Sa.
date-weekday-short-7 = So.
date-long = { $weekday }, { $day }. { $month } { $year }
date-short = { $weekday }, { $day }. { $month } { $year }
date-moment = { $date }, { $time }

# Geld: wo das Zeichen einer Währung ($, €) oder ihre drei Buchstaben stehen (LANG-025).
money-sign = { $minus }{ $number } { $sign }
money-letters = { $minus }{ $number } { $sign }

# Texte von Add-ons (#1230): einer, den keine Datei hat, und ein Wert einer Art, die Shale nicht kennt.
i18n-text-missing = Text fehlt

# Die gemeinsamen Wörter, die Add-ons benutzen (ADR-0092, EXT-582).
addon-common-add = Hinzufügen
addon-common-all = Alle
addon-common-back = Zurück
addon-common-cancel = Abbrechen
addon-common-clear = Leeren
addon-common-close = Schließen
addon-common-copy = Kopieren
addon-common-delete = Löschen
addon-common-details = Details
addon-common-done = Erledigt
addon-common-edit = Bearbeiten
addon-common-error = Fehler
addon-common-loading = Wird geladen
addon-common-more = Mehr
addon-common-name = Name
addon-common-new = Neu
addon-common-next = Weiter
addon-common-no = Nein
addon-common-none = Keine
addon-common-open = Öffnen
addon-common-open-in-the-browser = Im Browser öffnen
addon-common-refresh = Aktualisieren
addon-common-remove = Entfernen
addon-common-save = Speichern
addon-common-search = Suchen
addon-common-settings = Einstellungen
addon-common-today = Heute
addon-common-try-again = Erneut versuchen
addon-common-undo = Rückgängig
addon-common-unknown = Unbekannt
addon-common-yes = Ja
# Eine Sprachdatei eines Add-ons, die nicht benutzt wird, mit dem Grund (LANG-019).
addon-page-language-file = { $name }: { $reason }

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
tpl-merge-title-capture = „{ $template }“ erfassen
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
tpl-capture-drop-ins = In die offene Notiz
tpl-capture-captures = Erfassen
tpl-menu-new-notes = Vorlagen für neue Notizen
tpl-merge-closed = Die Notiz ist nicht mehr zum Bearbeiten geöffnet, daher wurde nichts eingefügt
tpl-insert-closed = Die Notiz ist nicht zum Bearbeiten offen, darum wurde nichts geschrieben
property-changed-meanwhile = nicht gespeichert: in der Notiz steht jetzt „{ $value }“
insert-changed = Die Notiz wurde inzwischen geändert, darum wurde nichts eingefügt
tpl-insert-changed = Die Notiz wurde während der Fragen der Vorlage geändert, darum wurde nichts eingefügt
tpl-insert-unreadable = Diese Notiz konnte nicht gelesen werden, darum wird nichts eingefügt
tpl-insert-conflict = Diese Notiz hat eine Konfliktkopie: wähle zuerst eine; es wurde nichts eingefügt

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
tpl-ph-event-details = eine Zeile für jede Angabe des Termins
tpl-ph-event-join = der Link zum Beitreten
tpl-ph-event-categories = die Kategorien des Termins
tpl-ph-event-status = vorläufig, abgesagt oder bestätigt
tpl-ph-event-repeats = wie sich der Termin wiederholt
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
calendar-copy-link = Link kopieren
calendar-copy-link-hover = Einen Link auf diesen Termin kopieren, für eine Notiz
calendar-link-hint = Klicken, um den Termin im Kalender zu zeigen
calendar-link-hint-ctrl = Strg+Klick, um den Termin im Kalender zu zeigen
calendar-link-missing = Der Termin ist in keinem eingeschalteten Kalender.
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
example-h-goal = Ziel
example-h-team = Team
example-h-status = Status
example-h-date = Datum
example-h-decided-by = Entschieden von
example-h-why = Warum
example-h-cost = Kosten
example-h-effort = Aufwand
example-h-when = Wann
example-h-what = Was
example-h-where = Wo
example-h-packing = Packliste
example-h-travellers = Mitreisende
example-h-preparation = Vorbereitung
example-h-questions = Fragen
example-h-bring = Mitbringen
example-h-decision = Entscheidung
example-h-source = Quelle
example-h-summary = Zusammenfassung
example-h-quotes = Zitate
example-h-agreed = Was vereinbart wurde
example-h-next = Nächste Schritte
example-h-from = Von
example-h-reply-by = Antwort bis
example-h-open-tasks = Offene Aufgaben
example-h-clippings = Ausschnitte
example-label-insert = Einfügen
example-label-status = Status
example-label-team = Teammitglied
example-label-subject = Betreff
example-label-kind = Art
example-label-author = Autor
example-label-travellers = Mitreisende Person
example-label-goal = Ziel
example-label-attendees = Teilnehmer
example-label-what = Was wird entschieden
example-label-who = Wer
example-label-task = Aufgabe
example-label-source = Quelle
example-label-title = Titel
example-label-first = Erstes
example-label-second = Zweites
example-c-planned = geplant
example-c-active = aktiv
example-c-paused = pausiert
example-c-book = Buch
example-c-article = Artikel
example-c-to-read = noch lesen
example-c-reading = wird gelesen
example-c-read = gelesen
example-c-proposed = vorgeschlagen
example-c-accepted = angenommen
example-c-rejected = abgelehnt
example-c-on-track = im Plan
example-c-at-risk = gefährdet
example-c-blocked = blockiert
templates-examples-title = Beispielvorlagen
templates-examples-hint = Fügt 24 Beispielvorlagen in den Ordnern New notes, Drop-in und Capture hinzu. Vorhandene Dateien werden übersprungen; nichts wird überschrieben.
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
tpl-event-reply-failed = Die Antworten wurden nicht in „{ $name }“ geschrieben: { $why }
tpl-event-detail-when = Wann
tpl-event-detail-join = Beitreten
tpl-event-detail-location = Ort
tpl-event-detail-organizer = Organisator
tpl-event-detail-calendar = Kalender
tpl-event-detail-repeats = Wiederholung
tpl-event-detail-status = Status
tpl-event-detail-categories = Kategorien
tpl-event-detail-links = Links
tpl-event-detail-attachments = Anhänge
tpl-event-status-tentative = vorläufig
tpl-event-status-cancelled = abgesagt
tpl-event-status-confirmed = bestätigt
tpl-event-detail-header = { $title }: Angabe { $i } von { $n }
tpl-event-detail-changed = Der Termin hat sich geändert: { $old } ist jetzt { $new }
tpl-event-detail-added = Neu im Termin: { $new }
tpl-event-detail-removed = Nicht mehr im Termin: { $old }
tpl-event-detail-add = Zeile hinzufügen
tpl-event-detail-replace = Zeile ersetzen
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
# die Engine eines PDF-Exports ist ein Add-on (EXT-227, #1026)
engine-missing-note = Typst braucht das Add-on { $name }, das nicht installiert ist.
engine-missing-button = Hier klicken, um die Installation und Einrichtung von { $name } zu öffnen
engine-off-note = Typst braucht das Add-on { $name }, das ausgeschaltet ist.
engine-off-button = Hier klicken, um { $name } einzuschalten
# der LaTeX-Export und die LaTeX-Vorlagen sind auch ein Add-on (EXT-275, #1239)
latex-missing-note = Der LaTeX-Export und die LaTeX-Vorlagen brauchen das Add-on { $name }, das nicht installiert ist.
latex-off-note = Der LaTeX-Export und die LaTeX-Vorlagen brauchen das Add-on { $name }, das ausgeschaltet ist.
addon-page-engine-line = { $name }: { $version }, Schriften: { $fonts }
addon-page-engine-checking = { $name }: wird geprüft ...
addon-page-engine-disabled = { $name } ist ausgeschaltet: { $reason }
addon-page-engine-check = { $name } prüfen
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

# der Import sucht vor dem Schreiben im Tresor nach Dateien, die er verlinken darf #1531
import-prove-task = Suche nach Dateien, die der Tresor schon hat …
import-prove-running = Suche nach Dateien, die der Tresor schon hat … Abbrechen beendet die Suche.
import-prove-cancelled = Die Suche nach Dateien, die der Tresor schon hat, wurde abgebrochen: es wurde nichts importiert.

# die Seite Excalidraw unter Add-ons und der Weg zu Einstellungen → Zeichnungen (#1766)
excalidraw-page-built-in = Excalidraw-Zeichnungen sind in Shale eingebaut: Es gibt nichts zu installieren oder einzuschalten.
excalidraw-page-files = Shale öffnet und bearbeitet .excalidraw- und .excalidraw.md-Dateien.
drawings-settings-button = Einstellungen für Zeichnungen
drawings-open-how = So öffnet sich eine Zeichnung
drawings-open-plain = Ohne farbige Kabel
drawings-open-own = Jedes Kabel in einer eigenen Farbe
drawings-open-kind = Ein Farbton je Art der Verkabelung
cable-hues-title = Farben der Kabelarten
cable-colour-red = Rot
cable-colour-orange = Orange
cable-colour-green = Grün
cable-colour-cyan = Cyan
cable-colour-blue = Blau
cable-colour-violet = Violett
cable-colour-yellow = Gelb
cable-colour-brown = Braun
cable-colour-grey = Grau
cable-hues-own = Eigene Farbe…
cable-hues-on-light = Auf der hellen Zeichenfläche
cable-hues-on-dark = Auf der dunklen Zeichenfläche
cable-hues-alike = { $first } und { $second } sehen ähnlich aus.
cable-hues-reset = Farben zurücksetzen
cable-hues-reset-none = Alle Farben sind die Standardfarben.

# Seite des Web-Clippers #1093 (Einstellungen → Web-Clipper, unterhalb von Add-ons)
clipper-page-name = Web-Clipper
clipper-page-extension-title = Browser-Erweiterung
clipper-page-extension-get = Die Erweiterung wird im Browser installiert: über den Store-Eintrag des Browsers oder über das Paket der Erweiterung in jeder Shale-Version. Danach unten den Browser ankreuzen, damit er gespeicherte Seiten an Shale übergeben kann.
clipper-page-extension-options = Was ein Speichern übernimmt (den Artikel oder die ganze Seite) und wie Bilder gespeichert werden, wird im Browser eingestellt, auf der Einstellungsseite der Erweiterung, nicht hier.

# graph: tags (LINK-058 und folgende, #1135)
graph-keys = Pfeile: Knoten · Tab: weiter · Enter: öffnen · { $menu }: Menü · + -: Zoom · F, 0: einpassen · Umschalt+Pfeile: verschieben · Esc: Knoten verlassen
graph-tag-forces = Schlagwort-Kräfte
graph-tag-forces-n = Schlagwort-Kräfte ({ $n })
graph-tag-forces-tip = Wähle Schlagwörter, deren Notizen sich zusammenziehen: Die Notizen mit einem gewählten Schlagwort wandern zur Mitte der Notizen dieses Schlagworts
graph-tag-search = Schlagwort suchen
graph-tag-clear = Leeren
graph-tag-none = Noch keine #Schlagwörter in diesem Vault.
graph-tag-strength-tip = Wie stark die Notizen dieses Schlagworts zusammengezogen werden (1 bis 10)
graph-tags = Schlagwörter
graph-tags-tip = Zeigt für jedes Schlagwort einen Knoten, verbunden mit seinen Notizen
graph-tag-scope-all = Alle Schlagwörter
graph-tag-scope-open = Schlagwörter der offenen Notiz
graph-tag-scope-open-linked = Schlagwörter der offenen Notiz und der Notizen, auf die sie verweist

# graph: Datum der Ringe (LINK-056) und die Pin-Taste (LINK-040)
graph-date-created = Erstellt
graph-date-modified = Geändert
graph-rings-by = Ringe nach
graph-rings-by-tip = Nach welchem Datum sich die Ringe richten: dem Tag, an dem eine Notiz erstellt wurde, oder dem Tag ihrer letzten Änderung. Die Jahre, die Monate und der Monat im Fokus folgen ihm.
graph-follow = Der offenen Notiz folgen
graph-follow-tip = Der offenen Notiz folgen: Der Graph wechselt zu der Notiz, die du öffnest (in jedem Bereich), und hebt sie hervor. Aus: Der Graph bleibt, wie er ist.

# graph: die Menüs der Graph-Ansichten (LINK-070 bis LINK-045, #1131)
graph-view-title = Ansicht: { $name }
graph-view-name = Name dieser Graph-Ansicht
graph-view-new = Neue Graph-Ansicht
graph-view-save-now = Jetzt speichern (Strg+S)
graph-view-sync = Abgleichen
graph-view-pull = Holen
graph-view-push = Senden
graph-view-pull-tip = Übernimmt Anordnung und Filter dieser Graph-Ansicht in die, in der du bist
graph-view-push-tip = Sendet Anordnung und Filter der Graph-Ansicht, in der du bist, an diese
graph-view-no-other = Keine andere Graph-Ansicht ist geöffnet
graph-view-open = Öffnen
graph-view-no-saved = Noch keine gespeicherte Graph-Ansicht
graph-view-forget = Vergessen
graph-view-forget-tip = Löscht die gespeicherte Datei dieser Graph-Ansicht
graph-view-history = Verlauf
graph-view-no-history = Noch keine frühere Version
graph-view-restore-tip = Übernimmt diese Version in die Graph-Ansicht

# graph: die Zeile über dem Graphen, die Zählung und das kleine Zeichen (LINK-029, LINK-034, LINK-039, LINK-056, LINK-058)
graph-month-only = Nur { $month } { $year } zeigen
graph-month-all = Alle Monate zeigen
graph-show-all = Alles zeigen
graph-show-all-tip = Passt alles in die Ansicht ein und zeigt wieder jeden Monat
graph-rings-by-now = Ringe nach: { $date }
graph-limit-show-all = Alle { $total } zeigen
graph-limit-only-newest = Nur die 500 neuesten zeigen
graph-limit-only-linked = Nur die 500 am stärksten verlinkten zeigen
graph-limit-why-newest = Der Graph zeichnet höchstens 500 Notizen: die neuesten
graph-limit-why-linked = Der Graph zeichnet höchstens 500 Notizen: die mit den meisten Verweisen
graph-left-out-n = { $shown } ausgelassen
graph-count-notes =
    { $count ->
        [one] { $shown } Notiz
       *[other] { $shown } Notizen
    }
graph-count-links =
    { $count ->
        [one] { $shown } Verweis
       *[other] { $shown } Verweise
    }
graph-count-links-hidden = { $links } Verweise, { $hidden } ausgeblendet
graph-count-tags =
    { $count ->
        [one] { $shown } Schlagwort
       *[other] { $shown } Schlagwörter
    }
graph-count-limited-newest = { $shown } neueste von { $total } Notizen
graph-count-limited-linked = { $shown } am stärksten verlinkte von { $total } Notizen
graph-sign-filter-off = Filter: { $off } aus
graph-sign-filter-focus = Filter: { $focus }
graph-sign-filter-focus-off = Filter: { $focus }, { $off } aus
graph-sign-older-hidden = +{ $hidden } ältere ausgeblendet
graph-sign-hidden = +{ $hidden } ausgeblendet

# graph: das Suchfeld, seine Arten und was der Graph sagt, solange ein Suchbegriff gesetzt ist (LINK-077 bis LINK-084)
graph-search-hint = Im Graphen suchen…
graph-search-tip = Zeigt nur die passenden Notizen. Es gilt die Suchsprache der Suche. / oder Strg+F springt in dieses Feld
graph-search-clear = Suche löschen
graph-search-kind-notes = Notizen
graph-search-kind-tip = Nur { $kind } durchsuchen{ $letter }
graph-search-kind-prefix-tip = Das Präfix im Text bestimmt die Art
graph-search-depth = Tiefe
graph-search-depth-tip = Wie viele Verweise von einem Treffer entfernt Notizen gezeigt werden. Bei 0 nur die Treffer
graph-search-addon-off = Add-on aus
graph-search-searching = Suche läuft…
graph-search-partial = unvollständig
graph-search-partial-tip = Die Suche wurde vorzeitig beendet. Grenze die Anfrage ein
graph-search-none = Keine Notiz passt
graph-search-hidden =
    { $count ->
        [one] { $shown } Treffer durch die Filter ausgeblendet
       *[other] { $shown } Treffer durch die Filter ausgeblendet
    }
graph-search-refused = { $source } wird im Graphen nicht gezeigt
graph-search-several = Wähle eine Art von Notizen
graph-count-hits =
    { $count ->
        [one] { $shown } Treffer
       *[other] { $shown } Treffer
    }
graph-count-hits-limited = { $shown } von { $total } Treffern gezeigt
graph-count-near = { $shown } in der Nähe

# graph: das Filter-Popup und sein Untermenü (LINK-034 bis LINK-036, LINK-048, LINK-049, LINK-053)
graph-filter = Filter
graph-filter-off = Filter ({ $off } aus)
graph-filter-focus = Filter: { $focus }
graph-filter-focus-off = Filter: { $focus } ({ $off } aus)
graph-filter-more = Weitere Filter
graph-filter-more-off = Weitere Filter ({ $off } aus)
graph-filter-time = Zeit
graph-filter-years = Jahre
graph-filter-months = Monate
graph-filter-type = Typ
graph-filter-types = Typen
graph-filter-none-yet = Noch keine Notizen
graph-filter-only = Nur { $focus }
graph-filter-months-all-tip = Zeigt die Notizen jedes Monats wieder (Esc im Graphen tut dasselbe)
graph-filter-all = Alle
graph-filter-none = Keine
graph-filter-show-years = Jedes Jahr zeigen
graph-filter-hide-years = Jedes Jahr ausblenden
graph-filter-show-months = Jeden Monat zeigen
graph-filter-hide-months = Jeden Monat ausblenden
graph-filter-show-types = Jeden Typ zeigen
graph-filter-hide-types = Jeden Typ ausblenden
graph-numbers-link = Zahlen: Einstellungen → Graph
graph-numbers-tip = Die Anzahl der Notizen in dieser Liste und die Grenze für die Verweise einer Notiz mit vielen Verweisen

# graph: Farben und ihre Legende (LINK-051, LINK-052, LINK-053), die Wochen der Ringe (LINK-038)
graph-colours = Farben
graph-colours-now = Farben: { $mode }
graph-colours-off = Aus
graph-colours-type = Typ
graph-colours-age = Alter
graph-settings-item = Graph-Einstellungen…
graph-more-tip = Weitere Graph-Optionen
graph-age-no-date = Kein Datum
graph-age-title = Alter, von
graph-age-today = heute
graph-legend-more = +{ $n } weitere
graph-age-same = Am selben Tag
graph-age-week-before = Bis zu einer Woche vorher
graph-age-week-after = Bis zu einer Woche danach
graph-age-month-before = Bis zu einem Monat vorher
graph-age-month-after = Bis zu einem Monat danach
graph-age-quarter-before = Bis zu 3 Monate vorher
graph-age-quarter-after = Bis zu 3 Monate danach
graph-age-year-before = Bis zu einem Jahr vorher
graph-age-year-after = Bis zu einem Jahr danach
graph-age-older-before = Mehr als ein Jahr vorher
graph-age-older-after = Mehr als ein Jahr danach
graph-age-same-as = am selben Tag wie
graph-age-before = { $span } vor
graph-age-after = { $span } nach
graph-span-days =
    { $count ->
        [one] { $shown } Tag
       *[other] { $shown } Tage
    }
graph-span-weeks =
    { $count ->
        [one] { $shown } Woche
       *[other] { $shown } Wochen
    }
graph-span-months =
    { $count ->
        [one] { $shown } Monat
       *[other] { $shown } Monate
    }
graph-span-years =
    { $count ->
        [one] { $shown } Jahr
       *[other] { $shown } Jahre
    }
graph-week-short = KW{ $number }

# graph: die Beschriftungen der Jahresringe (LINK-073 bis LINK-076)
graph-week-dated = KW { $number } · { $day }. { $month }
graph-sticky = { $year } · { $month }
graph-sticky-week = { $year } · { $month } · { $week }
graph-label-out = − { $label }
graph-label-zoom = Zoomen auf { $what }
graph-label-zoom-out = Herauszoomen auf { $what }
graph-label-day = { $day }. { $month } { $year }
graph-month-short-1 = Jan.
graph-month-short-2 = Feb.
graph-month-short-3 = Mär.
graph-month-short-4 = Apr.
graph-month-short-5 = Mai
graph-month-short-6 = Juni
graph-month-short-7 = Juli
graph-month-short-8 = Aug.
graph-month-short-9 = Sept.
graph-month-short-10 = Okt.
graph-month-short-11 = Nov.
graph-month-short-12 = Dez.
graph-month-long-1 = Januar
graph-month-long-2 = Februar
graph-month-long-3 = März
graph-month-long-4 = April
graph-month-long-5 = Mai
graph-month-long-6 = Juni
graph-month-long-7 = Juli
graph-month-long-8 = August
graph-month-long-9 = September
graph-month-long-10 = Oktober
graph-month-long-11 = November
graph-month-long-12 = Dezember

# graph: die Schritte von Zurück und Vor (LINK-054, LINK-055)
graph-back = Zurück: { $what }
graph-back-none = Zurück: nichts rückgängig zu machen
graph-forward = Vor: { $what }
graph-forward-none = Vor: nichts zu wiederholen
graph-back-leave-out = „{ $name }“ auslassen
graph-back-bring-back = „{ $name }“ zurückholen
graph-back-leave-out-n =
    { $count ->
        [one] { $shown } Notiz auslassen
       *[other] { $shown } Notizen auslassen
    }
graph-back-bring-back-n =
    { $count ->
        [one] { $shown } Notiz zurückholen
       *[other] { $shown } Notizen zurückholen
    }
graph-back-year-off = Jahr { $year } aus
graph-back-year-on = Jahr { $year } an
graph-back-month-off = { $month } aus
graph-back-month-on = { $month } an
graph-back-type-off = Typ { $type } aus
graph-back-type-on = Typ { $type } an
graph-back-undated-off = Notizen ohne Datum aus
graph-back-undated-on = Notizen ohne Datum an
graph-back-tags-off = Schlagwörter aus
graph-back-tags-on = Schlagwörter an
graph-back-tag-scope = Auswahl der Schlagwörter
graph-back-focus = Fokus auf { $month } { $year }
graph-back-filter-change = Filteränderung
graph-back-search = Suche „{ $term }“
graph-back-search-clear = Suche löschen
graph-back-search-change = Suchänderung

# search: die Schaltfläche, die die Suche in einer Graph-Ansicht zeigt (NAV-082)
search-show-in-graph = Graph
search-show-in-graph-tip = Zeigt diese Suche in einer Graph-Ansicht
graph-view-save-failed = Die Graph-Ansicht „{ $name }“ konnte nicht gespeichert werden: { $why }
graph-view-forget-failed = Die gespeicherte Graph-Ansicht konnte nicht gelöscht werden: { $why }
graph-leave-waiting = Warte, bis die Dateien des Vaults frei sind, um die Graph-Ansichten zu speichern…
graph-leave-still-busy = Die Dateien des Vaults sind noch in Benutzung, daher wird der Vault nicht verlassen und keine Graph-Ansicht geht verloren. Versuche es noch einmal, wenn die Synchronisierung oder das Speichern fertig ist
graph-view-kept-in-recovery = Die Graph-Ansicht „{ $name }“ konnte nicht im Vault gespeichert werden, weil die Dateien des Vaults in Benutzung waren. Ihre Datei liegt stattdessen hier: { $where }
graph-view-kept-after-failure = Die Graph-Ansicht „{ $name }“ konnte nicht im Vault gespeichert werden. Ihre Datei liegt stattdessen hier: { $where }
graph-view-not-kept = Die Graph-Ansicht „{ $name }“ konnte nicht geschrieben und auch nicht gesichert werden: { $why }
graph-view-busy = Die Dateien des Vaults werden gerade von einer Synchronisierung oder einem Speichern benutzt, daher wurde die Graph-Ansicht nicht geschrieben oder gelöscht. Es geht nichts verloren: versuche es gleich noch einmal.
graph-view-kept = Die Graph-Ansicht „{ $name }“ wurde zwischenzeitlich woanders geändert. Deine wurde gespeichert; die andere Version bleibt als { $copies } erhalten.

# Einstellungen: der Reiter Graph (LINK-065, LINK-066)
settings-graph-colours = Farben der Notiztypen
settings-graph-colours-hint = Der Graph färbt eine Notiz nach ihrem Typ. Bis du eine Farbe wählst, gilt die des Farbschemas; sie ist in einem dunklen und einem hellen Schema dieselbe, soweit sie dort lesbar ist. Erweiterungen können Typen hinzufügen; jeder `type:`-Wert deiner Notizen steht mit einer eigenen Farbe in der Liste (der Wert einer ausgeschalteten Erweiterung abgedunkelt), und was du für die Typen einer ausgeschalteten Erweiterung gewählt hast, kommt mit der Erweiterung zurück. Gespeichert in der Einstellungsdatei dieses Computers.
settings-graph-colour-tip = Die Farbe dieses Typs wählen
settings-graph-addon = ({ $addon })
settings-graph-addon-off = ({ $addon }, aus)
settings-graph-reset = Zurücksetzen
settings-graph-reset-tip = Zurück zur Farbe des Farbschemas
settings-graph-type-skipped = Ein Notiztyp wurde übersprungen: { $problem }
settings-graph-links = Verweise einer Notiz mit vielen Verweisen
settings-graph-limit = Verweise einer Notiz mit vielen Verweisen begrenzen
settings-graph-limit-tip = In den Jahresringen: Eine Notiz mit vielen Verweisen zeichnet nur ihre neuesten; zeige darauf, um alle zu sehen
settings-graph-limit-over = mehr als
settings-graph-limit-keep = Verweise: nur die neuesten
settings-graph-top = Am stärksten verlinkte Notizen
settings-graph-top-count = Notizen in der Liste der am stärksten verlinkten
settings-graph-numbers-hint = Diese Zahlen gelten für diesen Vault. Die Jahre, die Monate und die Notizen, die der Graph auslässt, stellst du im Graphen selbst ein, in seinem Filter.

# Notiztypen: die Namen der Typen von Shale (LINK-064, LINK-067)
note-type-notes = Notizen
note-type-drawings = Zeichnungen
note-type-boards = Boards
note-type-persons = Personen
note-type-mails = E-Mails
note-type-events = Termine
note-type-clippings = Ausschnitte und Beiträge
note-type-chats = Chat-Archive
note-type-missing = Fehlende Notizen
note-type-other = Sonstige

# das Zugangsregister (EXT-194): Einstellungen → Add-ons → Zugänge, und die Wahl eines Zugangs in einem Konto
settings-logins-title = Zugänge
settings-logins-intro = Ein Zugang ist ein Server mit einem Benutzernamen, den mehr als ein Add-on nutzen kann. Das Passwort liegt im System-Schlüsselbund und wird keinem Add-on gezeigt.
settings-logins-none = Noch kein Zugang.
settings-logins-new = Neuer Zugang
settings-logins-edit = Bearbeiten
settings-logins-remove = Entfernen
settings-logins-name = Name
settings-logins-address = Adresse
settings-logins-user = Benutzername
settings-logins-password = Passwort
settings-logins-password-keep = leer: das gespeicherte behalten
settings-logins-save = Speichern
settings-logins-cancel = Abbrechen
settings-logins-form-new = Neuer Zugang
settings-logins-form-edit = Zugang bearbeiten
settings-logins-saved = Zugang gespeichert
settings-logins-removed = Zugang entfernt. Sein Passwort wird aus dem Schlüsselbund gelöscht, wenn die Einstellungen gespeichert sind.
settings-account-removed = Konto entfernt. Seine Notizen bleiben im Vault; seine gespeicherten Zugangsdaten werden aus dem Schlüsselbund gelöscht, wenn die Einstellungen gespeichert sind.
login-field-none = (kein Zugang)
login-field-new = Neuer Zugang
login-field-edit = Bearbeiten

# Kalender eines Add-ons (EXT-195, EXT-187)
calendar-addon-missing = Dieser Kalender braucht das Add-on { $name }, das nicht installiert ist.
calendar-addon-off = Dieser Kalender braucht das Add-on { $name }, das ausgeschaltet ist.

# ein Schlüsselbund, der nicht antwortet (CHAT-231)
chat-keyring-silent = Der System-Schlüsselbund hat nicht geantwortet. Die Anmeldung bleibt erhalten; Shale versucht es erneut.

# die Kalendereinstellungen und die Kalenderleiste (EXT-199, EXT-195, EXT-187)
calendar-caldav-not-moved = Dieser Kalender wartet auf das CalDAV-Add-on: Er zieht dorthin um, wenn Shale mit installiertem und eingeschaltetem Add-on startet.
calendar-pane-unavailable = Kalender, die jetzt nicht geladen werden können
calendar-account-button = Konto
calendar-account-hover = Server, Benutzername und Passwort dieses Kalenders sind die seines Kontos: Ändern unter Einstellungen → Add-ons
calendar-add-heading = CalDAV-Kalender hinzufügen
calendar-add-no-account = CalDAV ist ein Add-on, das mit Shale kommt. Legen Sie ein Konto dafür an und kommen Sie dann hierher zurück, um seine Kalender zu suchen.
calendar-add-account = Konto
calendar-add-account-button = CalDAV-Konto hinzufügen
calendar-add-account-hover = Öffnet Einstellungen → Add-ons mit dem Formular für ein neues Konto. Was Sie hier geändert haben, bleibt erhalten.
calendar-find-button = Kalender suchen
calendar-find-hover = Den Server fragen, welche Kalender dieses Konto hat
calendar-find-label = Suche die Kalender von { $name }…
calendar-find-running = Die Suche nach Kalendern läuft noch.
calendar-find-failed = Kalender konnten nicht gefunden werden: { $why }
calendar-find-lost = die Suche nach Kalendern wurde unerwartet beendet
calendar-find-stopped = Die Suche nach Kalendern wurde abgebrochen.
calendar-find-found =
    { $count ->
        [one] { $shown } Kalender gefunden. Haken Sie die an, die hinzukommen sollen.
       *[other] { $shown } Kalender gefunden. Haken Sie die an, die hinzukommen sollen.
    }
calendar-found-added = schon in der Liste
calendar-found-add-button = Ausgewählte Kalender hinzufügen
calendar-add-added = Hinzugefügt. Zum Speichern „Done“ drücken.
calendar-add-note = Neue CalDAV-Kalender werden alle { $minutes } Minuten abgeglichen; ändern Sie das oben pro Kalender. Beim Speichern eines Termins wird sein Kalender sofort abgeglichen.

secrets-kept-in = Passwörter werden in { $store } gespeichert.
secrets-store-macos = dem macOS-Schlüsselbund
secrets-store-windows = der Windows-Anmeldeinformationsverwaltung
secrets-store-linux = dem System-Schlüsselbund
secrets-no-keyring-linux = Kein System-Schlüsselbund gefunden (zum Nutzen secret-tool / libsecret installieren): Passwörter liegen in der Einstellungsdatei, die nur Sie lesen können.
secrets-no-keyring-macos = Der macOS-Schlüsselbund ist nicht erreichbar: Passwörter liegen in der Einstellungsdatei, die nur Sie lesen können.
secrets-no-keyring-windows = Die Windows-Anmeldeinformationsverwaltung kann nicht genutzt werden: Passwörter liegen in der Einstellungsdatei, die nur Sie lesen können.
secrets-no-keyring-other = Dieses System hat in Shale keine Schlüsselbund-Unterstützung: Passwörter liegen in der Einstellungsdatei, die nur Sie lesen können.
secrets-lock-failed = Das System wollte getippte Passwörter nicht im Speicher sperren ({ $limit }); sie könnten daher im Auslagerungsspeicher landen. Verschlüsseln Sie ihn.

event-people-added =
    { $count ->
        [one] { $shown } neue Person zum Adressbuch hinzugefügt.
       *[other] { $shown } neue Personen zum Adressbuch hinzugefügt.
    }
event-people-no-book =
    { $count ->
        [one] Es gibt kein Adressbuch für { $shown } neuen Teilnehmer: Es wurde keine Personennotiz angelegt.
       *[other] Es gibt kein Adressbuch für { $shown } neue Teilnehmer: Es wurden keine Personennotizen angelegt.
    }
event-people-failed = Die Personennotiz für { $name } konnte nicht angelegt werden: { $why }
event-attendees-no-address = Ohne E-Mail-Adresse, daher nicht in den Termin geschrieben: { $names }
event-attendees-same-address = Mit ihrer E-Mail-Adresse schon beim Termin, nicht noch einmal hinzugefügt: { $names }
event-attendees-more = und { $n } weitere

# Kontaktgruppen (PPL-039 bis PPL-046): die Wörter der Markierungen im Gruppenblock, die Karte, die Fragen beim Einfügen.
group-marker-removed = entfernt
group-marker-added = hinzugefügt
group-marker-changed = geändert
group-card-label = Gruppen
group-list-suffix = Gruppe
group-label-of = { $name } ({ $of })
group-insert-pick = Einzufügende Gruppe
group-insert-how = Die Gruppe einfügen
group-insert-link = Den Link zur Gruppe einfügen
group-insert-people = Alle Personen der Gruppe einfügen
group-insert-boxes = Alle Personen der Gruppe mit Kästchen zum Abhaken einfügen
group-insert-none = In den Adressbüchern gibt es noch keine Gruppe. Lege dort eine Notiz mit "type: group" an und trage ihre Personen unter "members" ein.
group-insert-missing = Mitglieder ohne Personennotiz, ausgelassen: { $n } ({ $names })
palette-insert-group = Gruppe einfügen…
tick-task-pick = Aufgabe abhaken
palette-more-rows =
    { $count ->
        [one] { $shown } weiterer Eintrag: tippe, um die Liste einzugrenzen
       *[other] { $shown } weitere Einträge: tippe, um die Liste einzugrenzen
    }
tick-task-done-title = Erledigt
tick-task-none = In den Notizen steht keine Aufgabe.
tick-task-ticked = „{ $task }“ in { $name } abgehakt
tick-task-unticked = Haken bei „{ $task }“ in { $name } entfernt
tick-task-undo = Rückgängig
tick-task-not = Die Aufgabe in „{ $name }“ wurde nicht geändert: die Notiz ist inzwischen anders oder ließ sich nicht schreiben.
palette-insert-menu = Einfügen-Menü öffnen
palette-link-menu = Link-Menü öffnen
palette-thesis-insert = Einfügen-Menü der Abschlussarbeit öffnen
palette-thesis-part = Teil-Menü der Abschlussarbeit öffnen
palette-thesis-captions = Menü für Bildunterschriften der Abschlussarbeit öffnen
palette-cite = Literaturverweis einfügen…
palette-reference = Querverweis einfügen…
palette-label = Dieses Element mit einem Label versehen…
palette-formula = Formel-Editor…
group-update-failed = Die Gruppenlisten in den Notizen wurden nicht aktualisiert ({ $why }). Notizen: { $notes }. Ändere die Gruppe oder die Person noch einmal oder setze die Markierungen von Hand.
group-update-more = und { $n } weitere
group-update-left = Die Gruppenlisten in diesen Notizen von „{ $vault }“ wurden nicht aktualisiert: { $notes }. Ändere die Gruppe oder die Person noch einmal oder setze die Markierungen von Hand.
group-seen-not-saved = Der Stand der Kontaktgruppen konnte nicht gespeichert werden, deshalb wurden die Gruppenlisten in den Notizen nicht aktualisiert: { $why }
group-leave-still-updating = Die Gruppenlisten in den Notizen werden noch aktualisiert, der Vault wird deshalb nicht verlassen. Versuche es noch einmal, wenn das fertig ist
vault-leave-moving = Warten, bis die Dateien verschoben sind…
dialog-text-leave = Der Dialog „{ $dialog }“ ist mit Text darin offen, der Vault wird deshalb nicht verlassen. Schließe den Dialog zuerst ab oder brich ihn ab
dialog-text-load = Der Vault wurde gelesen, aber der Dialog „{ $dialog }“ ist mit Text darin offen. Der Vault wird geöffnet, wenn du den Dialog abgeschlossen oder abgebrochen hast
dialog-text-kept = Der Text des Dialogs „{ $dialog }“ wurde im Wiederherstellungsordner beiseitegelegt: { $path }
dialog-text-lost = Der Text des Dialogs „{ $dialog }“ konnte nicht beiseitegelegt werden: { $why }
dialog-text-unwritten = Der Dialog „{ $dialog }“ wurde mit dem geschlossen, was darin eingegeben war. Das wird nicht aufbewahrt
dialog-text-busy = Der Dialog „{ $dialog }“ ist mit Text darin offen, deshalb wurde kein anderer Dialog geöffnet. Schließe ihn zuerst ab oder brich ihn ab
dialog-text-import = Der Dialog „{ $dialog }“ ist mit Text darin offen, deshalb wurde nichts importiert. Schließe ihn zuerst ab oder brich ihn ab und lege die Dateien dann noch einmal ab
dialog-text-paste = Der Dialog „{ $dialog }“ ist mit Text darin offen, deshalb wurde nichts eingefügt. Schließe ihn zuerst ab oder brich ihn ab und füge dann noch einmal ein
dialog-text-capture = Der Dialog „{ $dialog }“ ist mit Text darin offen, deshalb wurde die Erfassung nicht gestartet. Schließe ihn zuerst ab oder brich ihn ab
group-update-note-failed = Die Gruppenliste in „{ $name }“ konnte nicht aktualisiert werden: { $why }

# Ein PDF in einer Notiz: Seiten, die die Grenzen eines Dokuments auslassen (PDF-048, #1277).
pdf-rest-not-shown-memory =
    { $count ->
        [one] { $shown } weitere Seite wird nicht angezeigt: Dieses PDF hat sein Speicherlimit erreicht. Öffne das PDF, um sie zu sehen.
       *[other] { $shown } weitere Seiten werden nicht angezeigt: Dieses PDF hat sein Speicherlimit erreicht. Öffne das PDF, um sie zu sehen.
    }
pdf-rest-not-shown-time =
    { $count ->
        [one] { $shown } weitere Seite wird nicht angezeigt: Das Zeichnen dieses PDFs hat zu lange gedauert. Öffne das PDF, um sie zu sehen.
       *[other] { $shown } weitere Seiten werden nicht angezeigt: Das Zeichnen dieses PDFs hat zu lange gedauert. Öffne das PDF, um sie zu sehen.
    }

# Die Frage vor dem ersten Verschieben der Quellordner in den Addons-Ordner (ADDON-041, #1389).
addons-move-title = Quellordner in den Addons-Ordner verschieben?
addons-move-folder = Der Ordner: { $path }
addons-move-interrupted = Ein Verschieben der Quellordner in diesem Ordner wurde unterbrochen: Sein Protokoll liegt hier. Shale hat davon bisher nichts gelesen, repariert oder entfernt. Beim Verschieben wird es wieder aufgenommen und beendet.
addons-move-top-folder = der oberste Ordner des Tresors
addons-move-group = { $notes } und { $files } werden von { $from } nach { $to } verschoben
addons-move-notes =
    { $count ->
        [one] { $shown } Notiz
       *[other] { $shown } Notizen
    }
addons-move-files =
    { $count ->
        [one] { $shown } Datei
       *[other] { $shown } Dateien
    }
addons-move-left-files =
    { $count ->
        [one] { $shown } Datei, die ein früheres Verschieben nicht verschieben konnte, wird zuerst noch einmal versucht.
       *[other] { $shown } Dateien, die ein früheres Verschieben nicht verschieben konnte, werden zuerst noch einmal versucht.
    }
addons-move-rewrite =
    { $count ->
        [one] Die Links in { $shown } Notiz werden umgeschrieben, damit sie dem Verschobenen folgen.
       *[other] Die Links in { $shown } Notizen werden umgeschrieben, damit sie dem Verschobenen folgen.
    }
addons-move-open-links =
    { $count ->
        [one] { $shown } Notiz hat Links, die ein früheres Verschieben nicht umschreiben konnte; sie werden noch einmal versucht.
       *[other] { $shown } Notizen haben Links, die ein früheres Verschieben nicht umschreiben konnte; sie werden noch einmal versucht.
    }
addons-move-open-title =
    { $count ->
        [one] Die Links in { $shown } Notiz konnten nach dem Verschieben nicht umgeschrieben werden. Sie werden bei jedem Start und mit „Jetzt verschieben“ noch einmal versucht; nichts anderes wartet darauf:
       *[other] Die Links in { $shown } Notizen konnten nach dem Verschieben nicht umgeschrieben werden. Sie werden bei jedem Start und mit „Jetzt verschieben“ noch einmal versucht; nichts anderes wartet darauf:
    }
addons-move-open-item = { $note }: { $why }
addons-move-open-more =
    { $count ->
        [one] und { $shown } weitere Notiz
       *[other] und { $shown } weitere Notizen
    }
addons-move-count-failed = Was verschoben würde, konnte nicht gezählt werden: { $why }
addons-move-hint = In diesem Ordner wurde nichts geändert. Das Verschieben ist ein Eintrag im Verlauf und lässt sich abbrechen; was übrig bleibt, wird beim nächsten Mal verschoben. Bis du antwortest, wird nichts in die Quellordner geschrieben und die Add-ons warten. Mit „Jetzt nicht“ fragt Shale beim nächsten Start wieder.
addons-move-yes = Verschieben
addons-move-yes-hover = Shale merkt sich deine Antwort für diesen Ordner auf diesem Computer und verschiebt dann die Notizen und ihre Dateien.
addons-move-not-now = Jetzt nicht
addons-move-not-now-hover = Nichts ändert sich. Du kannst weiterhin „Jetzt verschieben“ unter Einstellungen → Tresor benutzen.

# die Forge-Ansichten: Tickets, Pull Requests, Commits und CI-Läufe von GitHub-, Gitea-, Forgejo- und GitLab-Konten (FRG-130 bis FRG-139)
forge-title = Forges
forge-kind-issues = Tickets
forge-kind-pulls = Pull Requests
forge-kind-commits = Commits
forge-branch-label = Branch
forge-branch-default = Standardbranch
forge-branch-more = Weitere Branches laden
forge-kind-runs = Actions
forge-state-open = offen
forge-state-closed = geschlossen
forge-state-merged = gemergt
forge-state-draft = Entwurf
forge-state-unknown = unbekannt
forge-ci-passed = bestanden
forge-ci-failed = fehlgeschlagen
forge-ci-pending = wartet
forge-ci-running = läuft
forge-ci-cancelled = abgebrochen
forge-ci-skipped = übersprungen
forge-ci-unknown = unbekannt
forge-ci-overall = CI
forge-ci = CI
forge-ci-failed-marker = CI ist bei einem Favoriten-Repository fehlgeschlagen
forge-ci-loading = lädt…
forge-ci-not-known = der Stand ist nicht bekannt
forge-ci-hover-unknown = Der CI-Stand ist noch nicht geladen
forge-ci-hover-none = keine Prüfungen
forge-ago-now = gerade eben
forge-ago-seconds =
    { $count ->
        [one] vor { $shown } Sekunde
       *[other] vor { $shown } Sekunden
    }
forge-ago-minutes =
    { $count ->
        [one] vor { $shown } Minute
       *[other] vor { $shown } Minuten
    }
forge-ago-hours =
    { $count ->
        [one] vor { $shown } Stunde
       *[other] vor { $shown } Stunden
    }
forge-ago-days =
    { $count ->
        [one] vor { $shown } Tag
       *[other] vor { $shown } Tagen
    }
forge-comments =
    { $count ->
        [one] { $shown } Kommentar
       *[other] { $shown } Kommentare
    }
forge-comments-title =
    { $count ->
        [one] { $shown } Kommentar
       *[other] { $shown } Kommentare
    }
forge-chip-open = Offen
forge-chip-closed = Geschlossen
forge-chip-all = Alle
forge-chip-mine = Meine
forge-chip-assigned = Mir zugewiesen
forge-chip-review = Review angefragt
forge-chip-label = Label
forge-label-join-or = Eines davon
forge-label-join-and = Alle davon
forge-label-word-or = oder
forge-label-word-and = und
forge-no-labels = Keine Labels auf den geladenen Seiten
forge-filter-hint = Filtern, Enter fragt den Server
forge-filter-hint-branch = Filtern, Enter fragt nach einem Branch
forge-run-line = { $event } auf { $branch }{ $duration } · { $age }
forge-nothing-here = Hier ist nichts.
forge-page-empty = Auf dieser Seite nichts. Die nächste kann mehr haben.
forge-no-match = Nichts passt.
forge-loading = Lädt…
forge-retry = Noch einmal versuchen
forge-failed = Der Forge hat nicht geantwortet: { $why }
forge-too-big = Die Antwort des Forge ist zu groß, um in Shale angezeigt zu werden.
forge-not-running = Das Forge-Add-on läuft nicht. Gezeigt wird, was geladen war.
forge-footer-approx = { $shown } angezeigt. Die Anzahl ist ungenau, weil Shale die Ergebnisse zusammenführt oder filtert
forge-footer-count = { $shown } von { $total }
forge-footer-shown = { $shown } angezeigt
forge-updated = aktualisiert { $age }
forge-stale = veraltet, wird aktualisiert
forge-refresh = Aktualisieren
forge-shortened = Der Text ist länger und wurde gekürzt. Öffne ihn im Browser, um den Rest zu lesen.
forge-no-account = Noch kein Forge-Konto. Füge eines unter Einstellungen → Add-ons → Forges hinzu.
forge-add-account = Seite des Add-ons öffnen
forge-choose = Wähle eine Liste im Baum.
forge-tree-favourites = Favoriten
forge-tree-more = Weitere Repositorys…
forge-tree-failed = Nicht gelesen: { $why }
forge-favourite-gone = { $repo } (nicht gefunden)
forge-favourite-add = { $repo } zu den Favoriten hinzufügen
forge-favourite-remove = { $repo } aus den Favoriten entfernen
forge-favourite-not-changed = Der Favorit { $repo } wurde nicht geändert: { $why }
forge-favourite-read-only = die Einstellungsdatei dieses Computers kann nicht geschrieben werden
forge-search-hint = Repository nach Namen finden
forge-search-all = Issues durchsuchen…
forge-search-all-hover = Die Issues und Pull-Requests der Forges nach diesen Wörtern durchsuchen
forge-search-partial = Durchsucht werden nur die bisher gelesenen Repositorys. Öffne ein Konto oder wähle „Weitere Repositorys“, um mehr zu lesen.
forge-back-tree = Zurück zum Baum
forge-back = Zurück zur Liste
forge-close = Detail schließen
forge-opened-by = eröffnet von { $author } { $age }
forge-assigned = Zugewiesen an { $names }
forge-milestone = Meilenstein { $name }
forge-branch = Branch { $name }
forge-commit-files =
    { $count ->
        [one] { $shown } Datei
       *[other] { $shown } Dateien
    }
forge-open-browser = Im Browser öffnen
forge-copy-link = Link kopieren
forge-copy-md-link = Als Markdown-Link kopieren
forge-follow = Folgen
forge-follow-hover = Legt nach deinem Klick eine Notiz zu diesem Eintrag in deinem Tresor an. Die Notiz wird aktuell gehalten, solange ihr Repository zu den Favoriten des Kontos gehört; der Teil unter „My notes“ gehört dir.
forge-follow-hover-unlisted = Legt nach deinem Klick eine Notiz zu diesem Eintrag in deinem Tresor an. Das Repository gehört nicht zu den Favoriten des Kontos, die Notiz wird also nicht aktuell gehalten.
forge-follow-no-vault = Öffne einen Tresor, um eine Notiz zu diesem Eintrag anzulegen.
forge-following = Notiz wird angelegt…
forge-following-hover = Die Notiz wird gerade angelegt.
forge-follow-handed = Notiz unterwegs
forge-follow-handed-hover = Shale hat die Notiz übernommen und schreibt sie, sobald der Ordner erlaubt ist. Danach öffnet dieser Knopf sie.
forge-open-note = Notiz öffnen
forge-open-note-hover = Öffnet die Notiz zu diesem Eintrag in deinem Tresor.
forge-follow-done = Die Notiz zu { $name } ist auf dem Weg in deinen Tresor.
forge-follow-failed = Die Notiz wurde nicht angelegt: { $why } Auf dem Forge wurde nichts geschrieben.
forge-follow-other-vault = ein anderer Tresor wurde geöffnet, bevor der Forge geantwortet hat. Drücke in dem Tresor, der die Notiz bekommen soll, noch einmal auf „Folgen“.
forge-more-comments = Weitere Kommentare
forge-log-show = Log zeigen
forge-log-show-hover = Fragt den Forge nach den letzten Zeilen des Logs dieses Jobs. Vor deinem Klick wird nichts gefragt.
forge-log-hide = Log verbergen
forge-log-loading = Log wird geladen…
forge-log-title = Log von { $name }
forge-log-failed = Das Log konnte nicht gezeigt werden: { $why }
forge-log-empty = Das Log ist leer.
forge-log-cut = Gezeigt wird nur das Ende des Logs.
forge-log-memory = Ein Log kann ein Geheimnis enthalten, das der Job ausgegeben hat. Shale hält es nur im Arbeitsspeicher und vergisst es, sobald du es verbirgst oder etwas anderes ansiehst.
forge-addon-missing = Die Forge-Ansichten brauchen das Add-on { $name }, das nicht installiert ist.
forge-addon-off = Die Forge-Ansichten brauchen das Add-on { $name }, das ausgeschaltet ist.
forge-cmd-open-issue = Forge: Issue öffnen…
forge-cmd-open-repo = Forge: Repository öffnen…
forge-cmd-refresh = Forge: aktualisieren
forge-cmd-pick-repo = Repository wählen
forge-cmd-issue-number = Nummer des Issues
forge-cmd-bad-number = Die Nummer eines Issues besteht aus Ziffern, etwa 12 oder #12.
forge-cmd-no-repos = Noch kein Repository ist ein Favorit. Öffne die Forges-Ansicht und klicke auf den Stern eines Repositorys.
forge-cmd-no-list = Öffne zuerst eine Liste eines Forges in diesem Tab.
forge-link-host = Öffnet { $host }
forge-link-clash = Das Präfix „{ $prefix }“ für [[ benutzt schon ein anderes Add-on. Wähle ein anderes in den Einstellungen des Add-ons Forges unter „Prefix after [[“.
forge-link-invalid = „{ $prefix }“ kann kein Präfix für [[ sein: nimm ein bis acht Buchstaben oder Ziffern. Ändere es in den Einstellungen des Add-ons Forges unter „Prefix after [[“.
forge-link-header = Forges
forge-link-empty = Von den Forges ist noch nichts indiziert. Nenne in den Einstellungen des Kontos deine Favoriten-Repositories und lass das Add-on einmal synchronisieren.
forge-link-nomatch = Zu diesem Text gibt es kein Issue, keinen Pull Request, keinen Commit und kein Repository.
forge-card-labels = Labels: { $labels }
forge-card-updated = Geändert { $ago }
forge-card-author = von { $author }
forge-card-ci = CI: { $state }
link-chip-hint = Klick öffnet es in Shale · Strg+Klick (Cmd auf dem Mac) öffnet es im Browser
link-chip-hint-editor = Klick öffnet es in Shale · Umschalt+Klick öffnet es im Browser · Strg+Klick bearbeitet
link-chip-hint-editor-ctrl = Strg+Klick öffnet es in Shale · Strg+Umschalt+Klick öffnet es im Browser
link-at-changed = Der Text an dieser Stelle hat sich geändert. Es wurde kein Link geschrieben.
link-cmd-insert = Link aus { $name } einfügen
link-prefix-keys = ↑↓ oder Strg+J/K zum Bewegen · Eingabe oder Klick zum Wählen · Esc zum Schließen
link-download-button = Herunterladen
link-download-button-for = { $name } herunterladen
link-download-switch = Link oder Herunterladen
link-download-size = Größe: { $size }
link-download-location = Standort: { $location }
link-download-next-size = Nächste Größe
link-download-toggle-location = Standort behalten oder entfernen
link-download-original = Originalgröße
link-download-pixels = { $side } px
link-download-up-to = höchstens { $side } px
link-download-with-location = mit Standort
link-download-without-location = ohne Standort
link-download-kept = Standort behalten
link-download-removed = Standort entfernt
link-download-none = kein Standort gefunden
link-download-unknown = Standort unbekannt
link-refusal-unknown = Shale kennt diese Art von Bild nicht: Wähle das Original mit Standort oder eine kleinere Größe ohne Standort.
link-refusal-cannot-open = Shale kann ein Bild im Format { $format } so nicht neu erzeugen: Wähle das Original mit Standort oder eine kleinere Größe ohne Standort.
link-refusal-animated = Shale kann ein animiertes Bild nicht neu erzeugen: Wähle das Original mit Standort oder eine kleinere Größe ohne Standort.
link-refusal-too-large = Das Bild ist zu groß, um es neu zu erzeugen: Wähle das Original mit Standort oder eine kleinere Größe ohne Standort.
link-refusal-broken = Shale kann dieses Bild nicht sicher lesen: Wähle das Original mit Standort oder eine kleinere Größe ohne Standort.
link-refusal-cannot-keep = Shale kann den Standort dieses Bildes nicht lesen: Wähle das Original mit Standort oder entferne den Standort.
link-refusal-server-picture = Aus dem Bild, das der Server erzeugt hat, kann nur eine kleinere Größe ohne Standort gespeichert werden.
link-refusal-not-certain = Shale konnte nicht sicherstellen, dass das neue Bild stimmt. Es wurde nichts gespeichert.
link-cmd-download = { $label } einfügen (in den Vault herunterladen)
link-download-cancelled = der Download wurde abgebrochen.
link-download-timeout = das Add-on hat nicht rechtzeitig geantwortet.
link-download-not-fetched = das Add-on konnte die Datei nicht holen.
link-download-forbidden = der Schlüssel darf das Original nicht lesen. Wähle eine kleinere Größe ohne Standort.
link-download-bad-answer = die Antwort des Add-ons konnte nicht gelesen werden.
link-download-arrived-incomplete = der Download kam unvollständig an, versuche es noch einmal.
link-download-size-unknown = Größe unbekannt
link-download-saved = { $file } gespeichert: { $pixels }, { $location }.
link-download-reused = { $file } ist schon im Vault: { $pixels }, { $location }.
link-download-server-cannot-open = Das ist das Bild des Servers, weil Shale das Original nicht neu erzeugen kann.
link-download-server-forbidden = Das ist das Bild des Servers, weil der Schlüssel das Original nicht lesen darf.
link-download-failed = Nicht heruntergeladen, die Notiz behält den Weblink: { $why }
link-download-not-linked = Die Notiz behält ihren Text: Der geschriebene Weblink steht dort nicht mehr genau einmal.
link-download-in-copy = Die Notiz wurde von einem anderen Programm geändert: Die Einbettung steht in ihrer Kopie, nicht in der Notiz.
link-download-incomplete = Das Bild ist möglicherweise unvollständig.
link-download-running = Ein Bild wird heruntergeladen…
link-download-already = Diese Datei wird schon heruntergeladen.
link-download-no-account = Nicht heruntergeladen: Das Konto des Add-ons gibt es nicht mehr.
link-download-demo = Dies ist ein erfundenes Konto: Nichts kann heruntergeladen werden.
link-consent-title = Dateien von { $name } in diesem Vault speichern?
link-consent-text = Eine Datei, die du von { $name } ({ $host }) zum Herunterladen wählst, wird im Medienordner dieses Vaults ({ $folder }) gespeichert, und ihr Weblink in der Notiz wird zur Datei.
link-consent-hint = Du wirst auf diesem Computer einmal für diesen Vault gefragt. Ein Link ohne Download braucht keine Erlaubnis.
link-consent-allow = Erlauben
link-consent-no = Nein
link-consent-not-kept = Die Antwort konnte nicht gespeichert werden: { $why }
link-search-searching = Suche läuft …
link-search-none = Nichts gefunden
link-search-failed = Die Suche ist fehlgeschlagen
link-search-short = Zum Suchen mindestens { $count } Zeichen eingeben
link-search-clash = Das Präfix „{ $prefix }“ für [[ ist schon vergeben. Wähle ein anderes in den Einstellungen des Add-ons „{ $name }“.
link-pages-more = Weitere Treffer
link-pages-loading = Lädt weitere
link-pages-all = Das sind alle Treffer.
link-pages-capped = Der Server liefert keine weiteren Treffer.
link-pages-full = Es gibt noch mehr, aber diese Liste fasst nicht mehr Zeilen.
link-pages-failed = Weitere laden fehlgeschlagen. Scrolle, um es erneut zu versuchen.
link-card-asking = { $name } wird gefragt …
link-card-gone = Das wurde gelöscht, oder dieser Schlüssel darf es nicht sehen.
link-card-forbidden = Dieser Schlüssel darf das nicht lesen.
link-card-refused-key = { $name } hat den Schlüssel abgelehnt. Prüfe ihn unter Einstellungen → Add-ons → { $name }.
link-card-offline = Der Server ist nicht erreichbar.
link-card-unknown = { $name } hat für diese Adresse keine Karte.
link-card-failed = { $name } hat nicht geantwortet. Sieh unter Einstellungen → Add-ons nach.
link-card-refused = Die Antwort von { $name } nimmt Shale nicht an.
link-card-off = { $name } ist ausgeschaltet. Schalte es unter Einstellungen → Add-ons ein.
link-card-as-of = Stand { $time }
link-card-tags = Schlagwörter: { $tags }
link-card-changed = Geändert { $date }
forge-link-refused = Shale öffnet diese Adresse nicht: { $address }
forge-picture-click = Klicken, um das Bild von { $host } zu laden
forge-picture-click-alt = Klicken, um das Bild „{ $alt }“ von { $host } zu laden
forge-picture-loading = Das Bild von { $host } wird geladen…
forge-picture-broken = Dieses Bild kann nicht angezeigt werden (nicht unterstützt oder beschädigt).
forge-drafts-in-vault = Der Ordner für ungesendete Texte läge im geöffneten Tresor. Dort wird nichts gespeichert, und das Senden ist aus. Öffne einen anderen Tresor oder verschiebe Shales Datenordner.
forge-drafts-nopath = Dieser Computer hat keinen Ordner für Shales eigene Daten. Ungesendete Texte können nicht aufbewahrt werden, und das Senden ist aus.
forge-drafts-readonly = Die Datei der ungesendeten Texte stammt von einem neueren Shale oder ist nicht lesbar. Sie bleibt, wie sie ist. Dieser Text kann nicht gespeichert werden, und das Senden ist aus.
forge-drafts-write = Der ungesendete Text konnte nicht gespeichert werden: { $why }
forge-drafts-full = Die Datei der ungesendeten Texte ist voll ({ $count } von höchstens { $limit }, oder zu groß). Sende oder verwirf zuerst einen Entwurf. Dieser Text ist nicht gespeichert.
forge-no-write = Dieses Konto darf nicht schreiben. Schalte zuerst „Darf schreiben“ in seinen Einstellungen ein.
forge-not-sent = Nicht gesendet: { $why }
forge-sent = Gesendet.
forge-sent-draft-left = Gesendet. Die gespeicherte Kopie des Textes konnte nicht entfernt werden: { $why }
forge-refused = Die Forge hat es nicht angenommen, und nichts wurde geändert: { $why }
forge-draft-not-saved = Dieser Text ist noch nicht gespeichert: { $why }
forge-unsure-restart = Shale wurde beendet, während dies gesendet wurde.
forge-compose-empty = Schreibe zuerst etwas.
forge-compose-too-long = Das ist länger, als die Forge annimmt.
forge-compose-need-title = Ein Issue braucht einen Titel.
forge-compose-need-pull = Ein Pull Request braucht einen Titel, einen Quell- und einen Zielbranch.
forge-remove-drafts =
    { $count ->
        [one] Dieses Konto hat { $shown } ungesendeten Text, der mit ihm entfernt wird. Drücke noch einmal „Entfernen“, um das Konto zu entfernen.
       *[other] Dieses Konto hat { $shown } ungesendete Texte, die mit ihm entfernt werden. Drücke noch einmal „Entfernen“, um das Konto zu entfernen.
    }
forge-gate-unknown = Shale kennt dieses Konto nicht.
forge-gate-off = Dieses Konto darf nicht schreiben.
forge-gate-invalid = Das kann nicht gesendet werden: { $why }
forge-compose-comment = Kommentar schreiben
forge-act-comment = Kommentar zu { $target }
forge-act-issue = Neues Issue in { $repo }
forge-act-pull = Neuer Pull Request in { $repo }: { $head } nach { $base }
forge-confirm-close = { $target } schließen?
forge-confirm-reopen = { $target } wieder öffnen?
forge-confirm-labels = Labels von { $target } ändern? Dazu: { $added }. Weg: { $removed }. Ergebnis: { $labels }.
forge-labels-none = keine Labels
forge-confirm-react = Mit { $emoji } auf { $target } reagieren?
forge-confirm-unreact = { $emoji } von { $target } zurücknehmen?
forge-confirm-react-comment = Mit { $emoji } auf einen Kommentar von { $target } reagieren?
forge-confirm-unreact-comment = { $emoji } von einem Kommentar von { $target } zurücknehmen?
forge-close-item = Schließen
forge-reopen-item = Wieder öffnen
forge-edit-labels = Labels…
forge-new-issue = Neues Issue
forge-new-pull = Neuer Pull Request
forge-dismiss = OK
forge-sending = Wird gesendet…
forge-created-item = #{ $id } { $title } angelegt
forge-created-comment = Kommentar von { $author } gesendet.
forge-created-reaction = Reaktion gesendet.
forge-compose-title = Titel
forge-compose-head = Quellbranch
forge-compose-base = Zielbranch
forge-compose-draft = Pull Request als Entwurf
forge-compose-body = In Markdown schreiben
forge-compose-labels = Labels, durch Kommas getrennt
forge-review = Prüfen
forge-cancel = Abbrechen
forge-preview = Vorschau
forge-discard = Text verwerfen
forge-preview-title = Das wird gesendet
forge-preview-as = Als { $account } auf { $host }
forge-preview-labels = Labels: { $labels }
forge-preview-draft = Als Entwurf
forge-preview-exact = Der genaue Text
forge-secret-warning = Das sieht aus wie ein Passwort oder ein Token ({ $start }). Sende es nur, wenn du es wirklich willst.
forge-send = Senden
forge-send-anyway = Trotzdem senden
forge-close-preview = Vorschau schließen
forge-confirm-do = Bestätigen
forge-unsure = Es ist nicht bekannt, ob das auf der Forge angekommen ist: { $why }
forge-unsure-explain = Nichts wird von selbst noch einmal gesendet, und der Text bleibt hier. Du kannst auf der Forge nachsehen.
forge-checking = Sehe auf der Forge nach…
forge-check = Auf der Forge nachsehen
forge-found = Es ist da:
forge-clear-found = Es ist da, Entwurf löschen
forge-send-again = Noch einmal senden
forge-not-found = Auf der Forge nicht gefunden. Du kannst es über die Vorschau noch einmal senden.
forge-check-failed = Die Prüfung hat nicht geklappt, es ist also weiter nicht bekannt: { $why }
forge-labels-too-many = Dieses Element hat mehr Labels, als eine Änderung tragen kann. Seine Labels lassen sich hier nicht bearbeiten. Nimm die Forge selbst.
forge-labels-nothing = Nichts wird hinzugefügt und nichts weggenommen.
forge-labels-changed = Die Labels dieses Elements haben sich inzwischen geändert. Prüfe die neue Zeile und bestätige noch einmal; nichts wurde gesendet.
forge-draft-unreadable = Der gespeicherte Text dieses Feldes ist nicht lesbar. Darum wird nichts darüber geschrieben und nichts gesendet: { $why }
forge-try-again = Noch einmal versuchen
forge-compose-label-name = Ein Label hinzufügen
forge-add-label = Hinzufügen
forge-compose-too-many-labels = Ein Issue kann weniger Labels tragen, oder einige Namen sind zu lang. Nichts wird abgeschnitten: nimm einige weg.
forge-source-replaced = Die Verbindung zum Forge-Add-on wurde ersetzt, während dies unterwegs war.
forge-no-source = Das Forge-Add-on ist nicht verbunden, darum wurde nichts gesendet.
forge-favourite-not-listed = Dieses Forge-Add-on kann das Repository nur auf der ersten Seite der Liste zeigen. Aktualisiere das Add-on.
forge-drafts-not-counted = Die ungesendeten Texte dieses Kontos konnten nicht gezählt werden ({ $file }: { $why }). Wenn du das Konto trotzdem entfernst, bleiben sie womöglich in dieser Datei. Drücke noch einmal „Entfernen“, um es zu entfernen.
forge-drafts-not-removed = Die ungesendeten Texte des entfernten Kontos konnten nicht aus { $file } entfernt werden: { $why } Sie bleiben dort, und Shale versucht es noch einmal.
forge-drafts-unreadable = Die Datei der ungesendeten Texte ist nicht lesbar. Sie bleibt, wie sie ist.

# Die Einstellungsdatei (config.toml), von einem anderen Programm geändert (CFG-095, #1534).
settings-file-won = Die Einstellungsdatei wurde von einem anderen Programm gleichzeitig mit diesen Einstellungen geändert: { $names }. Der Wert aus der Datei gilt.
settings-file-kept = Eine andere Fassung der Einstellungsdatei ist als { $path } gesichert.
settings-file-tab-changed = Die Datei wurde von einem anderen Programm geändert. Speichern ersetzt ihren Text; diese Fassung wird vorher als Kopie neben der Datei gesichert.

# Das Fenster nach einem Absturz und was der nächste Start sagt (#1451).
crash-title = Shale ist abgestürzt
crash-intro = Shale musste wegen eines Fehlers im Programm anhalten.
crash-when = Zeit: { $time }
crash-open-view = Das war geöffnet: { $view }
crash-place = Stelle im Programm: { $place }
crash-version = Shale { $version } (Build { $build })
crash-report-at = Der Bericht ist hier gespeichert: { $path }
crash-missing = Text, den du in den letzten Sekunden getippt hast, kann fehlen. Shale speichert eine Notiz wenige Sekunden nach der letzten Eingabe, spätestens 5 Sekunden nach der ersten Änderung, die noch nicht gespeichert ist.
crash-message-title = Die Meldung des Programms (sie kann Text aus deinen Notizen enthalten)
crash-message-cut = Die Meldung wurde nach 2.000 Zeichen abgeschnitten.
crash-unreadable = Der Bericht konnte nicht gelesen werden: { $why }
crash-repeat = Shale ist kurz nach dem Start noch einmal abgestürzt. Die Notiz oder der Tab, die von selbst aufgehen, können die Ursache sein.
crash-copy-message = Auch die Meldung des Programms kopieren, sie kann Text aus deinen Notizen enthalten
crash-start-again = Neu starten
crash-start-without-tabs = Ohne die offenen Tabs starten
crash-copy = Bericht kopieren
crash-open-folder = Ordner öffnen
crash-close = Schließen
crash-copied = Der Bericht ist kopiert.
crash-restart-failed = Shale konnte nicht neu gestartet werden: { $why }
crash-folder-failed = Der Ordner konnte nicht geöffnet werden: { $why }
crash-desk-title = Shale ist abgestürzt
crash-desk-body = Shale musste wegen eines Fehlers im Programm anhalten, und das Fenster mit dem Grund konnte nicht aufgehen. Der Bericht ist hier gespeichert: { $path }
crash-notice = Shale ist beim letzten Mal abgestürzt, und das Fenster mit dem Grund konnte nicht aufgehen. Der Bericht ist gespeichert.
crash-notice-open = Ordner öffnen
crash-notice-dismiss = Schließen
crash-tabs-skipped = Shale ist ohne die offenen Tabs gestartet. Die alte Liste der Tabs ist hier gespeichert: { $path }
crash-tabs-kept = Die alte Liste der Tabs konnte nicht gespeichert werden, darum wurden die Tabs wie bisher geöffnet: { $why }
crash-waiting-for-old = Warte, bis das alte Shale beendet ist…
crash-old-running = Das alte Shale ist nicht beendet. Es ist abgestürzt, hält deine Notizen aber noch fest, darum startet kein zweites Shale: zwei davon auf einem Vault könnten ihn beschädigen. Beende das alte im Task-Manager oder im Systemmonitor oder starte den Computer neu, dann versuche es noch einmal.
crash-old-running-pid = Das alte Shale ist der Prozess { $pid }.
crash-try-again = Noch einmal versuchen
crash-quit = Beenden
crash-unclean = Shale wurde beim letzten Mal nicht ordentlich beendet. Ein Grund ist nicht bekannt: Das System kann es beendet haben, zum Beispiel weil der Speicher voll war.
crash-old-running-maybe = Ein Shale hält deine Notizen noch fest, vielleicht das abgestürzte, das nicht beendet ist. Darum startet kein zweites Shale: zwei davon auf einem Vault könnten ihn beschädigen. Beende das alte im Task-Manager oder im Systemmonitor oder starte den Computer neu, dann versuche es noch einmal.
update-old-running = Das alte Shale ist nach dem Update nicht beendet. Es hält deine Notizen noch fest, darum startet kein zweites Shale: zwei davon auf einem Vault könnten ihn beschädigen. Beende das alte im Task-Manager oder im Systemmonitor oder starte den Computer neu, dann versuche es noch einmal.
update-old-running-maybe = Ein Shale hält deine Notizen noch fest, vielleicht das alte, das nach dem Update nicht beendet ist. Darum startet kein zweites Shale: zwei davon auf einem Vault könnten ihn beschädigen. Beende das alte im Task-Manager oder im Systemmonitor oder starte den Computer neu, dann versuche es noch einmal.
crash-exec-failed = Das alte Shale ist beendet, aber Shale konnte sich nicht selbst neu starten: { $why }. Bitte starte Shale von Hand.

# Ein Schließen, bei dem Text verloren ginge, wird angehalten und erfragt (DATA-037)
vault-gone = Der Vault-Ordner „{ $folder }“ ist nicht mehr da
vault-gone-notice = Der Vault-Ordner „{ $folder }“ ist nicht mehr da. Shale schreibt dort nichts. Nicht gespeicherte Texte bleiben offen und werden gespeichert, sobald der Ordner wieder da ist.
vault-gone-dismiss = Ausblenden
vault-replaced = Der Ordner „{ $folder }“ wurde ersetzt oder neu verbunden, und Shale kann nicht erkennen, ob es der geöffnete Vault ist
vault-replaced-notice = Der Ordner „{ $folder }“ wurde ersetzt oder neu verbunden, und Shale kann nicht erkennen, ob es der geöffnete Vault ist. Shale schreibt dort nichts. Nicht gespeicherte Texte bleiben offen.
vault-empty-notice = Der Vault-Ordner „{ $folder }“ ist jetzt leer: es ist nicht der Ordner, den du geöffnet hast. Shale schreibt dort nichts. Nicht gespeicherte Texte bleiben offen.
vault-reopen = Diesen Ordner neu öffnen
vault-reopen-ask = Shale kann nicht erkennen, ob das der geöffnete Vault ist. Nicht gespeicherte Notizen würden dorthin geschrieben. Als Vault verwenden?
vault-reopen-ask-empty = Dieser Ordner ist leer. Nicht gespeicherte Notizen würden dorthin geschrieben. Als Vault verwenden?
vault-reopen-yes = Diesen Ordner verwenden
vault-reopen-cancel = Abbrechen
vault-missing = Der Ordner „{ $folder }“ ist nicht da. Einen neuen Vault legt „Leeren Vault anlegen“ auf der Startseite an.
vault-load-unsaved = Der Vault wurde gelesen, aber „{ $file }“ hat Änderungen, die noch nicht gespeichert werden konnten. Der Vault wird geöffnet, wenn sie gespeichert sind
close-hold-title = Ein Text konnte nicht gespeichert werden
close-hold-body = Shale konnte diese Texte nicht speichern und auch nicht im Wiederherstellungsordner ablegen. Wenn es jetzt schließt, gehen sie verloren.
close-hold-try = Noch einmal versuchen
close-hold-copy = Kopie woanders speichern…
close-hold-without = Ohne sie schließen
close-hold-cancel = Abbrechen
close-hold-confirm-title = Schließen und diesen Text verlieren?
close-hold-lost = Diese Texte gehen verloren:
close-hold-back = Zurück
close-hold-pick-title = Ordner für die Kopie wählen
close-hold-pick-button = Hier speichern
close-hold-folder-taken = kein freier Name für den Ordner der Kopie
move-job-title = Dateien werden verschoben
move-job-body = „{$from}“ wird nach „{$to}“ verschoben.
move-job-waiting = Warten, bis die Synchronisation mit den Dateien fertig ist. Noch ist nichts geändert.
move-job-working = Die Dateien werden verschoben und die Links angepasst…
move-job-meanwhile = In den offenen Notizen und Textdateien kannst du weiterschreiben. Alles andere wartet, bis das fertig ist.
move-job-view-waits = Diese Ansicht ist wieder da, wenn das Verschieben fertig ist.
move-job-refused = Nicht, während Dateien verschoben werden. Versuch es danach noch einmal
move-job-copy-failed = Die Sicherheitskopie von „{$name}“ konnte nicht geschrieben werden: {$why}
move-job-copying = Nichts wurde verschoben: Es werden noch Dateien in den Tresor kopiert. Versuche es noch einmal, wenn das fertig ist
move-job-busy = „{$name}“ wird gerade verschoben. Versuche es noch einmal, wenn das fertig ist
move-job-gone = „{$name}“ ist nicht mehr da, deshalb wurde nichts verschoben
move-job-unsaved = „{$name}“ hat Änderungen, die nicht gespeichert werden konnten, deshalb wurde nichts verschoben
move-job-cancelled = Das Verschieben wurde abgebrochen. Es wurde nichts geändert
move-job-failed = „{$name}“ konnte nicht verschoben werden: {$why}
move-job-held = {$files} ist in einem anderen Programm geöffnet. Dort schließen und noch einmal verschieben.
move-job-maybe-held = wahrscheinlich ist die Datei oder eine Datei darin in einem anderen Programm geöffnet. Dort schließen und noch einmal verschieben. ({$why})
move-job-note-unsaved = die neuen Links stehen in der offenen Notiz, sind aber noch nicht gespeichert
move-job-note-unread = sie konnte nicht gelesen werden, ihre Links sind noch nicht geändert
move-job-unplaced = nach dem abgebrochenen Verschieben ist unklar, wo „{ $name }“ jetzt liegt, deshalb wird keine Datei dafür angelegt; dein Text bleibt offen
unplaced-save-as-button = Speichern unter…
unplaced-save-as-title = Die offene Datei als neue Datei speichern
unplaced-save-as-done = Als „{ $name }“ gespeichert
unplaced-save-as-failed = „{ $name }“ wurde nicht als neue Datei gespeichert: { $why }
unplaced-save-as-taken = eine Datei oder eine offene Notiz hat diesen Namen schon; wähle einen anderen
unplaced-save-as-outside = dieser Ort liegt außerhalb des Vaults
unplaced-save-as-hidden = in einem versteckten Ordner oder unter einem versteckten Namen wird keine Datei angelegt
unplaced-save-as-kind = der neue Name gehört zu einer anderen Dateiart; behalte die Endung des alten Namens
text-save-utf8-button = Als UTF-8 speichern
unplaced-save-as-charset = „{ $char }“ in Zeile { $line } gibt es in { $set } nicht; wähle zuerst „{ $button }“
unplaced-canvas-gone = die Datei von „{ $name }“ ist nicht mehr da
unplaced-unsaved = „{ $name }“ hat keine Datei: öffne sie, nutze „Speichern unter…“ und versuche es dann erneut
move-job-panicked = ein interner Fehler hat es gestoppt; was fehlt, wird beim nächsten Start nachgeholt
close-hold-moving-title = Dateien werden verschoben
close-hold-moving-body = „{$from}“ wird nach „{$to}“ verschoben. Shale schließt sich von selbst, wenn das fertig ist. Schließt du jetzt, bleibt das Verschieben stehen und geht beim nächsten Start weiter.
close-hold-moving-now = Jetzt schließen
keep-why-full = der Datenträger ist voll
keep-why-failed = beim Speichern ist etwas schiefgegangen
keep-why-no-bytes = daraus lässt sich keine Datei machen, darum kann es nicht kopiert werden
keep-name-files = Offene Dateien
keep-name-settings = Einstellungsdatei
keep-name-rescue = Ungespeicherte Texte
keep-name-dialog-step = Offener Dialog
keep-name-dialog = Dialog „{ $dialog }“
keep-name-mail = Mail-Entwurf „{ $subject }“
keep-name-mail-plain = Mail-Entwurf
keep-name-post = Nicht gesendeter Beitrag
keep-name-forge = Nicht gesendete Forge-Texte
keep-name-forge-text = Nicht gesendeter Text für { $target }
keep-name-check = Offene Texte
close-hold-wait-title = Ein Chat wird noch gespeichert
close-hold-wait-body = Shale schließt von selbst, wenn das fertig ist. Wenn du jetzt ohne sie schließt, werden die Nachrichten nicht gespeichert.
close-hold-wait-hint = Was noch wartet, wird gespeichert, sobald es geht.
keep-name-chat = Chatnachrichten aus „{ $room }“
keep-name-chat-step = Zu speichernde Chats
keep-why-chat-sync = wartet, bis der Sync fertig ist
keep-why-chat-files = wartet auf die Dateien
keep-why-chat-thread = wartet auf die Nachrichten des Threads

job-failed-search = Die Suche ist wegen eines Fehlers in Shale fehlgeschlagen.
job-failed-chat-accounts = Ein Befehl für ein Chat-Konto ist wegen eines Fehlers in Shale fehlgeschlagen.
job-failed-chat-files = Das Laden oder Senden einer Chat-Datei ist wegen eines Fehlers in Shale fehlgeschlagen.
job-failed-mail-index = Das Speichern im Mail-Index ist wegen eines Fehlers in Shale fehlgeschlagen.
job-failed-mail-sync = Das Abrufen der Mails ist wegen eines Fehlers in Shale fehlgeschlagen.
job-failed-fonts = Das Lesen einer Schrift für die Liste ist wegen eines Fehlers in Shale fehlgeschlagen.
job-failed-keyboard-layout = Das Verfolgen der Tastaturbelegung ist wegen eines Fehlers in Shale fehlgeschlagen.
job-failed-addon-network = Eine Netzwerkanfrage eines Add-ons ist wegen eines Fehlers in Shale fehlgeschlagen.
job-failed-read-note = Eine Notiz konnte wegen eines Fehlers in Shale nicht gelesen werden.
job-failed-times = Es ist { $count } Mal passiert.
note-read-failed-one = „{ $name }“ konnte wegen eines Fehlers in Shale nicht gelesen werden. Die Datei ist unverändert.
note-read-failed-many = { $count } Notizen konnten wegen eines Fehlers in Shale nicht gelesen werden, darunter { $names }. Die Dateien sind unverändert.
search-failed-list = Die Suche ist fehlgeschlagen, das ist also kein Ergebnis: Passende Notizen kann es trotzdem geben.
settings-file-broken = Die Einstellungsdatei { $path } hat einen Fehler und wird nicht benutzt, bis er behoben ist. Änderungen im Einstellungsfenster werden nicht gespeichert, bis die Datei in Ordnung ist. Der Fehler: { $why }
settings-file-start-left-alone = Änderungen im Einstellungsfenster werden nicht gespeichert, solange die Datei unangetastet bleibt.
paste-tree-busy = Es wurde nichts eingefügt: Die Dateien des Vaults sind gerade von einer Synchronisierung oder einem Speichern in Benutzung, daher wurde keine Datei kopiert und die Notiz ist unverändert. Füge gleich noch einmal ein

# Ein eingefügter Text, der Dateien nennt (EDIT-019).
paste-path-title = Pfad einfügen
paste-path-question = { $count ->
    [one] Der eingefügte Text nennt eine Datei:
   *[other] Der eingefügte Text nennt { $count } Dateien:
  }
paste-path-more = … und { $count } weitere
paste-path-copy = In den Vault kopieren (C)
paste-path-link = Dort verlinken, wo sie liegt (L)
paste-path-text = Als Text einfügen (T)
paste-path-hint = C kopieren · L verlinken · T Text · Esc: nichts wird eingefügt
paste-path-moved = Die Notiz hat sich dort geändert, wo du eingefügt hast, daher steht der Text an der Schreibmarke
paste-path-gone = { $why }, daher wurde nichts eingefügt
paste-path-other-vault = Jetzt ist ein anderer Vault geöffnet, daher wurde nichts eingefügt
mail-tree-busy = Der Anhang wurde nicht gespeichert: Die Dateien des Vaults sind gerade von einer Synchronisierung oder einem Speichern in Benutzung. Die Mail bleibt offen; versuche es gleich noch einmal
paperless-tree-busy = Paperless: Die Datei ist angekommen, aber die Dateien des Vaults sind gerade von einer Synchronisierung oder einem Speichern in Benutzung. Sie wird aufbewahrt und in den Vault gelegt, sobald sie frei sind
clip-tree-busy = Die Dateien des Vaults sind gerade von einer Synchronisierung oder einem Speichern in Benutzung, daher warten die gespeicherten Webseiten und werden importiert, sobald sie frei sind
import-tree-busy = Es wurde nichts importiert: Die Dateien des Vaults sind gerade von einer Synchronisierung oder einem Speichern in Benutzung. Deine Auswahl bleibt erhalten; drücke gleich noch einmal auf Importieren
new-note-kept-title = Die Notiz ist noch nicht angelegt
new-note-kept-text = Die Dateien des Vaults werden gerade von einer Synchronisierung oder einem Speichern benutzt, daher wurde „{ $name }“ nicht angelegt. Deine Eingaben bleiben erhalten: Drücke gleich noch einmal auf Anlegen.
new-note-kept-create = Anlegen
templates-tree-busy = Es wurde nichts geändert: Die Dateien des Vaults sind gerade von einer Synchronisierung oder einem Speichern in Benutzung. Versuche es gleich noch einmal
files-being-moved = Es wurde nichts geändert: Die Quellordner werden gerade in den Add-on-Ordner verschoben. Versuche es noch einmal, wenn das fertig ist
move-journal-unwritable = Nichts wurde verschoben: Die Notiz, was verschoben werden soll, konnte nicht geschrieben werden ({ $why })
move-journal-finished = Ein Verschieben war unterbrochen worden. Die Links in diesen Notizen sind jetzt fertiggestellt: { $notes }
move-journal-two = Ein Verschieben war unterbrochen worden und hat zwei Dateien hinterlassen: „{ $old }“ und „{ $new }“. Beide bleiben erhalten; bitte vergleiche sie und entferne eine
move-journal-split = Ein Verschieben war unterbrochen worden: Die Dateien liegen teils in „{ $old }“, teils in „{ $new }“. Nichts wurde entfernt
move-journal-failed = Ein Verschieben war unterbrochen worden, und die Links von „{ $note }“ konnten nicht fertiggestellt werden: { $why }
move-journal-waiting = Ein Verschieben war unterbrochen worden, und ein Wert, der auf „{ $note }“ wartet, konnte nicht folgen: { $why }
move-journal-unreadable = Die Aufzeichnung eines unterbrochenen Verschiebens ließ sich nicht lesen und bleibt, wie sie ist: { $file } ({ $why })
move-journal-damaged = Die Aufzeichnung eines unterbrochenen Verschiebens ist beschädigt und bleibt, wie sie ist: { $file }
move-journal-formula = Das Formelbild { $file } konnte nach dem Verschieben nicht fertig angepasst werden: { $why }. Die Aufzeichnung bleibt: { $journal }
move-journal-formula-two = der alte Name und { $new } sind beide vorhanden
move-journal-formula-gone = die Datei ist nicht da
move-journal-formula-changed = sie wurde inzwischen geändert und bleibt, wie sie ist
move-journal-formula-links = ein Link darauf konnte nicht geschrieben werden
move-journal-formula-no-note = ihre Notiz ist nicht da
move-journal-newer = Ein neueres Shale hat die Aufzeichnung eines unterbrochenen Verschiebens geschrieben; sie bleibt, wie sie ist: { $file }
move-journal-other-vault = Die Aufzeichnung eines unterbrochenen Verschiebens gehört zu einem anderen Vault und bleibt, wie sie ist: { $file }
pull-pending = Es wurde nichts gesendet oder geschrieben: Ein Abruf der Synchronisierung wurde nicht abgeschlossen, deshalb können Dateien des Vaults fehlen. Synchronisiere einmal und versuche es dann noch einmal
read-busy = Es wurde nichts gesendet oder geschrieben: Die Dateien des Vaults sind gerade in Benutzung (eine Synchronisierung, ein Wiederherstellen, ein Verschieben oder ein Import ändert sie). Versuche es gleich noch einmal
flush-busy = Die offenen Notizen konnten nicht gespeichert werden, daher wurde nichts ausgeführt: Die Dateien des Vaults sind gerade in Benutzung, versuche es gleich noch einmal
flush-failed = Die Änderungen in „{ $name }“ konnten nicht gespeichert werden, daher wurde nichts ausgeführt
tex-tree-busy = Das Dokument wurde nicht angelegt: Die Dateien des Vaults sind gerade von einer Synchronisierung oder einem Speichern in Benutzung. Deine Auswahl bleibt erhalten; drücke gleich noch einmal auf Anlegen
tex-folder-gone = Das Dokument wurde nicht angelegt: Sein Ordner wurde inzwischen verschoben oder umbenannt. Schließe dieses Fenster und beginne noch einmal im Ordner
formula-tree-busy = Es wurde nichts geschrieben: Die Dateien des Vaults sind gerade von einer Synchronisierung oder einem Speichern in Benutzung. Deine Formel bleibt erhalten; drücke gleich noch einmal auf Einfügen
formula-place-gone = Die Notiz hat sich an dieser Stelle geändert, deshalb wurde die Formel nicht eingefügt. Kopiere sie, schließe dieses Fenster und füge sie erneut ein.
thesis-place-gone = Die Notiz hat sich an dieser Stelle geändert, deshalb wurde nichts eingefügt. Schließe dieses Fenster und füge es erneut ein.
place-in-properties = Es wurde nichts eingefügt: Die Stelle liegt in den Eigenschaften oben in der Notiz.
table-changed-ended = Die Tabelle wurde an anderer Stelle geändert, deshalb wurde das Bearbeiten der Zelle beendet.
table-changed-typed = Die Tabelle wurde an anderer Stelle geändert, deshalb wurde das Bearbeiten der Zelle beendet. Dieser Text wurde nicht geschrieben: { $text }
table-changed-nothing = Die Tabelle wurde an anderer Stelle geändert, deshalb wurde nichts getan.
table-left-typed = Eine andere Notiz wurde geöffnet, deshalb wurde dieser Text nicht in die Tabelle geschrieben: { $text }
export-tree-busy = Es wurde nichts geschrieben: Die Datei liegt im Vault, dessen Dateien gerade von einer Synchronisierung oder einem Speichern in Benutzung sind. Exportiere oder speichere gleich noch einmal
paperless-remove-hover = Vergisst die Adresse, und das Token, sobald die Einstellungen gespeichert sind (es bleibt im Schlüsselbund, solange ein anderer Vault denselben Server nutzt). Links und heruntergeladene Dateien in Notizen bleiben.
paperless-token-kept-uses = Das Paperless-Token bleibt im System-Schlüsselbund: Der Vault { $vault } nutzt denselben Server.
paperless-token-kept-missing = Das Paperless-Token bleibt im System-Schlüsselbund: Der Vault { $vault } konnte nicht geprüft werden (sein Ordner ist nicht da), er nutzt vielleicht denselben Server.
paperless-token-kept-unreadable = Das Paperless-Token bleibt im System-Schlüsselbund: Der Vault { $vault } konnte nicht geprüft werden (seine Einstellungen sind nicht lesbar), er nutzt vielleicht denselben Server.
paperless-token-kept-pending = Das Paperless-Token bleibt im System-Schlüsselbund: Einstellungen des Vaults { $vault } warten darauf, gespeichert zu werden, er nutzt vielleicht denselben Server.
paperless-token-not-removed = Das Paperless-Token von { $server } liegt noch im System-Schlüsselbund: Es konnte nicht entfernt werden. Lösche den Eintrag dort selbst, wenn er weg soll.

staged-kept = Im Git-Zwischenspeicher (Staging-Bereich) lag eine Version von { $files } Datei(en), die in keinem Commit und nicht in der Datei war. Shale hat sie als { $ref } aufbewahrt, bevor es weitergemacht hat. Eine Datei zurückholen: git show { $ref }:DATEI
staged-kept-moved = Im Git-Zwischenspeicher (Staging-Bereich) lag eine Version von { $files } Datei(en), die in keinem Commit und nicht in der Datei war. Shale hat sie als { $ref } aufbewahrt, bevor es den Verlauf verschoben hat. Eine Datei zurückholen: git --git-dir="{ $dir }" show { $ref }:DATEI
staged-kept-vault = Im Vault { $vault }: { $message }

# The right-click menu of the note editor (EDIT-321).
menu-cut = Ausschneiden
menu-copy = Kopieren
menu-paste = Einfügen
menu-select-all = Alles auswählen
menu-insert = Einfügen
menu-format = Format
menu-copy-code = Code kopieren
menu-table-wider = Spalte breiter
menu-table-narrower = Spalte schmaler
menu-table-taller = Zeile höher
menu-table-lower = Zeile niedriger
menu-table-equal = Gleiche Größen
menu-peek-wider = Vorschau breiter
menu-peek-narrower = Vorschau schmaler
menu-peek-taller = Vorschau höher
menu-peek-lower = Vorschau niedriger
menu-peek-close = Vorschau schließen
menu-view-taller = Höher
menu-view-lower = Niedriger
menu-view-equal = Gleiche Höhen
menu-row-above = Zeile darüber
menu-row-below = Zeile darunter
menu-column-left = Spalte links
menu-column-right = Spalte rechts
menu-another-item = Weiterer Eintrag
menu-sub-item = Untereintrag
menu-quote-line = Weitere Zeile
menu-nested-callout = Ein Callout darin
menu-heading-same = Überschrift derselben Ebene
menu-heading-deeper = Überschrift eine Ebene tiefer
menu-caption = Bildunterschrift hinzufügen
menu-make-carousel = Daraus ein Karussell machen
menu-another-slide = Weiteres Bild
menu-note-link = Link zu einer Notiz
menu-link-note = Notiz
menu-link-person = Person
menu-link-to = Verlinken mit
menu-web-link = Weblink
menu-file = Datei oder Bild
menu-carousel = Bilderkarussell
menu-heading = Überschrift
menu-list = Liste
menu-bullet-list = Aufzählung
menu-numbered-list = Nummerierte Liste
menu-task-list = Aufgabenliste
menu-quote = Zitat
menu-callout = Callout
menu-table = Tabelle
menu-code-block = Codeblock
menu-formula = Formel…
menu-rule = Trennlinie
menu-page-break = Seitenumbruch
menu-template = Vorlage
menu-thesis = Abschlussarbeit
menu-citation = Literaturverweis…
menu-reference = Querverweis…
menu-label = Label…
menu-heading-normal = Normaler Text
menu-heading-level = Überschrift { $level }
menu-heading-section = dieser Abschnitt
menu-preview = Vorschau
menu-heading-one-deeper = eine tiefer
menu-heading-one-higher = eine höher
menu-bold = Fett
menu-italic = Kursiv
menu-strike = Durchgestrichen
menu-highlight = Einfach markiert
menu-inline-code = Code im Text
menu-highlight-colour = Markierungsfarbe
menu-no-highlight = Keine Markierung
menu-font-colour = Schriftfarbe
menu-default-colour = Standardfarbe
menu-align-left = Linksbündig
menu-align-center = Zentriert
menu-align-right = Rechtsbündig
menu-clear = Formatierung entfernen
menu-off-front-matter = Nicht in den Eigenschaften der Notiz
menu-off-code-block = Nicht in einem Codeblock
menu-off-formula = Nicht in einer Formel
menu-off-table-cell = Nicht in einer Tabellenzelle
menu-keys-type = Tippen zum Suchen
menu-off-marker = Die Notiz hat diese Markierung schon.
menu-keys-hint = ↑↓ bewegen · Enter einfügen · → öffnet, ← zurück · Esc schließen
menu-keys-none = Nichts passt
menu-off-exists = Die Notiz hat das schon
menu-off-nothing = Hier gibt es nichts zu tun
menu-off-no-selection = Nichts ist ausgewählt
menu-off-grid = Zum Einfügen in die Zelle klicken

# The right-click menu of a drawing (DRAW-040).
draw-menu-duplicate = Duplizieren
draw-menu-delete = Löschen
draw-menu-group = Gruppieren
draw-menu-ungroup = Gruppierung aufheben
draw-menu-select-only = Nur dieses auswählen
draw-menu-to-front = Nach vorne
draw-menu-to-back = Nach hinten
draw-menu-style = Stil…
draw-menu-edit-text = Text bearbeiten
draw-menu-open-link = Link öffnen
draw-menu-fit = Alles zeigen
draw-menu-update-shapes = Formen aktualisieren…
draw-menu-undo = Rückgängig
draw-menu-redo = Wiederholen
draw-menu-line-start = Linienanfang
draw-menu-line-end = Linienende
draw-ring-rectangle = Rechteck
draw-ring-ellipse = Ellipse
draw-ring-diamond = Raute
draw-ring-line = Linie
draw-ring-arrow = Pfeil
draw-ring-freedraw = Freihandzeichnung
draw-ring-image = Bild
draw-ring-frame = Rahmen
draw-ring-text = Text
draw-ring-other = Form
draw-ring-group = Gruppe
draw-ring-keys-none = Pfeiltasten: Element wählen · Umschalt+Pfeiltasten: Ansicht verschieben
draw-ring-keys-ring = Pfeile, Tab: weiter · Eingabe: wählen · Leertaste: dazu/weg · { $menu }: Menü · Esc: Ende
draw-ring-keys-selected = Pfeile: schieben · { $command }+Pfeile: Größe (Umschalt: 10) · Tab: weiter · Eingabe: öffnen/Text · { $menu }: Menü · Esc: zurück
draw-ring-keys-point = Pfeiltasten: Punkt verschieben (Umschalt: weiter) · Entf: entfernen · Esc: loslassen
draw-ring-keys-shown = Pfeiltasten, Tab: nächstes Element · { $menu }: Menü · Esc: beenden
draw-ring-keys-connect = { $key }: verbinden
draw-ring-keys-tool = Eingabe: aufs Blatt setzen · Pfeile: schieben oder wählen · Esc: zurück
draw-ring-keys-pointer = Dieses Werkzeug braucht den Zeiger · Esc: zurück
draw-ring-keys-style = Tab: weiter · Eingabe oder Leertaste: wählen · Pfeile: Regler · Esc: zurück zur Zeichnung
draw-ring-keys-view = +, -: Zoom · { $fit }: einpassen
draw-copy-nothing = Es gibt nichts zu kopieren.
draw-copy-failed = Die Zwischenablage hat die Kopie nicht angenommen.
draw-cut-failed = Nicht ausgeschnitten: Die Zwischenablage hat die Kopie nicht angenommen. Nichts wurde gelöscht.
draw-cut-not = Nicht ausgeschnitten, nichts wurde gelöscht.
draw-clip-too-large = Das ist zu viel für ein Kopieren oder Einfügen.
draw-too-large-to-add = Nicht hinzugefügt: Die Zeichnung würde zu groß, um sie wieder zu öffnen.
draw-paste-nothing = Die Zwischenablage enthält keine kopierten Teile einer Zeichnung.
draw-paste-unreadable = Dieser Excalidraw-Text ist nicht lesbar, es wurde nichts eingefügt.
draw-paste-shorthand = Diese Kurzform von Excalidraw-Text kann nicht eingefügt werden.
draw-paste-no-pictures-here = In diese Art Zeichnung können noch keine Bilder eingefügt werden. Es wurde nichts eingefügt.
draw-paste-shown-only = Diese Zeichnung wird nur angezeigt, daher kann nichts eingefügt werden.
draw-menu-straighten = Verbindung begradigen
draw-menu-connect = Verbinden…
draw-connect-none = Zum Verbinden ein Gerät, eine Form oder ein Kabel auswählen.
draw-connect-one = Es lässt sich nur eines auf einmal verbinden.
draw-connect-locked = Das ist gesperrt.
draw-connect-freehand = Ein Freihandstrich nimmt keine Verbindung auf.
draw-connect-which = Welches Ende?
draw-connect-from = Von welchem Anschluss?
draw-connect-to = Verbinden mit
draw-connect-hint = Gerät, Anschluss oder Art
draw-connect-nothing = Nichts passt zur Suche.
draw-connect-end-start = Anfang: { $name }
draw-connect-end-end = Ende: { $name }
draw-connect-free = nicht verbunden
draw-connect-in = Eingang
draw-connect-out = Ausgang
draw-connect-both = Ein- und Ausgang
draw-connect-used = belegt
draw-connect-not-known = unbekannt, ob es passt
draw-connect-adapter = mit Adapter
draw-connect-direction = beide senden oder beide empfangen
draw-connect-kind = andere Anschlussart
draw-connect-protocol = anderes Protokoll
draw-connect-of = { $n } von { $total }
draw-menu-previous-point = Vorheriger Punkt
draw-menu-next-point = Nächster Punkt
draw-menu-add-point = Punkt hinzufügen
draw-menu-remove-point = Punkt entfernen
draw-menu-remove-bends = Knicke entfernen
draw-bends-none = Kein ausgewähltes Kabel mit Knicken hängt an einer Form.
draw-bends-canvas = Diese Datei kann die Punkte einer Linie nicht speichern, daher gibt es keine Knicke zu entfernen.
draw-straight-none = Keine Verbindung führt aus der Auswahl hinaus.
draw-straight-loose = Keines der beiden Enden dieser Verbindung sitzt auf einer Form.
draw-straight-elbow = Ein Winkelpfeil hat schon rechte Winkel.
draw-part-fixed = Ein Gerät lässt sich nicht zerlegen. Zum Verschieben, Skalieren oder Löschen das ganze Gerät auswählen.
draw-group-device = Ein Gerät hält schon zusammen. Zum Gruppieren noch etwas anderes dazu auswählen.
draw-left-out = Weggelassen: { $list }.
draw-copy-pictures-missing =
    { $count ->
        [one] { $shown } Bild war nicht lesbar und wurde nicht kopiert.
       *[other] { $shown } Bilder waren nicht lesbar und wurden nicht kopiert.
    }
draw-copy-kept-here =
    { $count ->
        [one] { $shown } SVG-Bild kommt nur beim Einfügen in diesem laufenden Shale mit.
       *[other] { $shown } SVG-Bilder kommen nur beim Einfügen in diesem laufenden Shale mit.
    }
draw-left-unknown =
    { $count ->
        [one] { $shown } unbekanntes Element
       *[other] { $shown } unbekannte Elemente
    }
draw-left-iframes =
    { $count ->
        [one] { $shown } Webrahmen
       *[other] { $shown } Webrahmen
    }
draw-left-unusable =
    { $count ->
        [one] { $shown } Element ohne brauchbare Lage oder Größe
       *[other] { $shown } Elemente ohne brauchbare Lage oder Größe
    }
draw-left-svg =
    { $count ->
        [one] { $shown } SVG-Bild
       *[other] { $shown } SVG-Bilder
    }
draw-left-pictures =
    { $count ->
        [one] { $shown } nicht lesbares Bild
       *[other] { $shown } nicht lesbare Bilder
    }
draw-left-links =
    { $count ->
        [one] { $shown } Link
       *[other] { $shown } Links
    }
draw-left-bindings =
    { $count ->
        [one] { $shown } nicht lesbare Verbindung einer Linie
       *[other] { $shown } nicht lesbare Verbindungen von Linien
    }
draw-head-none = Ohne
draw-head-arrow = Pfeil (offen)
draw-head-triangle = Dreieck (gefüllt)
draw-head-triangle-outline = Dreieck (Umriss)
draw-head-bar = Strich
draw-head-circle = Punkt (gefüllt)
draw-head-circle-outline = Kreis (Umriss)
draw-head-diamond = Raute (gefüllt)
draw-head-diamond-outline = Raute (Umriss)

# The formatting toolbar (EDIT-026).
toolbar-link = Link
toolbar-more = Weitere Knöpfe
toolbar-choose = Knöpfe wählen
toolbar-highlight-colours = Markierfarben…
toolbar-font-colours = Schriftfarben…
toolbar-custom-colour = Eigene Farbe…
toolbar-custom-colour-open = Eigene Farbe ▴
toolbar-apply = Übernehmen
toolbar-preset-remove = Diese Farbe entfernen
toolbar-preset-add = Farbe hinzufügen
toolbar-preset-defaults = Standard
toolbar-preset-defaults-tip = Zurück zu den Standardfarben

# SYNC-202: Namen, die nicht jeder Computer annimmt
name-problem-chars = { $chars } ist unter Windows nicht erlaubt
name-problem-control = Steuerzeichen sind unter Windows nicht erlaubt
name-problem-dot-space = unter Windows darf ein Name nicht mit einem Punkt oder Leerzeichen enden
name-problem-reserved = { $name } ist unter Windows ein reservierter Name
name-problem-long = der Name ist zu lang
name-problem-git = git lässt ihn nicht zu, weil ein Datenträger ihn für den Ordner .git halten kann
name-problem-other = der Datenträger dieses Computers nimmt diesen Namen nicht an
sync-name-refused = Dieser Computer kann die Datei „{ $path }“ nicht schreiben: { $reason }. Benennen Sie sie auf dem Computer um, der sie hat, und synchronisieren Sie dort und hier.
sync-name-unportable = Nicht jeder Computer kann die Datei „{ $path }“ annehmen: { $reason }. Benennen Sie sie um, sonst bleibt dort die Synchronisierung stehen.
sync-name-more =
    { $count ->
        [one] (und { $shown } weitere Datei)
       *[other] (und { $shown } weitere Dateien)
    }

# Turn selection into note (EDIT-450), Change type to (EDIT-460)
menu-turn-into-note = Auswahl in Notiz umwandeln
menu-change-type = Typ ändern in
menu-group = Kontaktgruppe…
menu-group-people = Ihre Personen einsetzen
menu-attendees = Teilnehmerliste
menu-make-attendees = In Teilnehmerliste umwandeln
palette-turn-into-note = Auswahl in eine Notiz umwandeln
palette-change-type = Typ der Notiz ändern
split-name = Name der neuen Notiz
split-folder = Anlegen in
split-no-name = Die neue Notiz braucht einen Namen; nichts wurde geändert
split-exists = „{ $name }“ gibt es schon; nichts wurde geändert
split-footnote = Die Auswahl enthält die Definition einer Fußnote oder eines Links, die der Rest der Notiz verwendet; nichts wurde geändert
split-kept = Die Notiz „{ $name }“ wurde angelegt; der Text bleibt auch hier stehen, weil sich diese Notiz inzwischen geändert hat oder nicht geschrieben werden konnte
change-off-not-editing = Die Notiz ist nicht zum Bearbeiten geöffnet
change-off-read-only = Die Notiz ist schreibgeschützt
change-type-pick = Typ ändern in
change-type-note = Notiz
change-type-person = Person
change-type-meeting = Besprechung
change-type-journal = Journal
change-type-board = Aufgabenliste / Board
change-type-off-damaged = Die Eigenschaften dieser Notiz lassen sich nicht sicher lesen und bleiben, wie sie sind
change-type-off-imported = Diese Notiz wurde importiert; ihr Typ bleibt
change-type-off-synced = Diese Notiz gehört zu einem synchronisierten Adressbuch
change-type-move = Die Notiz in ein Adressbuch verschieben?
change-type-move-to = Nach { $name } verschieben ({ $folder })
change-type-stay = Hier lassen

# der Tab eines Diagramms im Dateiformat eines Add-ons #1438
diagram-opening = { $name } wird geöffnet…
diagram-cancel = Abbrechen
diagram-cancel-tip = Das Öffnen dieses Diagramms beenden
diagram-cancelled = Abgebrochen.
diagram-retry = Noch einmal versuchen
diagram-no-pages = Das Diagramm hat keine Seiten.
diagram-no-addon = Kein installiertes Add-on öffnet diese Art von Datei.
diagram-note-off = Das Add-on { $name } öffnet diese Art von Datei und ist ausgeschaltet.
diagram-enable = { $name } einschalten
diagram-enable-tip = Das Add-on einschalten; es startet, wenn dieses Diagramm geöffnet wird
diagram-note-disabled = Das Add-on { $name } kann diese Datei nicht öffnen: { $why }
diagram-addon-settings = Add-on-Einstellungen
diagram-addon-settings-tip = Die Seite des Add-ons in den Einstellungen öffnen
diagram-open-program = Mit dem Programm des Systems öffnen
diagram-open-program-tip = Die Datei mit dem Programm dieses Computers für ihren Typ öffnen
diagram-view-only = Nur Ansicht
diagram-read-only-why = { $why }
diagram-open-external = In { $name } öffnen
diagram-open-external-tip = Die Datei mit dem Programm auf diesem Computer öffnen; dieses Fenster zeigt sie neu, wenn sie sich ändert
diagram-undo = Rückgängig
diagram-undo-tip = Die letzte Änderung zurücknehmen (Strg+Z)
diagram-redo = Wiederholen
diagram-redo-tip = Die Änderung noch einmal machen (Strg+Y)
diagram-style = Stil
diagram-style-fill = Füllung
diagram-style-stroke = Linie
diagram-style-font-colour = Textfarbe
diagram-style-width = Linienbreite
diagram-style-font-size = Textgröße
diagram-style-dashed = Gestrichelte Linie
diagram-style-solid = Durchgezogene Linie
diagram-style-value = { $name }: { $value }
diagram-insert = Form einfügen
diagram-shape-rectangle = Rechteck
diagram-shape-rounded = Abgerundetes Rechteck
diagram-shape-ellipse = Ellipse
diagram-shape-rhombus = Raute
diagram-shape-text = Text
diagram-text = Text ändern
diagram-text-tip = Den Text des ausgewählten Elements ändern (Doppelklick)
diagram-text-field = Text des Elements
diagram-text-apply = Text übernehmen
diagram-edits-kept = Ungespeicherte Änderungen dieses Diagramms sind zu groß, um sie hier anzuwenden. Sie liegen in { $path }.
diagram-text-fixed = Der Text dieses Elements kann hier nicht geändert werden: Die Datei sperrt ihn, oder er ist mehr als reiner Text.
diagram-item-locked = Dieses Element ist in der Datei gesperrt.
diagram-no-layer = Alle Ebenen dieser Seite sind ausgeblendet oder gesperrt, daher kann nichts hinzugefügt werden.
diagram-texts-not-drawn = Einige Texte fehlen: Die Seite hat zu viel Text, um ihn auf einmal zu zeichnen.
diagram-drop-text = Text verwerfen
diagram-connect = Verbinden
diagram-connect-tip = Einen Verbinder vom ausgewählten Element zu einem anderen ziehen
diagram-connect-pick = Das andere Element anklicken
diagram-delete = Löschen
diagram-delete-tip = Das ausgewählte Element entfernen (Entf)
diagram-save = Speichern
diagram-save-tip = Die Änderungen jetzt in die Datei schreiben
diagram-unsaved = Noch nicht gespeichert
diagram-save-failed = „{ $name }“ wurde nicht gespeichert: { $why } Die Datei bleibt, wie sie war, und deine Änderungen bleiben im Tab.
diagram-save-gone = Die Datei wurde gelöscht oder umbenannt.
diagram-out-of-step = Add-on und Shale sind sich über die Änderungen nicht einig.
diagram-dropped = { $name }: { $count ->
    [one] 1 Änderung wurde
   *[other] { $count } Änderungen wurden
} nicht ausgeführt: { $why }
diagram-not-checked = { $name }: Die Änderungen sind noch nicht fertig oder konnten nicht geprüft werden, es gibt keine Datei zum Speichern.
diagram-checking = { $name }: Die Änderungen werden noch geprüft; wähle gleich noch einmal „{ $button }“.
diagram-leave-saving = Diagramme werden gespeichert…
diagram-leave-still-saving = Ein Diagramm wird noch gespeichert, deshalb wird der Tresor nicht verlassen.
diagram-save-separate = Meine Fassung als eigene Datei speichern
diagram-save-separate-tip = Deine Fassung in eine neue Datei neben dieser schreiben
diagram-saved-separately = Deine Fassung ist als „{ $copy }“ gespeichert.
diagram-original-kept = Das Original von „{ $name }“ liegt als „{ $copy }“ im Papierkorb.
diagram-ask-title = Änderungen sind nicht gespeichert
diagram-ask-body = Schließen und behalten: Sie kommen in den Wiederherstellungsordner, und beim Öffnen des Diagramms wird angeboten, sie erneut auszuführen.
diagram-ask-line = „{ $name }“ hat { $count } Änderungen, die nicht gespeichert werden konnten.
diagram-ask-stay = Bleiben
diagram-ask-close = Schließen und behalten
diagram-closed-kept = „{ $name }“: Die Änderungen liegen im Wiederherstellungsordner.
diagram-recovered = Nicht gespeicherte Änderungen wurden aufbewahrt.
diagram-recovered-renamed = Änderungen an { $file }, die es nicht mehr gibt, wurden aufbewahrt.
diagram-recovered-away = Änderungen an { $file } wurden aufbewahrt. Der Ordner der Datei ist zurzeit nicht da.
diagram-recovered-apply = Ausführen
diagram-recovered-apply-tip = Die aufbewahrten Änderungen in diesem Diagramm ausführen und speichern
diagram-recovered-later = Jetzt nicht
diagram-recovered-later-tip = Die aufbewahrten Änderungen im Wiederherstellungsordner lassen
diagram-text-not-sent = Die Änderung konnte nicht ausgeführt werden.
diagram-text-refused = Nicht ausgeführt: { $why }
diagram-text-kept = Der nicht ausgeführte Text von „{ $name }“ liegt in { $where }
diagram-recovered-part = { $count } der aufbewahrten Änderungen ließen sich nicht ausführen ({ $why }). Alle bleiben in { $file }
diagram-recovered-long = Ein aufbewahrter Text ist zu lang, um ihn anzuzeigen. Er liegt im Ordner von { $file }, in der Datei auf „.unsaved-text.txt“.
diagram-reload = Neu laden
diagram-reload-tip = Die Datei noch einmal lesen
diagram-reload-failed = Die Datei konnte nicht noch einmal gelesen werden, die alte wird gezeigt: { $why }
diagram-page-failed = Die Seite konnte nicht gelesen werden: { $why }
diagram-file-gone = Die Datei ist von der Platte verschwunden; gezeigt wird, was vorher gelesen wurde.
diagram-picture-gone = Ein Bild ist weg; lade die Datei neu, um es wieder zu sehen.
diagram-page = Seite
diagram-zoom-out = Verkleinern
diagram-zoom-in = Vergrößern
diagram-zoom-reset = Zoom auf 100 % zurücksetzen
diagram-fit = Einpassen
diagram-fit-tip = Die ganze Seite zeigen
diagram-layers = Ebenen
diagram-layers-tip = Ebenen in diesem Tab zeigen oder verbergen; die Datei ändert sich nicht
diagram-notes = Hinweise ({ $count })
diagram-notes-file = Zur Datei
diagram-notes-page = Zu dieser Seite
diagram-canvas-name = Diagramm { $name }
diagram-page-missing = Dieser Link führt zu einer Seite, die nicht im Diagramm ist.
diagram-link-refused = Dieser Link wird nicht geöffnet: { $why }
diagram-file-size = Die Datei ist { $bytes } Bytes groß.
diagram-link-bad = Der Link ist leer, zu lang oder enthält Steuerzeichen.
diagram-link-page-id = Der Link auf eine Seite hat keine brauchbare Seiten-ID.
diagram-link-address = Nur einfache Web- und Mail-Adressen werden geöffnet, und das ist keine.
diagram-link-scope = Nur eine Notiz oder Datei im Tresor, eine Web- oder Mail-Adresse oder eine Seite dieses Diagramms wird geöffnet.
diagram-links-not-updated = Links in Diagrammen werden nie umgeschrieben, deshalb zeigen diese Diagramme noch auf den alten Namen: { $names }.
diagram-links-not-updated-more = Links in Diagrammen werden nie umgeschrieben, deshalb zeigen diese Diagramme noch auf den alten Namen: { $names } und { $count } weitere.
diagram-embed-open = Das Diagramm auf dieser Seite öffnen
diagram-embed-no-page = Es gibt keine Seite namens { $name }.
diagram-embed-read = Die Datei konnte nicht gelesen werden: { $why }
diagram-embed-cancelled = Abgebrochen.
diagram-embed-open-button = Öffnen
diagram-export-failed = Das Diagramm { $name } ist nicht im Export: { $why }
diagram-export-too-big = sein Bild wäre zu groß.
diagram-export-too-much = die Diagramme dieses Dokuments sind zusammen zu groß.
diagram-export-changing = { $name } ändert sich, während der Export es liest. Es wurde nichts geschrieben; exportiere erneut, wenn es nicht mehr geändert wird.
diagram-embed-too-many = Es werden zu viele große Diagramme gleichzeitig gezeigt, deshalb wird dieses nicht gezeigt.

## Waiting changes (PPL-060, NAV-083)
waiting-problem-link = Die Wartedatei ist eine Verknüpfung und wird nicht gelesen.
waiting-problem-content = Die Wartedatei kann nicht gelesen werden.
waiting-take = Neuen Wert übernehmen
waiting-keep = Meinen behalten
waiting-leave-empty = Leer lassen
waiting-add-number = Als zweite Nummer hinzufügen
waiting-add-address = Als zweite Adresse hinzufügen
waiting-update-list = Liste aktualisieren
waiting-keep-list = So lassen
waiting-marks-ok = OK, Markierungen entfernen
group-added-tip = Am { $date } zur Gruppe { $group } hinzugekommen, nachdem sie hier eingefügt wurde.
waiting-remove-here = Auch hier entfernen
waiting-keep-person = Person behalten
waiting-discard = Verwerfen

## Meldungen (NOTIF-173 bis NOTIF-180)
messages-heading = Meldungen
messages-none = Noch wurde nichts gemeldet.
message-close = Meldung schließen
message-gone = „{ $name }“ ist nicht mehr da
message-other-vault = Diese Meldung gehört zum Tresor „{ $vault }“: öffne ihn, um dem Link zu folgen
message-restore = Wiederherstellen
message-open-paperless = In Paperless öffnen
settings-message-stay = Wie lange Meldungen bleiben
settings-message-until-closed = bis ich sie schließe
message-open-site = Website öffnen

## Dateien, die der Git-Sync auf diesem Computer behält (NOTIF-184, NOTIF-185, SYNC-240)
held-heading = Bleibt auf diesem Computer
held-stopped = Der Push wird zurückgehalten: eine dieser Dateien ist schon in einem Commit, und ein Push sendet jeden Commit.
held-why-moved = verschoben oder umbenannt; der alte Ort bleibt auf dem Server, bis diese Datei gesendet werden darf
held-message-kept = { $count } Datei(en) können persönliche Daten enthalten und wurden nicht gesendet; alles andere wurde gesendet. Sie bleiben auf diesem Computer: { $names }. Was früher gesendet wurde, bleibt unverändert auf dem Server.
held-message-stopped = Der Push wird zurückgehalten: { $count } Datei(en) können persönliche Daten enthalten: { $names }.
held-more = und { $count } weitere
held-move = „{ $from }“ wurde nach „{ $to }“ verschoben, das hier bleibt: das Entfernen wurde nicht gesendet.
held-linked = „{ $note }“ verlinkt „{ $file }“: auf Ihren anderen Geräten ist der Link defekt, bis die Datei gesendet ist.
held-link-list = Wartende Dateien zeigen
held-link-own-server = Dieser Server gehört mir…
held-sign = bleibt auf diesem Computer
held-tip = { $count } Datei(en) bleiben auf diesem Computer
held-address-changed = Die Adresse des Servers hat sich geändert: die Prüfung auf persönliche Daten ist wieder aktiv.
own-server-switch = Dieser Server gehört mir: auch private Notizen synchronisieren
own-server-hint = Nur für den Git-Sync dieses Vaults, auf diesem Gerät, für die jetzige Adresse des Servers.
own-server-confirm = Kontakte, E-Mails, Tickets und Chats werden auf diesen Server hochgeladen und bleiben in seiner Historie. Jeder mit Zugriff auf den Server kann sie lesen.
own-server-remove-rules = Auch Shales Standard-Ignorierregeln ausschalten (eigene Regeln bleiben)
own-server-yes = Private Notizen auf diesen Server synchronisieren
own-server-cancel = Abbrechen
own-server-rules-off = Shales Regeln in .gitignore sind ausgeschaltet.
own-server-rules-busy = Die Dateien sind belegt: Shales Ignorierregeln wurden nicht geändert. Schalten Sie sie unten aus.
own-server-off = Die Prüfung ist wieder aktiv. Was hochgeladen wurde, bleibt auf dem Server und in seiner Historie. Ausgeschaltete Ignorierregeln bleiben ausgeschaltet.

# The label over Shale's check line in the editor (EDIT-466).
editor-check-line = Shales Prüfzeile
text-charset-unused = Diese Datei wurde bisher als { $remembered } gelesen, aber ihr Inhalt passt nicht dazu. Sie wird als { $found } angezeigt, und es wird nichts geschrieben, bis Sie gewählt haben.
text-charset-unused-keep = Als { $found } lesen
text-charset-unused-again = Wieder als { $remembered } lesen
text-charset-unused-why = nicht als { $remembered } gelesen, wie zuvor gewählt: { $why }

# Die rechte Seitenleiste, wenn keine Notiz offen ist (#1708).
panel-no-note-links = Öffne eine Notiz, um ihre Links zu sehen.
links-external = Externe Links
panel-no-note-backlinks = Öffne eine Notiz, um zu sehen, was auf sie verweist.
panel-no-note-sections = Öffne eine Notiz, um ihre Abschnitte zu sehen.
panel-no-note-graph = Öffne eine Notiz, um ihren Graphen zu sehen.
attendees-add-person = Person hinzufügen
attendees-box-gone = Die Teilnehmerliste ist nicht mehr da; nichts wurde geändert.
attendees-group-row = { $name } (Gruppe, { $people })
attendees-group-people = { $count ->
    [one] { $shown } Person
   *[other] { $shown } Personen
}
attendees-group-empty = Die Gruppe { $name } hat keine Mitglieder.
attendees-group-already = Schon in der Liste, nicht noch einmal eingefügt: { $names }.
attendees-already = Schon in der Liste
attendee-words-empty = Ein leeres Wort geht nicht.
attendee-words-characters = „{ $word }“: nur Buchstaben, Ziffern, - und _, höchstens 32.
attendee-words-twice = „{ $word }“ ist schon ein Wort für Teilnehmerlisten.
attendee-words-taken = „{ $word }“ ist schon eine Art von Hinweiskasten.
# a link to a page of a file, as the Links panel and a caption name it (LINK-088)
link-file-page = { $name }, Seite { $page }

# Die Formenleiste und die Formenauswahl einer Zeichnung (SHAPE-018 bis SHAPE-020).
shapes-button = Formenleiste
shapes-title = Formen
shapes-search-hint = Formen suchen…
shapes-all-libraries = Alle Bibliotheken
shapes-all-roles = Alle Funktionen
shapes-all-ports = Alle Anschlüsse
shapes-on-board = Auf diesem Blatt
shapes-recent = Zuletzt benutzt
shapes-favourites = Favoriten
shapes-problems =
    { $count ->
        [one] { $shown } Datei konnte nicht gelesen werden
       *[other] { $shown } Dateien konnten nicht gelesen werden
    }
shapes-nothing-found = Keine Form passt. Weniger Wörter oder andere Filter probieren.
shapes-loading = Die Formenbibliotheken werden noch gelesen. Einen Moment warten.
shapes-none = Es gibt keine Formenbibliothek. Das draw.io-Add-on einschalten oder Formen in .shale/shapes im Vault ablegen.
shapes-all-off = Alle Bibliotheken sind ausgeschaltet. Eine im Formen-Bereich mit ihrem Kästchen einschalten.
shapes-refused-canvas = Ein Obsidian-Canvas kann kein Gerät behalten. Zuerst in eine Zeichnung umwandeln.
shapes-refused-unreadable = Diese Zeichnung konnte nicht gelesen werden, daher wird nichts eingefügt. Zuerst die Datei reparieren.
shapes-refused-full = Diese Zeichnung ist voll. Etwas löschen oder eine neue Zeichnung beginnen.
shapes-refused-gone = Der Ort für diese Form ist nicht mehr da. Noch einmal versuchen.
shapes-refused-changed = Die Zeichnung wurde inzwischen geändert, daher wurde nichts eingefügt. Noch einmal versuchen.
shapes-not-saved = Der Zustand der Leiste wurde nicht gespeichert: { $why }
shapes-update-title = Formen aktualisieren
shapes-update-keys = Auf/Ab: Gerät · Leertaste: Haken · P: Bild · N: neue Anschlüsse · A: alle · Eingabe: aktualisieren · Esc: schließen
shapes-update-apply = Markierte Geräte aktualisieren ({ $count })
shapes-update-cancel = Abbrechen
shapes-update-same = Jedes Gerät entspricht schon seiner Form.
shapes-update-no-device = In dieser Zeichnung ist kein Gerät.
shapes-update-none-selected = Unter den ausgewählten Elementen ist kein Gerät.
shapes-update-changed = Die Zeichnung oder die Bibliotheken haben sich geändert, die Liste wurde neu erstellt. Sieh sie noch einmal an.
shapes-update-without-picture = Ohne das Bild
shapes-update-without-ports = Ohne neue Anschlüsse
shapes-update-gone = Anschluss { $port } gibt es in der Form nicht mehr. Punkt, Text und Kabel bleiben.
shapes-update-locked = Gesperrt, daher zunächst ohne Haken.
shapes-update-port-added = Anschluss { $port } kommt hinzu: Er ist neu, oder du hast ihn gelöscht.
shapes-update-picture-added = Das Bild kommt hinzu: Es ist neu, oder du hast es gelöscht.
shapes-update-mark-added = Das Zeichen kommt hinzu: Es ist neu, oder du hast es gelöscht.
shapes-update-port-renamed = Anschluss { $from } heißt jetzt { $to }.
shapes-update-ports-moved = Anschlüsse, die sich verschieben: { $moved }, mit Kabel: { $cabled }. Ein Kabel folgt und kann danach schräg sein.
shapes-update-port-data = Die Daten von Anschluss { $port } werden aktualisiert.
shapes-update-text-kept = Dein Text bleibt: { $text }
shapes-update-headings = Die Überschriften der Anschlüsse ändern sich.
shapes-update-tint = Die Füllfarbe ändert sich.
shapes-update-mark = Das Zeichen ändert sich.
shapes-update-maker = Der Hersteller wird aus der Bibliothek übernommen: { $maker }.
shapes-update-maker-none = Die Bibliothek nennt keinen Hersteller. Das wird jetzt in der Zeichnung vermerkt.
shapes-update-only-maker-added-address = Nur der Name und die Webadresse des Herstellers kommen zu seinen Daten hinzu: { $maker }. An dem, was du vom Gerät siehst, ändert sich nichts.
shapes-update-only-maker-added = Nur der Name des Herstellers kommt zu seinen Daten hinzu: { $maker }. An dem, was du vom Gerät siehst, ändert sich nichts.
shapes-update-only-maker-note = Nur ein Vermerk kommt zu seinen Daten hinzu, dass die Bibliothek keinen Hersteller nennt. An dem, was du vom Gerät siehst, ändert sich nichts.
shapes-update-only-maker-changed = Nur der Hersteller in seinen Daten ändert sich von { $from } zu { $maker }. An dem, was du vom Gerät siehst, ändert sich nichts.
shapes-update-only-maker-address = Nur die Webadresse des Herstellers in seinen Daten ändert sich. An dem, was du vom Gerät siehst, ändert sich nichts.
shapes-update-only-maker-removed = Nur der Hersteller { $from } wird aus seinen Daten entfernt, weil die Bibliothek keinen Hersteller nennt. An dem, was du vom Gerät siehst, ändert sich nichts.
shapes-update-picture-changed = Das Bild ändert sich.
shapes-update-picture-kept = Dein Bild bleibt.
shapes-update-picture-no-room = Für das neue Bild ist kein Platz, das alte bleibt.
shapes-update-picture-covered = Anschlüsse oder Texte liegen über dem Bild, das bleibt.
shapes-update-crowded = Der Text von Anschluss { $port } ließ sich nicht frei von den anderen halten.
shapes-update-larger = Der Kasten wächst: links { $left }, oben { $top }, rechts { $right }, unten { $bottom }.
shapes-update-touches = Er berührt dann: { $names }
shapes-update-leaves-frame = Er ragt dann über den Rand seines Rahmens.
shapes-update-nothing-left = Mit dieser Wahl ändert sich nichts.
shapes-update-data = Seine Daten werden aus der Form übernommen.
shapes-update-why-missing = Keine Bibliothek hat seine Form.
shapes-update-why-off = Seine Bibliothek ist ausgeschaltet.
shapes-update-why-ambiguous = Mehr als eine Bibliothek hat eine Form dieses Namens. Schalte im Formen-Bereich mit den Kästchen alle bis auf eine aus.
shapes-update-why-damaged = Seine Teile lassen sich nicht lesen.
shapes-update-why-turned = Es ist gedreht.
shapes-update-why-scale = Seine Größe lässt sich nicht bestimmen.
shapes-update-why-many = Es hat mehr Teile als ein Gerät einer Form.
shapes-update-why-reach = Es liegt zu weit außen.
shapes-library-on = Diese Bibliothek anzeigen
shapes-favourite-add = Zu den Favoriten hinzufügen
shapes-favourite-remove = Aus den Favoriten entfernen
shapes-device-page = Geräteseite öffnen
credits-shapes = Diese Zeichnung enthält Formen von Produkten von:
credits-library = Bibliothek „{ $name }“
credits-quoted = „{ $name }“
credits-unknown = Formen aus Bibliotheken, deren Hersteller nicht bekannt ist: { $names }.
credits-marks = Produktnamen sind Marken ihrer Inhaber; diese Zeichnung steht mit ihnen in keiner Verbindung und ist nicht von ihnen gebilligt.
export-notices = Hinweise der Hersteller
export-pages-at-scale = Seiten im Maßstab
export-pages-needs-din = Braucht ein Papier von A0 bis A5
export-scale = Maßstab
export-overlap = 10 mm Überlappung zum Kleben
export-pages-count =
    { $count ->
        [one] { $shown } Seite
       *[other] { $shown } Seiten
    }
export-pages-notices = { $pages }, davon { $notices } für die Hinweise der Hersteller
export-pages-too-many = In diesem Maßstab wären es { $count } Seiten, mehr als { $most }. Wähle einen kleineren Maßstab oder ein größeres Papier.
export-pages-range = Die Zeichnung ist zu groß, um auf Seiten verteilt zu werden.
export-page-name = Blatt { $page } von A1–{ $last }
credits-none = Hier ist keine Zeichnung mit Formen eines Herstellers zu sehen.
credits-more = und { $count } weitere
credits-not-installed = Diese Bibliothek ist hier nicht installiert.
shapes-about = Über diese Formen
shapes-source = Quelle: { $source }
shapes-dir-in = Eingang
shapes-dir-out = Ausgang
shapes-kind-other = Sonstige
shapes-role-encoder = Encoder
shapes-role-decoder = Decoder
shapes-role-transmitter = Sender
shapes-role-receiver = Empfänger
shapes-role-matrix = Matrix
shapes-role-switcher = Umschalter
shapes-role-scaler = Skalierer
shapes-role-player = Zuspieler
shapes-role-recorder = Aufnahmegerät
shapes-role-amplifier = Verstärker
shapes-role-audio-processor = Audioprozessor
shapes-role-control-processor = Steuerprozessor
shapes-role-control-panel = Bedienpanel
shapes-role-display = Bildschirm
shapes-role-projector = Projektor
shapes-role-camera = Kamera
shapes-role-microphone = Mikrofon
shapes-role-loudspeaker = Lautsprecher
shapes-role-plate = Anschlussfeld
shapes-role-board = Einschubkarte
shapes-role-manager = Verwaltung
shapes-role-switch = Netzwerk-Switch
shapes-role-router = Router
shapes-role-firewall = Firewall
shapes-role-access-point = Access-Point
shapes-role-server = Server
shapes-role-storage = Speicher
shapes-role-rack = Rack
shapes-role-patch-panel = Patchfeld
shapes-role-virtual-machine = Virtuelle Maschine
shapes-role-cloud = Cloud
shapes-role-symbol = Symbol
shapes-role-other = Sonstiges

# The coloured cables of a drawing (DRAW-051).
drawing-cable-colours = Farbige Kabel
drawing-cable-colours-hint = Die Kabel farbig zeigen; die Datei bleibt unverändert
drawing-cable-colours-ways = Welche Farben die Kabel bekommen
drawing-cables-off = Kabel: keine Zusatzfarben
drawing-cables-own = Kabel: jedes in eigener Farbe
drawing-cables-kind = Kabel: ein Farbton je Art
drawing-cables-picture = Bild
drawing-cables-extension = Bild über Twisted Pair
drawing-cables-network = Netzwerk
drawing-cables-fibre = Glasfaser
drawing-cables-audio = Audio
drawing-cables-control = Steuerung
drawing-cables-usb = USB
drawing-cables-power = Strom
drawing-cables-other = Sonstige
drawing-signal-tints = Tönung nach Signalweg

# The properties of a note, as the lists of completions describe them (EDIT-485).
property-title = der Titel statt des Dateinamens
property-aliases = weitere Namen, unter denen die Notiz gefunden wird
property-tags = die Tags der Notiz
property-tag = ein Tag der Notiz
property-alias = ein weiterer Name der Notiz
property-cssclasses = Stilklassen (von Obsidian gelesen)
property-float-numbering = wie Abbildungen und Tabellen nummeriert werden
property-thesis-part = welcher Teil einer Arbeit diese Notiz ist
property-language = die Sprache der Beschriftungen
property-citation-style = wie Quellen zitiert werden
property-bibliography = die .bib-Datei der Quellen
property-numbered-headings = die Überschriften dieser Notiz nummerieren
property-created = wann die Notiz erstellt wurde
property-modified = wann der Text zuletzt geändert wurde
property-priority = wie dringend das ist
property-type = welche Art Notiz das ist
property-email = die E-Mail-Adresse des Kontakts
property-phone = die Telefonnummer des Kontakts
property-organization = wo der Kontakt arbeitet
property-role = was der Kontakt dort macht
property-birthday = der Geburtstag des Kontakts
property-members = die Personen dieser Gruppe
property-colour = die Farbe dieser Person oder Gruppe
property-color = die Farbe dieser Person oder Gruppe
property-print-paper = die Papiergröße des PDFs
property-print-margins = die Seitenränder des PDFs
property-print-font = die Schrift des PDF-Texts
property-print-font-sans = die Schrift der Überschriften im PDF
property-print-font-mono = die Schrift von Code im PDF
property-print-font-size = die Schriftgröße des PDFs
property-print-line-spacing = der Zeilenabstand des PDFs
property-print-paragraph-spacing = der Abstand zwischen Absätzen
property-print-align = wie der Text ausgerichtet ist
property-print-heading-color = die Farbe der Überschriften
property-print-heading-weight = fette oder normale Überschriften
property-print-heading-sizes = die Größen der Überschriften
property-print-title = den Titel drucken
property-print-toc = ein Inhaltsverzeichnis drucken
property-print-toc-page-break = neue Seite nach dem Inhalt
property-print-break-before = Überschriften, die eine neue Seite beginnen
property-print-include-books = die Bücher in diesem Buch mitdrucken
property-order = die Reihenfolge der Notizen dieses Ordners
property-folder-note = diese Notiz steht für ihren Ordner
property-export = ob das Teil eines Exports ist
property-exports = wohin die Exporte gehen
property-latex-template = die LaTeX-Vorlage des Exports
property-subtitle = der Untertitel des Exports
property-author = wer das geschrieben hat
property-date = das Datum der Notiz oder des Termins
property-logo = das Bild auf der Titelseite
property-table-caption = wo Tabellenbeschriftungen stehen
property-figure-caption = wo Abbildungsbeschriftungen stehen
property-templates = der Ordner der Vorlagen
property-recipient = an wen der Brief geht
property-opening = die Anrede des Briefs
property-closing = der Gruß des Briefs
property-department = die Abteilung des Absenders
property-status = wo das auf einem Board steht
property-due = bis wann das fällig ist
property-cards = welche Notizen die Spalten dieses Boards zeigen
property-card-shows = was eine Karte dieses Boards zeigt
property-start = wann der Termin beginnt
property-end = wann der Termin endet
property-all-day = der Termin dauert den ganzen Tag
property-location = wo es stattfindet
property-repeats = wie oft sich der Termin wiederholt
property-calendar = der Kalender des Termins
property-event = der Termin einer Besprechungsnotiz
property-attendees = wer teilnimmt
property-organizer = wer eingeladen hat
property-from = wer es geschickt hat
property-to = an wen es ging
property-cc = wer eine Kopie bekam
property-subject = der Betreff der Mail oder des Briefs
property-customer = wessen Ticket das ist
property-owner = wer zuständig ist
property-people = die Personen, um die es geht
property-source = woher die Notiz kommt
property-publish = ob die Notiz veröffentlicht wird
property-sink = ob die Notiz dorthin veröffentlicht wird
property-graph = ob die Notiz im Graph der Website ist
property-message-id = die Kennung der Nachricht (von Shale geschrieben)
property-in-reply-to = die Nachricht, auf die das antwortet
property-references = die Nachrichten davor
property-thread-id = der Thread der Nachricht
property-thread-ids = die Threads der Notiz
property-network = das Netzwerk eines Beitrags
property-previous = die Notiz davor
property-next = die Notiz danach
property-post-id = die Kennung eines Beitrags (von Shale geschrieben)
property-account = das Konto des Chat-Archivs
property-room = der Raum des Chat-Archivs
property-room-id = die Kennung des Raums (von Shale geschrieben)
property-month = der Monat des Chat-Archivs
property-date-end = der letzte Tag der Nachrichten
property-senders = wer die Nachrichten geschrieben hat
property-undecrypted = Nachrichten, die nicht entschlüsselt werden konnten
property-forge-account = das Forge-Konto des Eintrags
property-forge-id = die Kennung des Eintrags in der Forge
property-forge-updated = wann sich der Eintrag in der Forge geändert hat
property-name = der Name des Kontakts
property-id = die Kennung des Kontakts in seiner Quelle
property-org-user-id = die Benutzerkennung der Organisation
property-own-contact = deine eigene Kontaktnotiz dieser Person
property-identities = die Kennungen einer Person auf anderen Geräten
property-emails = die E-Mail-Adressen des Kontakts
property-links = Webadressen des Kontakts
property-synced = wann der Kontakt abgeglichen wurde
property-type-group = eine Gruppe von Personen
property-type-event = ein Termin
property-today = heute
property-tomorrow = morgen
interface-size = Größe der Oberfläche
interface-size-percent = { $percent } %
interface-size-now = Größe der Oberfläche { $percent } %
interface-size-smaller = Das ganze Fenster verkleinern
interface-size-larger = Das ganze Fenster vergrößern
interface-size-reset = Zurücksetzen
interface-size-reset-hint = Zurück auf 100 %
interface-size-about = Schrift, Symbole und Abstände des ganzen Fensters, auf diesem Computer. Auch: Strg und + oder −, oder Strg und das Mausrad.

shared-lists-title = Geteilte Listen
shared-lists-cmd-tab = Geteilte Listen: { $name } öffnen
shared-lists-cmd-side = Geteilte Listen: { $name } in der Seitenleiste
shared-lists-lists = Listen
shared-lists-refresh = Aktualisieren
shared-lists-open-page = Webseite öffnen
shared-lists-open-account = Konto öffnen
shared-lists-filter = Nach Namen filtern
shared-lists-clear-filter = Filter leeren
shared-lists-reading = Wird gelesen …
shared-lists-read-at = Zuletzt gelesen: { $time }
shared-lists-could-not-read = Lesen fehlgeschlagen.
shared-lists-new-data = Es gibt Neues. Es wird gezeigt, wenn du weitergehst.
shared-lists-show-new = Jetzt zeigen
shared-lists-loading = Wird geladen …
shared-lists-never-read = Noch nie gelesen.
shared-lists-empty = Diese Liste ist leer.
shared-lists-nothing-matches = Nichts passt zum Filter.
shared-lists-no-account = Kein Konto ist eingerichtet.
shared-lists-no-lists = Es gibt keine Listen.
shared-lists-no-section = Ohne Abschnitt
shared-lists-done-section = Erledigt
shared-lists-folded = eingeklappt
shared-lists-unfolded = ausgeklappt
shared-lists-without-name = ohne Namen
shared-lists-added-by = Hinzugefügt von { $who }
shared-lists-added-at = Hinzugefügt: { $time }
shared-lists-done-at = Erledigt: { $time }
shared-lists-amount = Menge: { $amount }
shared-lists-amount-raw = Wie geschrieben: { $amount }
shared-lists-section = Abschnitt: { $section }
shared-lists-picture = Bild: { $picture }
shared-lists-no-entry = Kein Eintrag ist gewählt.
shared-lists-state = Zustand: { $state }
shared-lists-state-open = offen
shared-lists-state-done = erledigt
shared-lists-state-unknown = unbekannter Zustand
shared-lists-why-offline = Der Server ist nicht erreichbar.
shared-lists-why-refused-key = Der Server hat den Schlüssel des Kontos abgelehnt.
shared-lists-why-forbidden = Das Konto darf das nicht sehen.
shared-lists-why-gone = Es ist nicht mehr auf dem Server.
shared-lists-why-too-old = Der Server ist zu alt für diese Erweiterung.
shared-lists-why-too-new = Der Server ist neuer, als diese Erweiterung versteht.
shared-lists-why-other = Die Antwort des Servers war nicht verwendbar.
shared-lists-act-up = hoch
shared-lists-act-down = runter
shared-lists-act-first = zum ersten
shared-lists-act-last = zum letzten
shared-lists-act-page-up = Seite hoch
shared-lists-act-page-down = Seite runter
shared-lists-act-fold = einklappen
shared-lists-act-unfold = ausklappen
shared-lists-act-previous-section = voriger Abschnitt
shared-lists-act-next-section = nächster Abschnitt
shared-lists-act-open = öffnen
shared-lists-act-filter = filtern
shared-lists-act-next-pane = nächster Bereich
shared-lists-act-previous-pane = voriger Bereich
shared-lists-act-back = zurück
shared-lists-act-refresh = aktualisieren
shared-lists-act-open-page = Webseite
shared-lists-act-account = Konto
shared-lists-remove-waiting =
    { $count ->
        [one] Für dieses Konto wartet { $shown } Änderung an geteilten Listen, die ohne das Konto nicht gesendet wird. Drücke noch einmal „Entfernen“, um das Konto zu entfernen.
       *[other] Für dieses Konto warten { $shown } Änderungen an geteilten Listen, die ohne das Konto nicht gesendet werden. Drücke noch einmal „Entfernen“, um das Konto zu entfernen.
    }
shared-lists-waiting-not-counted = Die wartenden Änderungen dieses Kontos können nicht gezählt werden: { $why } Drücke noch einmal „Entfernen“, um das Konto zu entfernen.
shared-lists-act-lists = Listen
shared-lists-act-tick = abhaken
shared-lists-act-amount = Menge
shared-lists-act-add = hinzufügen
shared-lists-act-undo = rückgängig
shared-lists-act-waiting = wartende
shared-lists-why-name-too-long = Der Name ist zu lang.
shared-lists-why-amount-too-long = Die Menge dort ist zu lang zum Vergleichen und wird deshalb nicht überschrieben.
shared-lists-why-name-not-clear = Der Server kann diesen Eintrag am Namen nicht von einem anderen unterscheiden. Ändere ihn dort.
shared-lists-why-too-many = Auf dem Server sind zu viele Einträge zum Vergleichen, deshalb wurde nichts geschrieben.
shared-lists-status-waiting = wartet
shared-lists-status-sending = wird gesendet
shared-lists-status-not-known = unbekannt
shared-lists-status-changed = von jemand anderem geändert
shared-lists-status-refused = abgelehnt
shared-lists-status-other-address = für eine andere Serveradresse
shared-lists-fail-not-writable = Diese Liste kann nicht geändert werden.
shared-lists-fail-not-saved = Die Änderung konnte nicht gespeichert werden.
shared-lists-fail-busy = Eine andere Änderung dieses Eintrags wird gerade gesendet. Versuche es gleich noch einmal.
shared-lists-fail-not-yet = Die Liste wurde noch nicht gelesen. Versuche es gleich noch einmal.
shared-lists-fail-gone = Es ist nicht mehr da.
shared-lists-fail-unreadable = Die wartenden Änderungen können nicht gelesen werden.
shared-lists-fail-invalid = Das geht so nicht. Ein Name darf nicht leer oder zu lang sein.
shared-lists-fail-not-possible = Das ist hier nicht möglich.
shared-lists-fail-full = Es warten zu viele Änderungen.
shared-lists-fail-nothing-to-undo = Es gibt nichts rückgängig zu machen.
shared-lists-fail-cannot-find = Der Eintrag ist über seinen Namen nicht zu finden.
shared-lists-not-in-list = nicht in der Liste
shared-lists-no-amount = ohne Menge
shared-lists-still-needed = Noch gebraucht?
shared-lists-still-needed-keep = Ja, auf der Liste lassen
shared-lists-still-needed-take = Nein, abhaken
shared-lists-added-again = Seitdem neu auf die Liste gesetzt.
shared-lists-put-back-question = Mit deiner Menge wieder auf die Liste setzen?
shared-lists-put-back-keep = Abgehakt lassen
shared-lists-put-back-take = Wieder auf die Liste
shared-lists-changed-there = Jemand anderes hat das geändert.
shared-lists-keep-theirs = Deren Stand behalten
shared-lists-take-mine = Meinen nehmen
shared-lists-add-up = Zusammenzählen: { $amount }
shared-lists-theirs = Dort: { $value }
shared-lists-yours = Deins: { $value }
shared-lists-which-one = Welchen meinst du?
shared-lists-discard = Verwerfen
shared-lists-send-again = Erneut senden
shared-lists-add-hint = Hinzufügen: 2 l Milch
shared-lists-add-understood = Verstanden als: { $entry }
shared-lists-amount-hint = Menge
shared-lists-put-back = Wieder auf die Liste
shared-lists-tick = Abhaken
shared-lists-change-amount = Menge ändern
shared-lists-add = Hinzufügen
shared-lists-undo = Rückgängig
shared-lists-waiting-title = Wartende Änderungen
shared-lists-something-to-read = Unter „Wartende Änderungen“ gibt es etwas zu lesen.
shared-lists-read-only-not-offered = Nur lesen: Diese Erweiterung kann keine Listen ändern.
shared-lists-read-only-too-old = Nur lesen: Der Server ist zu alt für Änderungen.
shared-lists-other-sends = Ein anderes Shale-Fenster sendet die Änderungen.
shared-lists-wants-add = Hinzufügen: { $value }
shared-lists-wants-tick = Abhaken
shared-lists-wants-put-back = Wieder auf die Liste
shared-lists-wants-amount = Menge: { $value }
shared-lists-file-link = Die Datei ist eine Verknüpfung.
shared-lists-file-not-a-file = Das ist keine Datei.
shared-lists-file-too-big = Die Datei ist zu groß.
shared-lists-file-io = Die Datei kann nicht gelesen werden.
shared-lists-file-damaged = Die Datei ist beschädigt.
shared-lists-file-newer = Ein neueres Shale hat die Datei geschrieben.
shared-lists-file-wrong-place = Die Datei liegt am falschen Ort.
shared-lists-file-bad-name = Der Name der Datei passt nicht.
shared-lists-put-aside = Beiseitelegen
shared-lists-list-gone = eine Liste, die es nicht mehr gibt
shared-lists-notice-not-as-wanted = { $name } in { $list } ist nicht so, wie du es wolltest.
shared-lists-notice-stopped = Das Senden wurde angehalten. { $why }
shared-lists-dismiss = Ausblenden
shared-lists-nothing-waits = Nichts wartet.
shared-lists-waiting-of = Wartende Änderungen von { $account }
shared-lists-back = Zurück
shared-lists-waiting-count =
    { $count ->
        [one] { $shown } Änderung wartet
       *[other] { $shown } Änderungen warten
    }
shared-lists-open-count =
    { $count ->
        [one] { $shown } offen
       *[other] { $shown } offen
    }
shared-lists-more =
    { $count ->
        [one] { $shown } weiterer auf dem Server
       *[other] { $shown } weitere auf dem Server
    }
