# PoE2 MultiTool

Schlankes Ingame-Overlay für **Path of Exile 2** in Rust (egui). Windows 10/11.
Nicht mit Grinding Gear Games verbunden.

| Feature | Standard-Hotkey | Was passiert |
|---|---|---|
| Preis-Check | `Ctrl+E` | Item unter der Maus wird kopiert; Marktpreis (poe.ninja) bzw. Live-Suche auf der offiziellen Trade-Seite |
| Ritual-Belohnungen | `F5` | Werte der Ritual-Belohnungen (Omens), Hervorhebung ab einstellbarer Schwelle |
| Verborgene Mods (Abyss) | `F9` | Liest die drei aufgedeckten (desecrated) Modifier per Windows-OCR und zeigt ihr Tier |
| Runen-Belohnungen (Expedition) | `F6` | Wert jeder Belohnung im Runeshape-Fenster, auch Skill- und Support-Gems („~“ = geschätzt) |
| Stash-Ninja | `F10` | Im offenen Truhen-Tab und im Inventar: Marktwert pro Stück auf jedem handelbaren Item (Currency, Fragmente, Runen, Omens, Uncut Gems …) und der Gesamtwert, auch in den Spezial-Tabs für Breach, Ritual, Expedition, Delirium und Abyss; im Dashboard der letzte Wert jedes Tabs mit Zeitpunkt |
| Regex-Ersteller | – | Suchtext für die Truhe (englischer Client): lässt gute Waystones und Tablets leuchten, oder die schlechten zum Aussortieren. „Einfach“ mit Ziel, Strenge-Regler und Knöpfen wie „Ich sterbe zu oft“, „Pro“ mit Reglern für jeden Wert. Erkennt am Path-of-Building-Code, was deinen Build stört. Mods, Bewertungen und Quellen: `src/regex_mods.json` |
| Map-Tracker | – | Spielzeit, Maps pro Tag und Zeit pro Map aus der Logdatei des Spiels, mit Graphen |
| Inseln & Sagas (Expedition) | `F11` | Weltkarte, Maus auf „Uncharted Waters“: was hinter den Island Rumours steckt, ob sich das Logbook lohnt und welche Saga man benutzt oder verkauft |
| Amulett-Instilling (Delirium) | `Ctrl+Shift+CapsLock` | Welche Liquid Emotions ergeben welches Notable, inkl. Kosten |
| Build-Vergleich | – | Dashboard: deinen poe.ninja-Charakter mit einem anderen vergleichen, fertige Anfrage für Claude kopieren |
| Dashboard | `Ctrl+Shift+F12` | Hauptfenster ein/aus |

`Esc` schließt ein offenes Overlay. Hotkeys greifen nur, wenn PoE2 im Vordergrund ist.
Das Spiel bitte im Modus **Windowed Fullscreen** spielen.

## Performance

- Das Fenster ist versteckt, solange kein Overlay offen ist: dann wird nichts gezeichnet, ~0 % CPU.
- egui zeichnet nur bei Eingaben neu (keine Dauer-Animationen, nur die kurze, abschaltbare Startanimation), OpenGL-Renderer (glow).
- Preise werden einmal geladen und 30 min im Speicher/auf der Platte gecacht; Icons nur für sichtbare Zeilen.
- Bildschirmaufnahme und OCR laufen nur auf Tastendruck.

## Daten

- Preise: `poe.ninja/poe2/api/economy` (Divine-basiert, umgerechnet in Exalted)
- Rares: offizielle Trade-API `pathofexile.com/api/trade2` (ohne Login, mit Rate-Limit-Schutz)
- Instilling-Rezepte: `Exiled-Exchange-2` stats.ndjson (wöchentlich gecacht)
- Desecrated-Mods/Tiers: `repoe-fork` PoE2-Export (wöchentlich gecacht)

Einstellungen, Log und Cache: `%APPDATA%\PoE2MultiTool`

## Entwickeln

Voraussetzungen (einmalig): `winget install Rustlang.Rustup Microsoft.VisualStudio.2022.BuildTools JRSoftware.InnoSetup Git.Git`
(Build Tools mit Workload „Desktopentwicklung mit C++“). **Smart App Control** muss aus sein, sonst blockiert Windows die selbst gebauten Programme.

```powershell
cargo run --release          # App starten
cargo test                   # Tests
cargo test regex             # nach Änderungen an src/regex_mods.json
cargo test -- --ignored      # Live-Test gegen die Trade-API (LEAGUE=... setzen)
.\build.ps1                  # Release-Build + Installer nach .\dist
```

## Neue Version veröffentlichen (Auto-Update)

1. Einmalig: öffentliches GitHub-Repo anlegen, dieses Projekt pushen, GitHub CLI anmelden (`gh auth login`).
2. Abschnitt `## 0.2.0 – <Datum>` oben in `CHANGELOG.md` eintragen (wird zum Text im Update-Dialog).
3. Veröffentlichen, einer der beiden Wege:
   - `.\release.ps1 0.2.0`: testet und baut auf diesem PC, committet, taggt `v0.2.0`, pusht und lädt das Release hoch.
   - `.\release-actions.ps1 0.2.0`: committet und pusht nur; Test, Build, Tag und Release laufen auf GitHub
     Actions (`.github/workflows/release-actions.yml`, muss dafür einmal auf `main` liegen). Das Tag entsteht
     nur, wenn alles durchläuft; nach einem Fehler: beheben, committen, Skript mit derselben Version erneut.
4. Jede installierte App fragt beim nächsten Start: *„Neue Version verfügbar, möchtest du updaten?“* (Ja/Nein).
   Bei Ja wird der Installer geladen, still installiert und die App neu gestartet.

## BETA testen und nach main übernehmen

Aus einem Feature-Branch (z. B. `feature/memmo`) lässt sich eine BETA bauen, die **neben** der normalen App
installiert wird: eigener Startmenü-Eintrag „PoE2 MultiTool BETA memmo“, eigene Einstellungen unter
`%APPDATA%\PoE2MultiTool-BETA-memmo` (beim ersten Start von der normalen App übernommen), kein Auto-Update.

1. Änderungen committen, dann `.\build-rc.ps1` → baut, testet und installiert `0.1.7-memmo.rc`
   (nächste Patch-Version + Branch-Name; `-Version 0.2.0`, `-Name …`, `-NoInstall` möglich).
2. In der BETA testen. Läuft die normale App gleichzeitig, reagieren beide auf dieselben Hotkeys.
3. Geprüft, verifiziert und abgesegnet? `.\merge-rc.ps1`: pullt Feature-Branch und `main`, merged nur, wenn der
   Branch noch genau auf dem getesteten Commit steht und `main` schon enthält, fragt die Freigabe ab und pusht `main`.
   Fehlen Commits von `main`: `git merge origin/main`, neue BETA bauen, testen, erneut.
4. Danach von `main` aus veröffentlichen (siehe oben).

Der Installer installiert pro Benutzer (`%LOCALAPPDATA%\Programs\PoE2 MultiTool`), braucht keine Admin-Rechte
und bietet optional Desktop-Verknüpfung und Autostart. Da er nicht signiert ist, zeigt Windows beim ersten Start
die SmartScreen-Meldung: „Weitere Informationen“ → „Trotzdem ausführen“.
