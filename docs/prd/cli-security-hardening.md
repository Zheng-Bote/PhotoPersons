---
feature: cli-security-hardening
status: accepted
archive-after:
touches:
  - crates/adapter-sqlite/**
  - crates/adapter-scan/**
  - crates/adapter-vision/**
  - crates/application/**
  - crates/infrastructure/**
  - crates/cli/**
  - docs/prd/**
  - docs/design/**
  - docs/plans/**
  - docs/notes/**
---

# PRD — Härtung von CLI, Persistenz und Eingabeprüfung (`cli-security-hardening`)

## Problem

Die Sicherheits- und Code-Analyse vom 2026-12-03 hat konkrete Lücken in den Kern- und CLI-Schichten aufgedeckt, die teils direkt gegen bindende Regeln aus `constitution.md` verstoßen:

1. **Biometrische Datenbank ohne `0600` (Security 2):** `SqlitePhotoRepository::open` legt die SQLite-Datei (inkl. `-wal`/`-shm`) mit der Standard-Umask (typisch `0644`) an. Sowohl `constitution.md` als auch `docs/arc42.md` setzen `0600` voraus, im Code existiert jedoch kein Setzen von Dateirechten.
2. **Personennamen und Fotopfade im Standard-Log (Security 3):** `ClusterService::report_orphans` loggt `name = %person.name` auf `WARN`-Level. `EmbedService` loggt `reason = %error` auf `WARN`, wobei `ScanError::Unreadable` über `Display` den vollständigen Fotopfad ausgibt.
3. **Lückenhafte Konfigurations- und Eingabeprüfung (Security 6, Architektur 7):** `Config::validate` prüft weder `detector.strides` auf `0` (führt zu Panic bei `div_ceil(0)`), noch `aspect_ratios <= 0`, noch `is_finite()` auf `std`/`mean`/`min_sizes`/`variance`, noch Obergrenzen für Tensorgrößen. `ImageLoader::load` liest Dateien ohne Größenlimit per `std::fs::read`, und `decode()` setzt keine expliziten `image::Limits`.
4. **Unbehandelte `NaN`/`Inf`-Ausgaben aus ONNX-Modellen (Security 6):** `retinaface::decode` lässt `NaN`-Konfidenzen durch (`NaN < threshold` ist `false`), `non_maximum_suppression` sortiert mit `partial_cmp` ohne Totalordnung (Panic-Risiko), und `Letterbox::to_image` filtert nicht-endliche Boxen nicht aus.
5. **Nicht-atomarer Export & Symlink-Risiko (Security 5):** `photopersons export` schreibt direkt via `std::fs::write` — bei Abbruch entsteht eine abgeschnittene Datei, und ein Symlink am Zielpfad wird überschrieben.
6. **Unbegrenzte Ressourcen bei ONNX-Modellen (Security 7):** `OnnxDetector` und `ArcFaceEmbedder` prüfen keine Modell-Dateigröße vor dem Laden und begrenzen die Thread-Nutzung der ONNX-Runtime-Session nicht explizit.

Priorität hat ausdrücklich das CLI-Tool mit seiner lokalen Pipeline; die WASI-Plugin-Sandbox wird in einem separaten Folge-Feature (`wasm-sandbox-hardening`) gehärtet.

## Ziel

Das CLI-Tool und alle direkt angebundenen Adapter (SQLite, Scan, Vision, Infrastructure, Application) erfüllen die Verfassungsregeln Security 2, 3, 5, 6 und 7 belastbar und automatisiert geprüft:

- Biometrische Datenbankdateien entstehen atomar mit `0600` (Unix).
- Standard-Logs (`INFO`/`WARN`) enthalten weder Personennamen noch Fotopfade.
- Manipulierte Konfigurationen, Bilddateien und Modellausgaben führen zu klaren, typisierten Fehlern statt zu Panics oder OOM.
- Exporte werden atomar und ohne Symlink-Verfolgung geschrieben.

## Nutzer

- **Betreiber auf Mehrbenutzer-Systemen (macOS/Linux):** Biometrische Embeddings sind vor lokalem Fremdzugriff geschützt (`0600`) und tauchen nicht in Logdateien auf.
- **Nutzer mit großen, heterogenen Fotoarchiven:** Beschädigte Bilder, manipulierte Dateien oder fehlerhafte Konfigurationen brechen den Prozess nicht mit Panic oder OOM ab, sondern liefern verständliche Fehlermeldungen.

## Umfang

- Atomare Dateirechte `0600` für SQLite-Datenbankdatei sowie Härtung von `-wal`/`-shm` und ggf. neu angelegtem Elternverzeichnis (`0700`) in `crates/adapter-sqlite`.
- Entfernung von `name` aus `ClusterService::report_orphans` (`WARN`) sowie pfadfreies `WARN`-Logging bei `ScanError::Unreadable` in `EmbedService`; Bereinigung der dokumentierten Log-Feldregeln.
- Vollständige Validierung in `crates/infrastructure/src/config.rs` (inkl. Entfernung der doppelten `clustering.threshold`-Prüfung).
- `NaN`/`Inf`-Absicherung in `crates/adapter-vision` (`retinaface.rs`, `preprocess.rs`), explizite `image::Limits` in `decode.rs` und Dateigrößen-/Dateityp-Limit in `crates/adapter-scan`.
- Atomares Schreiben ohne Symlink-Follow für `photopersons export` in `crates/cli`.
- Modell-Dateigrößen-Obergrenze und explizite Thread-Begrenzung in `OnnxDetector` und `ArcFaceEmbedder`.
- Automatisierte Tests für jedes Akzeptanzkriterium.

## Nicht-Ziele

- **Keine Änderungen an `crates/adapter-plugin` oder den Beispiel-Plugins.** Die WASI-Sandbox-Härtung folgt als eigenes Feature (`wasm-sandbox-hardening`) nach den CLI-Features.
- **Kein Wanduhrzeit-Timeout für ONNX-Inferenz.** ONNX Runtime bietet im verwendeten `ort`-Crate keinen portablen synchronen Abbruch-Hook; ein Prozess- oder Thread-Timeout erfordert einen eigenen ADR (analog ADR 0002).
- **Keine Schema-Migration und keine Änderungen an Erkennungs- oder Clustering-Algorithmen.** Funktionale Pipeline-Korrekturen (`detect` bei 0 Gesichtern, Batch-Scan, konfigurierbare Embedding-Dimensionen) liegen im separaten Feature `cli-pipeline-correctness`.
- **Keine Änderung an der Verfassung.** Alle Maßnahmen setzen bestehende Regeln aus `constitution.md` um.

## Akzeptanzkriterien

- **AC-1** Unter Unix legt `SqlitePhotoRepository::open` eine neue Datenbankdatei atomar mit Dateirechten `0600` an, verengt bestehende Datenbankdateien auf `0600` und sichert vorhandene `-wal`/`-shm`-Nebendateien ebenfalls auf `0600`.
- **AC-2** Im Standard-Log (`INFO`/`WARN`, ohne `--verbose`) erscheinen weder Personennamen noch Foto-Dateipfade: `ClusterService::report_orphans` loggt auf `WARN` nur Kennung und Gesichtszahl, und `EmbedService` gibt bei `ScanError::Unreadable` auf `WARN` nur die technische Ursache ohne Pfad aus.
- **AC-3** `Config::validate` lehnt `detector.strides` mit `0`, `detector.aspect_ratios <= 0` oder nicht-endlich, nicht-endliche Werte in `detector.std`, `detector.min_sizes`, `detector.variance`, `embedding.mean` und `embedding.std` sowie übergroße Werte (`detector.size > 4096`, `embedding.size > 1024`, `embedding.dimensions > 4096`) mit Feldnamen ab.
- **AC-4** Nicht-endliche Werte (`NaN`, `Inf`) in Konfidenzen, Box-Offsets oder Landmarken führen in `retinaface::decode`, `non_maximum_suppression` und `Letterbox::to_image` zu keinem Panic und keinem falschen Treffer.
- **AC-5** `FsPhotoSource::load` lehnt Dateien über der Größenobergrenze (128 MiB) sowie Nicht-reguläre Dateien mit `ScanError::Unreadable` ab; `adapter_vision::decode` wendet explizite `image::Limits` an und lehnt zu große Abmessungen/Allokationen mit `VisionError::Inference` ab.
- **AC-6** `photopersons export <ziel>` schreibt über eine temporäre Datei im Zielverzeichnis und benennt atomar um; ein Symlink am Zielpfad wird mit einem Fehler abgelehnt, ohne das Symlink-Ziel zu verändern.
- **AC-7** `OnnxDetector::load` und `ArcFaceEmbedder::load` lehnen Modelldateien oberhalb der Größenobergrenze (2 GiB) mit `VisionError::ModelUnavailable` ab und konfigurieren eine explizite Thread-Obergrenze für die ONNX-Runtime-Session.

## Abgleich mit der Verfassung

- **Security 2:** Durch AC-1 erstmals technisch erfüllt und automatisiert getestet.
- **Security 3:** Durch AC-2 wird das Durchsickern von Personennamen und Dateipfaden im Standard-Log geschlossen.
- **Security 5:** Durch AC-6 bleiben Exportziele atomar und Symlinks unberührt; Fotoquellen bleiben rein lesend.
- **Security 6 & 7:** Durch AC-3, AC-4, AC-5 und AC-7 werden untrusted Eingaben (TOML, Bilder, ONNX-Tensoren, Modelldateien) wirksam begrenzt.
- **Architektur 1, 2, 7 & Strikte Regeln 1, 2, 5:** Kein `unsafe`, keine neuen externen Abhängigkeiten, alle Schichtgrenzen bleiben gewahrt.
