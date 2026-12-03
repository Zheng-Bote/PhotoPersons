---
feature: cli-pipeline-correctness
status: accepted
archive-after:
---

# Plan — Korrektheit, Inkrementalität und Durchsatz der CLI-Pipeline (`cli-pipeline-correctness`)

Reihenfolge der Umsetzung: Ports & Domain zuerst, dann Adapter, Application und CLI; Tests je Kriterium direkt mitführen.

## Tasks

- [x] AC-1 SQLite-Migration v6 → v7 (`photo_detections`) in `crates/adapter-sqlite` und `scanned`-Tracking in `crates/adapter-persistence` umsetzen sowie Migrations- und 0-Gesichter-Tests ergänzen.
- [x] AC-2 Doppelzählung von `changed` + `failed` in `ScanService` beheben und Regressionstest in `crates/application/tests/scan.rs` ergänzen.
- [x] AC-3 `PhotoRepository::save_scan_batch` (Default + SQLite-Batch-Transaktion), Chunking in `ScanService` und `entry.file_type().is_dir()` in `crates/adapter-scan` umsetzen und testen.
- [x] AC-4 `Embedding::{with_dimensions, normalized_with_dimensions, from_stored}` in `crates/domain`, Dimensions-Guard in `cosine_distance` sowie Anbindung in `ArcFaceEmbedder` und `adapter-sqlite::unpack_embedding` umsetzen und testen.
- [x] AC-5 `effective_embedding_model(config)` in `crates/cli` einführen, in `cluster()` und `recognize()` verwenden und gegen `select_embedder()` testen.
- [x] AC-6 `FaceEmbedder::embed_batch` am Port ergänzen, in `ArcFaceEmbedder` (1× Decode) und `EmbedService` verdrahten sowie Anker-Caching in `OnnxDetector` umsetzen und testen.
- [x] AC-7 `StorageError::NotFound` → `PersonError::UnknownPerson`, `DetectError::Vision`, `EmbedError::Vision` und `HashMap` mit deterministischem Tie-Breaking in `domain::recognize` umsetzen und testen.
- [x] AC-1 AC-2 AC-3 AC-4 AC-5 AC-6 AC-7 Gesamtprüfung ausführen: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --all-targets`, `sdd lint` und `sdd gate pre-merge`.
