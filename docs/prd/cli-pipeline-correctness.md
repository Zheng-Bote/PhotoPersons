---
feature: cli-pipeline-correctness
status: accepted
archive-after:
touches:
  - crates/domain/**
  - crates/application/**
  - crates/adapter-sqlite/**
  - crates/adapter-persistence/**
  - crates/adapter-scan/**
  - crates/adapter-vision/**
  - crates/cli/**
  - docs/prd/**
  - docs/design/**
  - docs/plans/**
  - docs/notes/**
---

# PRD — Korrektheit, Inkrementalität und Durchsatz der CLI-Pipeline (`cli-pipeline-correctness`)

## Problem

Die Code- und Architekturanalyse vom 2026-12-03 hat konkrete Korrektheits-, Inkrementalitäts- und Durchsatzfehler in der lokalen CLI-Pipeline offengelegt:

1. **Gesichtslose Fotos brechen die `detect`-Inkrementalität:** `photos_without_faces` prüft nur `NOT EXISTS (SELECT 1 FROM faces WHERE photo_id = p.id AND model = ?1)`. Ein Foto ohne Gesichter (z. B. Landschaft, Dokument) hinterlässt keine Zeile und wird bei jedem weiteren `detect`-Lauf erneut geladen, dekodiert und durch das Modell geschickt.
2. **Doppelzählung & fehlende Batch-Wiederaufsetzbarkeit beim Scan:** `ScanService` erhöht `summary.changed` bereits *vor* dem Hashen; scheitert das Hashen dieser Datei, wird zusätzlich `summary.failed` gezählt — `ScanSummary::is_consistent()` wird verletzt. Außerdem hasht `ScanService` erst alle Kandidaten im Speicher, bevor eine einzige Zeile in SQLite geschrieben wird (und jede Datei einzeln ohne Batch-Transaktion).
3. **Hartkodierte Embedding-Dimension (`512`) & Modellnamen-Bruch:** `domain::Embedding::new` lehnt jede Dimension != 512 ab, obwohl `[embedding] dimensions` konfigurierbar ist (Verfassung Architektur 4). Zudem nutzen `cluster` und `recognize` fest `config.models.embedding` und finden bei einem konfigurierten Embedding-Plugin keine Vektoren.
4. **Unnötige Mehrfacharbeit in Vision & Recognition:** `EmbedService` dekodiert ein Foto mit $k$ Gesichtern $k$-mal neu; `OnnxDetector::detect_decoded` erzeugt bei jedem Bild alle 16.800 Anker neu; `domain::recognize` sucht Personen pro Referenz linear in einem `Vec`.
5. **Fehlklassifizierte Fehler:** `DetectService` und `EmbedService` mappen `VisionError::ModelUnavailable` auf `StorageError::Unavailable`; `PersonError::UnknownPerson` ist ungenutzt, weil SQLite bei fehlender Person `StorageError::Unavailable` liefert.

## Ziel

Die CLI-Pipeline arbeitet auch bei Beständen über 100.000 Fotos echt inkrementell, chunkweise wiederaufsetzbar, durchsatzstark und mit konsistenten Modellnamen, Dimensionen und Fehlertypen.

## Nutzer

- **Betreiber großer Fotobestände (> 100.000 Fotos):** Gesichtslose Fotos werden nicht wiederholt inferiert, unterbrochene Scans sichern ihren Fortschritt chunkweise in Transaktionen, Gruppenfotos werden nur einmal dekodiert.
- **Nutzer alternativer Embedding-Modelle oder Embedding-Plugins:** Konfigurierte Dimensionen werden durchgängig unterstützt, und `embed`, `cluster` und `recognize` arbeiten auf demselben effektiven Modellnamen.

## Umfang

- SQLite-Schema v7 (`photo_detections`) inkl. verlustfreier Migration v6 → v7 und Unterstützung im `InMemoryPhotoRepository`.
- Korrektur der `ScanSummary`-Zählung, Chunk-weises Hashen + `PhotoRepository::save_scan_batch` (Batch-Transaktion in SQLite), `entry.file_type().is_dir()` in `adapter-scan`.
- Konfigurierbare Embedding-Dimensionen in `domain::Embedding`, `ArcFaceEmbedder` und `adapter-sqlite` (rückwärtskompatibel zum 512-Default).
- Zentrale Funktion `effective_embedding_model(config)` im CLI für `embed`, `cluster` und `recognize`.
- `FaceEmbedder::embed_batch` (1× Dekodierung je Foto in `ArcFaceEmbedder` & `EmbedService`) und gecachte Anker in `OnnxDetector`.
- Eigene `Vision`-Fehlervarianten in `DetectError` und `EmbedError`, `StorageError::NotFound` → `PersonError::UnknownPerson` und `HashMap` mit deterministischem Tie-Breaking in `domain::recognize`.

## Nicht-Ziele

- **Keine Änderung an `crates/adapter-plugin` oder der WASM-Sandbox.** Folgt in `wasm-sandbox-hardening`.
- **Keine Änderung der Clustering-Verfahren.** DBSCAN und HDBSCAN bleiben $O(N^2)$ ohne ANN-Index.
- **Keine Datei-Zerlegung von `adapter-sqlite` und keine CI-Änderungen.** Folgen in `cli-clean-code-ci`.
- **Keine Änderung an der Verfassung.**

## Akzeptanzkriterien

- **AC-1** SQLite-Schema v7 führt `photo_detections(photo_id, model, scanned_at)` ein (verlustfreie Migration von v6 inkl. Übernahme bereits untersuchter Fotos aus `faces`); ein Foto mit 0 erkannten Gesichtern wird beim zweiten `detect`-Lauf übersprungen.
- **AC-2** `ScanSummary::is_consistent()` gilt auch dann, wenn das Hashen einer geänderten Datei scheitert (`changed` wird erst nach erfolgreichem Hash gezählt).
- **AC-3** `ScanService` verarbeitet Kandidaten in Chunks und persistiert jeden Chunk über `PhotoRepository::save_scan_batch` (in SQLite als eine Transaktion); `is_hidden` in `adapter-scan` prüft über `entry.file_type().is_dir()`.
- **AC-4** `Embedding` unterstützt konfigurierbare positive Dimensionen (`with_dimensions`, `normalized_with_dimensions`, `from_stored`), `cosine_distance` liefert bei abweichender Dimension den Maximalabstand `2.0`, und `ArcFaceEmbedder` sowie `adapter-sqlite` tragen die konfigurierte Dimension durchgängig.
- **AC-5** `photopersons cluster` und `photopersons recognize` lösen den effektiven Embedding-Modellnamen über dieselbe zentrale Funktion (`effective_embedding_model`) auf wie `embed` (inkl. `[plugins] embedding` / `embedding_model`).
- **AC-6** `EmbedService` nutzt `FaceEmbedder::embed_batch`, sodass `ArcFaceEmbedder` ein Foto mit mehreren Gesichtern genau einmal dekodiert; `OnnxDetector` berechnet seine Anker einmal beim Laden statt je Bild.
- **AC-7** `DetectError` und `EmbedError` melden `VisionError::ModelUnavailable` über eine eigene `Vision`-Variante statt als `StorageError`; fehlende Personen liefern `StorageError::NotFound` bzw. `PersonError::UnknownPerson`; `domain::recognize` nutzt eine `HashMap` mit deterministischem Tie-Breaking.

## Abgleich mit der Verfassung

- **Architektur 1, 2, 3, 4, 6:** Ports bleiben stabil und erweiterbar (Default-Methoden auf Traits); konfigurierbare Embedding-Dimensionen erfüllen Architektur 4 vollständig; SQLite bleibt einzige DB (Migration v7).
- **Strikte Regel 8 (Inkrementalität, Wiederaufsetzbarkeit, Batchfähigkeit, > 100.000 Fotos):** Durch AC-1, AC-3 und AC-6 gezielt gestärkt.
- **Strikte Regeln 1, 2, 5:** Reines Rust 2024 ohne `unsafe`, automatisierte Tests je Kriterium.
