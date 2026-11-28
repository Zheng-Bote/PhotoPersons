---
feature: workspace-scaffold
status: implemented
archive-after:
touches:
  - Cargo.toml
  - crates/**
  - sdd.config.yaml
---

# PRD — Workspace-Grundgerüst (`workspace-scaffold`)

## Problem

`data/prompt.md` legt Hexagonal Architecture mit klar getrennten Schichten fest und verlangt, dass Detektoren, Embedding-Modelle und Inferenz-Backends austauschbar sind. Im Repository existiert davon nichts: kein Cargo Workspace, keine Ports, keine Konfiguration, kein Logging, kein CLI-Gerüst.

Das blockiert zwei Dinge gleichzeitig. Erstens kann kein Feature anfangen — jedes spätere Feature braucht eine Schicht, in die es seinen Code legt. Zweitens bleiben `thresholds.layers` und `touched_paths` in `sdd.config.yaml` leer, solange es keine Crates gibt, sodass SDD-020/030 eine Änderung über mehrere Schichten nie erkennen.

Die Verfassung macht die Schichtgrenzen bindend (Architektur 1 und 2, Security 6 und 7, Strikte Regeln 1 und 2). Wer sie später nachrüstet, zahlt den Preis in jedem bereits geschriebenen Modul.

## Ziel

Nach der Umsetzung existiert ein Workspace, in dem Verstöße gegen die Schichtung mechanisch auffallen statt im Review: Der Domain-Kern lässt sich ohne Infrastruktur-Bibliothek kompilieren, die Abhängigkeitsrichtung ist geprüft, und die Austauschpunkte für Persistenz und Inferenz sind als Traits deklariert.

Konfiguration ist an genau einer Stelle typisiert und validiert, mit sicheren Defaults: EXIF aus, Backend `auto`. Logging ist aufgesetzt und zwischen Text und JSON umschaltbar. Das CLI parst Argumente und verhält sich bei falscher Eingabe sauber.

## Nutzer

- **Entwickler am Projekt:** finden die Schicht vor, in die ein neues Feature gehört, und können `cargo build`/`cargo test` sofort nutzen.
- **Betreiber der CI:** bekommt ein Gate, das Schichtverstöße und Qualitätsmängel erkennt.
- **Endnutzer:** erhält noch kein fachliches Ergebnis. Das einzige sichtbare Verhalten ist `photopersons --version` und eine verständliche Fehlermeldung bei falschem Aufruf.

## Umfang

- Cargo Workspace (Edition 2024) mit einem Crate je Schicht aus der Verfassung: CLI, Application, Domain sowie Adapter für Persistence, Vision und Infrastructure.
- Ports als Traits im Domain-Crate: Persistenzzugriff für den Bestand, Vision-Schnittstelle für Detektion und Embedding. Deklaration ohne Implementierung; aufgerufen wird in diesem Feature keiner.
- Typisierte TOML-Konfiguration mit Defaults, Pfadangabe beim Laden und Fehlermeldungen, die Datei und Feld benennen.
- `tracing` mit Text- und JSON-Ausgabe, Ausgabeziel stderr.
- CLI-Gerüst mit clap: `--version`, `--config <pfad>`, globales Log-Format, definiertes Verhalten bei unbekanntem Befehl.
- `sdd.config.yaml`: `thresholds.layers` und `touched_paths` auf die Crates beziehungsweise `Cargo.toml` setzen.
- README mit Build-, Test- und Konfigurationshinweisen.

## Nicht-Ziele

- Keine Bildverarbeitung, kein Modell, kein Tensor, keine Inferenz-Bibliothek als Abhängigkeit.
- Keine Datenbank, kein SQLite-Schema, keine Migrationen.
- Keine Pipeline-Unterbefehle (`scan`, `cluster`, `persons`, `clusters`, `assign-cluster`, `recognize`, `export`). Sie entstehen mit ihren Features; ein Platzhalter-Befehl wäre ein Stub.
- Keine WASI-Plugins und keine WIT-Dateien. Die Ports bereiten sie vor, mehr nicht.
- Keine Paketierung, keine Homebrew-Formula, kein `.deb`, kein AppImage.
- Keine Parallelisierung, kein `rayon`/`tokio`-Aufbau. Das gehört zu `photo-scan`.
- Keine Fachlogik in der Application-Schicht; sie bleibt in diesem Feature leer bis auf den Aufbau der Abhängigkeiten.

## Akzeptanzkriterien

- **AC-1** `cargo build --workspace` baut ohne Fehler; in der CI zusätzlich auf Linux, lokal auf macOS aarch64.
- **AC-2** Der Domain-Kern hängt an keiner Infrastruktur-Crate. Ein automatisierter Test über `cargo metadata` schlägt fehl, sobald der Domain-Kern eine Adapter-Crate oder eine Infrastruktur-Bibliothek (Datenbank, Inferenz, HTTP) als Abhängigkeit bekommt.
- **AC-3** Eine TOML-Konfiguration wird geladen und validiert. Ohne Datei gelten Defaults mit `enable_exif = false` und `backend = "auto"`. Eine ungültige Datei führt zu einer Fehlermeldung, die Dateipfad und betroffenes Feld nennt, und zu einem Exit-Code ungleich 0.
- **AC-4** `photopersons --version` gibt die Version aus. Ein unbekannter Befehl endet mit Exit-Code ungleich 0 und einer Meldung, die die gültigen Befehle nennt. `--config` überschreibt den Standardpfad.
- **AC-5** Log-Ausgabe erscheint standardmäßig als Text und auf Wunsch als JSON auf stderr. Strukturierte Felder enthalten keine Personendaten; ein Test prüft, dass weder Personennamen noch Embeddings in das Log geschrieben werden.
- **AC-6** `cargo clippy --workspace --all-targets -- -D warnings` und `cargo test --workspace --all-targets` sind grün.
- **AC-7** `thresholds.layers` in `sdd.config.yaml` bildet die Crates ab (`crates/*`), `touched_paths` nennt `Cargo.toml`. `sdd gate pre-implementation` bewertet eine Änderung über mehrere Schichten damit als prüfpflichtig.
