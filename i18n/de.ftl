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
