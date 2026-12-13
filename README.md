# PoE2 MultiTool

Schlankes Ingame-Overlay für **Path of Exile 2** in Rust (egui). Windows 10/11.
Nicht mit Grinding Gear Games verbunden.

| Feature | Standard-Hotkey | Was passiert |
|---|---|---|
| Price Check | `Ctrl+E` | Item unter der Maus wird kopiert; Marktpreis (poe.ninja) bzw. Live-Suche auf der offiziellen Trade-Seite |
| Ritual Loot | `F5` | Werte der Ritual-Belohnungen (Omens), Hervorhebung ab einstellbarer Schwelle |
| Reveal Mods | `F9` | Liest die drei aufgedeckten (desecrated) Modifier per Windows-OCR und zeigt ihr Tier |
| Rune Rewards | `F6` | Marktwerte aller Runen |
| Instilling | `Ctrl+Shift+CapsLock` | Welche Liquid Emotions ergeben welches Notable, inkl. Kosten |
| Dashboard | `Ctrl+Shift+F12` | Hauptfenster ein/aus |

`Esc` schließt ein offenes Overlay. Hotkeys greifen nur, wenn PoE2 im Vordergrund ist.
Das Spiel bitte im Modus **Windowed Fullscreen** spielen.

## Performance

- Das Fenster ist versteckt, solange kein Overlay offen ist: dann wird nichts gezeichnet, ~0 % CPU.
- egui zeichnet nur bei Eingaben neu (keine Dauer-Animationen), OpenGL-Renderer (glow).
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
cargo test -- --ignored      # Live-Test gegen die Trade-API (LEAGUE=... setzen)
.\build.ps1                  # Release-Build + Installer nach .\dist
```

## Neue Version veröffentlichen (Auto-Update)

1. Einmalig: öffentliches GitHub-Repo anlegen und dieses Projekt pushen.
2. `.\release.ps1 0.2.0`: setzt die Version, committet, taggt `v0.2.0` und pusht.
3. GitHub Actions baut den Installer und legt das Release an.
4. Jede installierte App fragt beim nächsten Start: *„Neue Version verfügbar, möchtest du updaten?“* (Ja/Nein).
   Bei Ja wird der Installer geladen, still installiert und die App neu gestartet.

Der Installer installiert pro Benutzer (`%LOCALAPPDATA%\Programs\PoE2 MultiTool`), braucht keine Admin-Rechte
und bietet optional Desktop-Verknüpfung und Autostart. Da er nicht signiert ist, zeigt Windows beim ersten Start
die SmartScreen-Meldung: „Weitere Informationen“ → „Trotzdem ausführen“.
