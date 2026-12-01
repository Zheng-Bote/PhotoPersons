# Änderungen

Alle Veröffentlichungen dieses Projekts, neueste zuerst. Jede Version verweist
auf ihre Release-Notiz — das ist der Text, der bei GitHub steht, byte-gleich.
Diese Übersicht ist die Kurzfassung; wo beide sich unterscheiden, gilt die Notiz.

Das Format folgt [Keep a Changelog](https://keepachangelog.com/de/1.1.0/); die
Versionen folgen [Semantic Versioning](https://semver.org/lang/de/).
Alle Veröffentlichungen bis 0.1.4 sind **Vorabversionen** (`pre-release`) — der
Grund steht bei jeder Version und ist immer derselbe: Die Erkennungsqualität ist
nicht gemessen.

## [Unreleased]

Nichts. Der nächste Eintrag entsteht mit dem nächsten Release.

## [0.1.4] — 2026-12-01

Dritte Plugin-Kategorie, ein Benchmark-Gerüst und Grenzen, die je Kategorie
gesetzt werden. Dazu ein Probelauf für `recognize` und ein Bau in einem Schritt.

### Hinzugefügt

- **`make bench`** — Durchsatz der Pipeline über einen festen Eingabesatz: fünf
  Stufen (`scan`, `decode`, `detect`, `embed`, `cluster`), je Stufe Einheiten,
  Median und Median je Einheit. Erfüllt die Benchmark-Pflicht der Verfassung und
  macht den Durchsatzvergleich aus Regel 8 zum ersten Mal nachrechenbar. Auf
  diesem Gerät: Detektion 82,7 ms je Foto mit CoreML, 330,3 ms auf der CPU.
- **Embedding als Plugin-Kategorie** (`wit/embedder.wit`) — der Kern dekodiert und
  richtet aus, der Gast bekommt einen Ausschnitt von 112 × 112 Pixeln und gibt
  512 Werte zurück. Der Host prüft Dimension, Endlichkeit und Nullvektor und
  normiert auf Länge eins.
- **Grenzen je Plugin-Kategorie** (ADR 0002) — `[plugins.limits.<kategorie>]`
  setzt `fuel` und `memory_mb` einzeln; die gemeinsamen Werte in `[plugins]`
  bleiben der Rückfall.
- **`make`** — Bau, Modelle und Standard-Konfiguration in einem Schritt, mit
  SHA-256-Prüfung der Gewichte. CoreML ist der Standardbau auf macOS.
- **`photopersons.toml`** im Repository als Ausgangspunkt.
- **`recognize --dry-run`** — rechnet den Lauf durch und schreibt nichts; jede
  Ausgabe eines Probelaufs ist als solche gekennzeichnet.
- **`CHANGELOG.md`** — diese Datei.

### Behoben

- Der Notizpfad im Release-Workflow (`${TAG#v}` statt `${TAG}`): Ein vorhandenes
  Release wurde nicht mit der Notiz aus dem Repository versehen, sondern mit der
  Commit-Liste.
- Eine zu kleine Speichergrenze wurde als falsche Schnittstelle gemeldet
  („spricht nicht die Schnittstelle …: memory minimum size of 17 pages exceeds
  memory limits"). Die Meldung nennt jetzt Grenze und Wert.
- Die Grenzprüfung übersprang die Kategorie `embedding`.
- Die README behauptete, `photopersons.toml` werde im Arbeitsverzeichnis
  automatisch gelesen. Der Code liest ohne `--config` keine Datei.

### Geändert

- `[plugins] memory_mb` in `photopersons.toml`: 64 → 1536 für die
  Embedding-Kategorie. Gemessene Untergrenze für einen Gast mit Modell:
  1031 MB.
- `[plugins] fuel` für die Embedding-Kategorie: 50 Mrd. Gemessen: 19,8 Mrd. für
  `load`, 29,2 Mrd. je `embed`.

### Nicht geändert

- Die Vorgaben im Code bleiben bei 64 MB und 100 Mio. Fuel — der sichere Wert für
  Aufrufe ohne Konfigurationsdatei.
- Die Markierung `pre-release`: Die Erkennungsqualität ist weiterhin nicht
  gemessen.

Langfassung: [`docs/notes/release-v0.1.4.md`](docs/notes/release-v0.1.4.md)

## [0.1.3] — 2026-11-30

Zweite Plugin-Kategorie: Das Gruppierungsverfahren lässt sich austauschen.

### Hinzugefügt

- **Clustering-Plugin** (`wit/clusterer.wit`, Port `Clusterer`) — ein Gast bekommt
  Verfahren, Einstellungen und die Vektoren und antwortet mit Gruppen je Gesicht.
  Beispiel unter `plugins/cluster-demo/`.
- **`[plugins] clustering`** — ohne Eintrag rechnen `dbscan` und `hdbscan` im
  Kern, unverändert.

### Behoben

- `PluginError::ForeignInterface` nannte immer die Formatter-ABI, auch beim Laden
  eines Gruppierungs-Plugins.

Langfassung: [`docs/notes/release-v0.1.3.md`](docs/notes/release-v0.1.3.md)

## [0.1.2] — 2026-11-30

Korrektur einer falschen Aussage über `export`. An den Grenzen aus 0.1.1 ändert
sich nichts.

### Behoben

- `photopersons export --help` sagte „Schreibt den Bestand als JSON", obwohl seit
  0.1.1 ein Plugin das Format schreiben kann. Der Hilfetext nennt jetzt beide
  Wege, und ein Test liest ihn.

Langfassung: [`docs/notes/release-v0.1.2.md`](docs/notes/release-v0.1.2.md)

## [0.1.1] — 2026-11-29

Erste Plugin-Kategorie: Das Ausgabeformat lässt sich austauschen.

### Hinzugefügt

- **Plugin-System auf WASI-Component-Model unter Wasmtime** — Schnittstellen
  deklarativ in WIT, Gäste ohne Dateisystem, ohne Netz, ohne Umgebung, ohne
  Argumente. Grenzen über Fuel und Speicher.
- **`wit/formatter.wit`** und der Port `ExportFormatter` — das eingebaute JSON
  bleibt die Vorgabe.
- **`[plugins] export`, `fuel`, `memory_mb`**.
- Beispiel unter `plugins/export-csv/`, Gegenproben für Sandbox und ABI.

Langfassung: [`docs/notes/release-v0.1.1.md`](docs/notes/release-v0.1.1.md)

## [0.1.0] — 2026-11-29

Erste Vorabversion: Die Pipeline läuft Ende-zu-Ende.

### Hinzugefügt

- `scan`, `detect`, `embed`, `cluster`, `assign-cluster`, `persons`,
  `recognize`, `export`, `rename-person`, `merge-persons`.
- Vollständig lokal: kein Netzwerk, keine Cloud, keine Telemetrie. SQLite als
  einziger Speicher; ONNX Runtime statisch eingebunden für RetinaFace und
  ArcFace.
- Ein Paket je Plattform: macOS auf Apple Silicon, Linux x86_64 als Tarball und
  als `.deb`, dazu eine Homebrew-Formel und `SHA256SUMS`.

### Warum Vorabversion

Die Erkennungsqualität ist nicht gemessen: Es gibt keinen Fotobestand mit
bekannten Identitäten. Die Schwelle 0,68 ist aus der gemessenen Lücke der
Distanzverteilung (0,60–0,75) abgeleitet, aber Trefferquote und
Fehlzuordnungsrate sind unbekannt. `hdbscan_min_faces = 200` ist gesetzt, nicht
gemessen. Die Markierung bleibt, bis eines von beidem vorliegt.

Langfassung: [`docs/notes/release-v0.1.0.md`](docs/notes/release-v0.1.0.md)

[Unreleased]: https://github.com/Zheng-Bote/PhotoPersons/compare/v0.1.4...HEAD
[0.1.4]: https://github.com/Zheng-Bote/PhotoPersons/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/Zheng-Bote/PhotoPersons/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/Zheng-Bote/PhotoPersons/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/Zheng-Bote/PhotoPersons/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/Zheng-Bote/PhotoPersons/releases/tag/v0.1.0
