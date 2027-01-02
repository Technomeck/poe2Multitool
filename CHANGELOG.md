# Changelog

Neueste Version oben. Der Abschnitt einer Version wird beim Release automatisch zur
Beschreibung auf GitHub und erscheint in der App im Update-Dialog unter „Was ist neu“.

## 0.1.10 – 2027-01-02

Neu ist der Regex-Ersteller: Er schreibt dir den Suchtext, mit dem in deiner Truhe genau die Waystones und Tablets leuchten, die du haben willst. Dazu gibt es neue Filter im Preis-Check.

### Neu: Regex-Ersteller für Waystones und Tablets
- Auswählen, kopieren und in der Truhe ins Suchfeld einfügen (Ctrl+F, Ctrl+V). Funktioniert mit dem englischen Spielclient
- „Was suchst du?“: Allrounder, Item Rarity, Pack Size, Monster Rarity oder Drop Chance. Ein Regler bestimmt, wie streng gesucht wird
- „Was soll weg?“: nervige Mods wie Temporal Chains ausblenden, auf Wunsch auch gefährliche Mods („Ich sterbe zu oft“) und zähe Monster
- Tablets für Abyss, Breach, Ritual, Delirium, Expedition, Temple, Irradiated, Overseer oder alle zusammen
- „Schlechte finden“ lässt die Waystones mit den ausgeblendeten Mods leuchten, praktisch zum Aussortieren
- Die App schätzt, wie viele von 100 Waystones noch passen, damit du nicht zu streng suchst
- „Mein Build“: Path-of-Building-Code von poe.ninja einfügen, und die App schlägt vor, welche Mods deinen Build stören
- „Pro“: eigene Regler für jeden Wert, dazu Tier, Revives, Corrupted und einzelne Mods

### Preis-Check (Ctrl+E)
- Gibt ein Item einen Skill (z. B. „Grants Skill: Level 19 Frostflame“), kannst du jetzt nach dem Skill und seinem Level filtern
- Neuer Filter für Corrupted: ja, nein oder egal

### Korrigiert
- Die Scrollleiste verdeckt nichts mehr, z. B. die Tier-Spalte im Preis-Check
- Mods von Runen werden auf der Trade-Seite jetzt wirklich als Runen gesucht

## 0.1.9 – 2026-12-29

Kleines Update für den Stash-Ninja: Er bewertet jetzt auch dein Inventar und kennt mehr Truhen-Tabs. Dazu haben die Items aus dem Conquerors-Tab der Currency Exchange endlich Preise.

### Stash-Ninja (F10)
- Neu: Wert deines Inventars. Nach der Map Inventar öffnen und F10 drücken, schon siehst du den Preis pro Stück und den Gesamtwert. Es zählt alles, was man an der Currency Exchange handelt
- Ist die Truhe auch offen, bekommen Truhe und Inventar je eine eigene Summe
- Die Spezial-Tabs für Ritual, Expedition, Delirium und Abyss werden erkannt
- Auch Items ohne Stapelzahl bekommen einen Preis, z. B. Breachstones, Signets, Reliquary Keys und Lineage Gems

### Preise
- Die Items aus dem Conquerors-Tab (Sanguar Resin, Hides, Bloodvials …) haben jetzt Preise: im Preis-Check (Ctrl+E), im Stash-Ninja und auf der Economy-Seite
- Gibt es für ein Item gerade keinen Kurs, steht das jetzt klar im Preis-Check

### Korrigiert
- Uncut Support Gems im Gem-Tab wurden alle als Level 1 gezählt und deshalb zu billig bewertet

## 0.1.8 – 2026-12-21

Das bisher größte Update: Die App zeigt dir jetzt, was in deiner Truhe steckt, ob sich ein Logbook lohnt, wie lange deine Maps dauern und was starke Spieler an deinem Build anders machen.

### Neu: Stash-Ninja (F10)
- Truhen-Tab öffnen, F10 drücken: Auf jedem erkannten handelbaren Item steht sein Marktwert pro Stück (Currency, Essences, Fragmente, Runen, Omens, Uncut Gems …)
- Unter dem Tab steht sein Gesamtwert, die Stapelzahlen werden mitgelesen
- Im Essence-Tab steht der Wert nur auf der größten Stufe, die du von jeder Essence hast
- „Deine Truhe“ in der App merkt sich den letzten Wert jedes Tabs und wann du ihn zuletzt bewertet hast
- Wechselst du den Tab, verschwinden die Preisschilder von selbst

