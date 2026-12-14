# Changelog

Neueste Version oben. Der Abschnitt einer Version wird beim Release automatisch zur
Beschreibung auf GitHub und erscheint in der App im Update-Dialog unter „Was ist neu“.

## 0.1.8 – 2026-12-14

### Neu: Preiswecker
- Neuer Reiter „Preiswecker“: Wunschkurs für ein Currency-Exchange-Item einstellen, z. B. „Kaufen: 1 Chaos Orb für höchstens 2 Exalted“ oder „Verkaufen: 1 Divine Orb für mindestens 120 Exalted“
- Sobald der Kurs erreicht ist, erscheint oben im Spiel eine kleine Benachrichtigung mit Ton – ohne dem Spiel den Fokus zu nehmen. Ist gerade ein anderes Overlay offen (z. B. Price Check), wartet sie, bis es geschlossen ist
- Die Kurse kommen von poe.ninja und werden alle 5 Minuten geprüft, solange ein Wecker aktiv ist. Ein Wecker meldet sich einmal und ist wieder scharf, sobald sich der Kurs zurückbewegt
- In der Economy-Liste stellt die Glocke neben jedem Eintrag direkt einen Wecker zum aktuellen Kurs
- „Test-Benachrichtigung“ zeigt, wie die Meldung im Spiel aussieht

### Korrigiert
- „Beenden“ im Tray-Menü beendet die App jetzt sauber, statt dabei abzustürzen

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