### Neu: Inseln & Sagas (F11)
- Auf der Weltkarte die Maus auf „Uncharted Waters“ halten und F11 drücken: Du siehst, was hinter den Island Rumours steckt und ob sich das Logbook lohnt
- Dazu ein Tipp, welche Saga du benutzen und welche du besser verkaufen solltest

### Neu: Map-Tracker
- Spielzeit, Maps pro Tag und Zeit pro Map mit Graphen und Durchschnitt
- Liest nur die Logdatei des Spiels, es wird nichts hochgeladen. AFK-Zeiten und lange Pausen zählen nicht

### Neu: Build-Vergleich
- Deinen Charakter mit dem eines anderen Spielers vergleichen: einfach die beiden Path-of-Building-Codes von poe.ninja einfügen
- Auf Wunsch kopierst du eine fertige Anfrage für Claude, der dir dann sagt, was du ändern solltest

### Runen-Belohnungen (F6)
- Auch Skill- und Support-Gems, Uniques und Uncut Gems bekommen einen Wert. „~“ heißt geschätzt
- Alle 324 möglichen Runestone-Belohnungen als Liste mit Suche und Preis
- Belohnungen werden zuverlässiger gelesen, auch kurze Listen
- Die Preisschilder verschwinden, sobald du das Fenster im Spiel schließt

### Aussehen und Bedienung
- Acht Farbsets zur Auswahl, dazu kannst du neun Farben selbst einstellen und unter „Persönlich“ speichern
- Startanimation mit Sound: eigener Sound möglich, beides abschaltbar
- Menü nach Spielmechaniken sortiert, mit Bildern aus dem Spiel und verständlicheren Namen. Die Breite änderst du durch Ziehen am Rand
- Die Schriftgröße ändert nur noch die Schrift, das Fenster bleibt gleich groß

### Korrigiert
- Preis-Check: Der Tooltip im Spiel bleibt nach Ctrl+E nicht mehr angepinnt
- Der Regler für die Schriftgröße springt beim Ziehen nicht mehr hin und her
- Besserer Schutz vor Sperren der Trade-Seite: Die App stellt weniger Anfragen und hält einen Teil für deine Price Checks frei

## 0.1.7 – 2026-12-14

### Ritual Loot
- Uniques werden wieder mit poe.ninja bewertet, ohne Live-Abfragen der Trade-Seite – so bleibt das Trade-Limit für deine Price Checks frei
- Gibt es ein Unique auf mehreren Basen (normal, Runeforged, Runemastered), steht dort die Spanne von der günstigsten bis zur teuersten Variante, z. B. „11 – 103 ex“, darunter die einzelnen Varianten
- Sortierung und goldene Hervorhebung richten sich nach dem unteren Wert
- Neuer Button „Trade“ öffnet die aktuellen Angebote auf der Trade-Seite (zählt nicht gegen das Trade-Limit der App)
## 0.1.6 – 2026-12-13

### Ritual Loot
- Wert wahlweise in Divine, Exalted oder Chaos (Umschalter oben im Overlay)
- Uniques zeigen jetzt den Live-Preis von der Trade-Seite (häufigster Preis unter den 10 günstigsten Sofortkauf-Angeboten) statt der oft zu hohen poe.ninja-Schätzung; poe.ninja steht klein darunter zum Vergleich
- „Meist eingestellt für …“ mit Button, der die Suche auf der Trade-Seite öffnet
- Sortierung und goldene Hervorhebung richten sich nach dem Trade-Preis
- Erklärungen per Maus-Hover: woher der Preis kommt und was der Prozentwert bedeutet (Erkennungssicherheit, nicht der Preis)
- Korrigiert: Uniques, die es auch auf „Runeforged“-/„Runemastered“-Basen gibt, zeigten den Preis der teuersten Variante (z. B. Hrimnor's Hymn 103 ex statt ~11 ex). Jetzt gilt die normale Basis, die anderen Varianten stehen darunter

### Price Checker
- Korrigiert: Bei Uniques wird der poe.ninja-Preis der passenden Basis-Variante verwendet

### Hotkeys
- Korrigiert: Beim Aufnehmen eines Hotkeys wurden manchmal nur Ctrl/Shift erkannt, die eigentliche Taste (z. B. M) aber nicht
- Die Hotkey-Erkennung bleibt zuverlässig aktiv, auch nachdem Windows sie bei hoher Last (z. B. beim Laden des Spiels) abgeschaltet hat oder andere Programme wie Discord eigene Tastenkürzel registrieren

### Trade-Limit im Blick
- Die App liest die Limits der offiziellen Trade-Seite bei jeder Antwort mit (z. B. 5 Suchen pro 10 s, 15 pro Minute, 30 pro 5 Minuten – pro IP, dein Browser zählt mit)
- Kurz vor einem Limit wartet sie ein paar Sekunden („Trade-Limit: warte 6 s …“), statt sich bis zu 30 Minuten sperren zu lassen
- Dein Price Check hat Vorrang: Hintergrund-Abfragen (Ritual) halten eine Reserve frei und lassen ihn vor

## 0.1.5 – 2026-12-13

### Verbessert
- Einstellungen: Die Hotkey-Liste nutzt die volle Fensterbreite, Namen und Beschreibungen brechen nicht mehr Buchstabe für Buchstabe um
- Das Dashboard öffnet größer (1100 × 720) und lässt sich nicht mehr so schmal ziehen, dass Inhalte gequetscht werden
## 0.1.4 – 2026-12-13

### Price Checker: Suche nach Item Category
- Normale, magische und seltene Items werden jetzt wie im Market nach ihrer Kategorie gesucht (z. B. „Item Category: Ring“) statt nach der exakten Basis – so findest du alle vergleichbaren Ringe mit denselben Mods
- Der exakte Name wird nur noch bei Uniques verwendet
- Die Zeile „Typ“ in den Filtern anklicken, um doch nur nach der exakten Basis (z. B. Ruby Ring) zu suchen

### Hotkeys einfacher ändern
- In den Einstellungen bei einem Hotkey auf „Ändern“ klicken und einfach die gewünschte Tastenkombination drücken, statt sie einzutippen
- Während der Aufnahme siehst du live, welche Zusatztasten (Ctrl, Shift, Alt) du hältst; Esc bricht ab
- Doppelt belegte oder ungeeignete Tasten (z. B. Ctrl+C oder ein einzelner Buchstabe) werden sofort gemeldet und nicht übernommen
- „×“ schaltet einen Hotkey aus
- Mehr Tasten möglich: Ziffernblock-Rechentasten, Druck, die „<“-Taste und Sonderzeichen-Tasten mit der Beschriftung deiner Tastatur (z. B. Ö)
## 0.1.3 – 2026-12-13

### Neu: Economy
- Neuer Reiter „Economy“ mit allen Wechselkursen vom Currency Exchange (Quelle: poe.ninja)
- Oben die Leitkurse: 1 Divine in Exalted und Chaos, 1 Exalted in Chaos
- Kategorien wie bei poe.ninja: Currency, Fragments, Runes, Essences, Soul Cores, Omens, Abyss, Gems, Idols, Expedition, Delirium, Breach, Verisium
- Wert wahlweise in Divine, Exalted oder Chaos, 7-Tage-Trend mit Kurve, Handelsvolumen
- Suche, Sortierung per Klick auf die Spaltenüberschrift, „Aktualisieren“ lädt sofort neue Kurse

### Verbessert
- Update-Dialog zeigt „Was ist neu“ übersichtlich formatiert
- Ein minimiertes Dashboard wird über Tray und Hotkey wieder hergeholt

## 0.1.2 – 2026-12-13

Erste öffentliche Version.

### Price Checker (Ctrl+E)
- Preis von poe.ninja bzw. Live-Suche auf der offiziellen Trade-Seite, mit 7-Tage-Kurve
- Anzeige wie im Spiel: Item-Icon, Name, Währungs-Icons statt „ex/div“
- Hinweis „Meist eingestellt für …“: zu welchem Preis andere Spieler das Item wirklich anbieten
- Item-Werte auf einen Blick: DPS, pDPS, eDPS, Angriffe/s, Krit, Rüstung, Evasion, ES, Block, Spirit, Sockel
- Filter wie im Market: Equipment-Filter (DPS, Verteidigung …) und alle Mods mit Prefix/Suffix/Implicit
- Pro Filter Min/Max/Tier und ein eigener Preis-Marge-Regler; Zeile anklicken = an/aus
- „Trade öffnen“ öffnet die Trade-Seite mit genau diesen Filtern
- Suchstatus wählbar: Instant Buyout, Buyout + Persönlich, Online, Alle

### Weitere Overlays
- Rune Rewards (F6): Wert jeder Belohnung direkt neben dem Runeshape-Fenster
- Ritual Loot (F5): erkennt Gegenstände im Favours-Fenster und zeigt ihren Wert
- Reveal Mods (F9) und Instilling-Rechner

### Fenster
- Overlays per Titelleiste verschiebbar und an den Rändern in der Größe änderbar
- Position und Größe werden pro Overlay gespeichert (Zurücksetzen in den Einstellungen)

### Installation & Updates
- Installer ohne Admin-Rechte, optional Desktop-Icon und Autostart
- Automatische Update-Prüfung beim Start mit „Neue Version verfügbar – updaten?“
