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

# Tech Spec — Korrektheit, Inkrementalität und Durchsatz der CLI-Pipeline (`cli-pipeline-correctness`)

Setzt das PRD `docs/prd/cli-pipeline-correctness.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Alle Erweiterungen an Ports nutzen **Default-Implementierungen** auf bestehenden Traits (`PhotoRepository::save_scan_batch`, `FaceEmbedder::embed_batch`), damit bestehende Testdoppel und Adapter ohne Bruch weiterlaufen und konkrete Adapter (SQLite, ArcFace) gezielt optimieren können.

```text
ScanService (Chunks à 256)
   ├── PhotoSource::hash_all(chunk)
   └── PhotoRepository::save_scan_batch(batch) ──► SQLite: 1 Transaktion/Chunk (AC-2, AC-3)

DetectService
   ├── FaceStore::photos_without_faces(model) ──► NOT EXISTS photo_detections (AC-1)
   ├── OnnxDetector (gecachte Anker) ──► DetectError::Vision (AC-6, AC-7)
   └── FaceStore::save_faces(photo, model, faces) ──► upsert photo_detections (auch bei 0)

EmbedService
   └── FaceEmbedder::embed_batch(image, faces)
          └── ArcFaceEmbedder: 1× decode(), N× align + infer (AC-4, AC-6, AC-7)

CLI (embed / cluster / recognize)
   └── effective_embedding_model(config) ──► einheitlicher Modellname (AC-5)
```

## Schnittstellen

- **`crates/domain/src/embedding.rs` (AC-4):**
  - `Embedding::with_dimensions(values: Vec<f32>, expected: usize, model: ModelName) -> Result<Self, DomainError>`
  - `Embedding::normalized_with_dimensions(values: Vec<f32>, expected: usize, model: ModelName) -> Result<Self, DomainError>`
  - `Embedding::from_stored(values: Vec<f32>, model: ModelName) -> Result<Self, DomainError>`
  - `Embedding::new` und `Embedding::normalized` bleiben unverändert als 512-Default-Wrapper.
  - `cosine_distance(left, right)`: liefert `2.0`, wenn `left.values().len() != right.values().len()`.
- **`crates/domain/src/ports.rs` (AC-3, AC-6):**
  - `ScanBatchEntry { pub file: SourceFile, pub digest: Sha256Digest, pub known_path: bool }` und `ScanBatchOutcome { pub added: u64, pub changed: u64, pub duplicates: u64 }`.
  - `PhotoRepository::save_scan_batch(&self, entries: &[ScanBatchEntry]) -> Result<ScanBatchOutcome, StorageError>` (Default-Impl über `find_by_digest`/`upsert_photo`/`save_file`; SQLite-Override als eine Transaktion).
  - `FaceEmbedder::embed_batch(&self, image: ImageRef<'_>, faces: &[DetectedFace]) -> Vec<Result<Embedding, VisionError>>` (Default-Impl ruft `embed` je Gesicht; `ArcFaceEmbedder`-Override dekodiert einmal).
- **`crates/domain/src/error.rs` (AC-7):**
  - Neue Variante `StorageError::NotFound(String)`.
- **`crates/application` (AC-2, AC-3, AC-6, AC-7):**
  - `ScanService`: `pub const DEFAULT_CHUNK_SIZE: usize = 256;` und `pub const fn with_chunk_size(mut self, size: usize) -> Self`; `changed` wird erst im `Hashed`-Pfad gezählt.
  - `DetectError::Vision(VisionError)` und `EmbedError::Vision(VisionError)`.
  - `PersonService::rename` / `merge`: bildet `StorageError::NotFound(_)` auf `PersonError::UnknownPerson(...)` ab.
- **`crates/cli/src/lib.rs` (AC-5):**
  - `pub fn effective_embedding_model(config: &Config) -> Result<ModelName, CliError>` — identische Namensbildung wie `WasmEmbedder::load` (`"{stem}+{label}"` bzw. `"{stem}"`), sonst `config.models.embedding`. Verwendet in `cluster()` und `recognize()`.

## Datenmodell

### SQLite-Migration v6 → v7 (AC-1)

`SCHEMA_VERSION` steigt von `6` auf `7`:

```sql
BEGIN;
CREATE TABLE IF NOT EXISTS photo_detections (
    photo_id   INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    model      TEXT    NOT NULL,
    scanned_at INTEGER NOT NULL,
    PRIMARY KEY (photo_id, model)
);
INSERT OR IGNORE INTO photo_detections (photo_id, model, scanned_at)
SELECT DISTINCT photo_id, model, MAX(created_at)
  FROM faces
 GROUP BY photo_id, model;
PRAGMA user_version = 7;
COMMIT;
```

- `save_faces` schreibt in derselben Transaktion `INSERT INTO photo_detections ... ON CONFLICT(photo_id, model) DO UPDATE SET scanned_at = excluded.scanned_at`, auch wenn `faces.is_empty()`.
- `photos_without_faces` filtert `NOT EXISTS (SELECT 1 FROM photo_detections d WHERE d.photo_id = p.id AND d.model = ?1) AND NOT EXISTS (SELECT 1 FROM faces known WHERE known.photo_id = p.id AND known.model = ?1)`.
- `InMemoryPhotoRepository` führt ein `BTreeSet<(PhotoId, ModelName)>` für untersuchte Fotos nach.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `adapter-sqlite` Migration v7 + `photo_detections`; `adapter-persistence` `scanned`-Menge | `crates/adapter-sqlite/src/lib.rs`: `schema_seven_migrates_and_skips_zero_face_photos`; `crates/adapter-persistence/src/lib.rs`: `zero_face_photo_is_not_reprocessed` |
| AC-2 | `application/src/scan.rs`: `changed` nur nach erfolgreichem Hash | `crates/application/tests/scan.rs`: `failed_rehash_of_changed_file_keeps_summary_consistent` |
| AC-3 | `PhotoRepository::save_scan_batch` + Chunking in `ScanService` + `entry.file_type().is_dir()` in `adapter-scan` | `crates/application/tests/scan.rs`: `scan_processes_and_persists_in_chunks`; `crates/adapter-sqlite/src/lib.rs`: `save_scan_batch_commits_atomically` |
| AC-4 | `domain::Embedding::{with_dimensions, normalized_with_dimensions, from_stored}`, `cosine_distance`, `ArcFaceEmbedder`, `adapter-sqlite::unpack_embedding` | `crates/domain/src/embedding.rs`: `custom_dimensions_are_supported_and_validated`; `crates/adapter-sqlite/src/lib.rs`: `embeddings_with_custom_dimensions_round_trip` |
| AC-5 | `cli::effective_embedding_model` in `cluster()` und `recognize()` | `crates/cli/tests/embedding_plugin.rs`: `effective_embedding_model_matches_selected_embedder` |
| AC-6 | `FaceEmbedder::embed_batch` + `ArcFaceEmbedder` (1× Decode) + `OnnxDetector.anchors` Cache | `crates/application/tests/embed.rs`: `embed_service_uses_batch_per_photo`; `crates/adapter-vision/tests/embed.rs`: `embed_batch_decodes_multi_face_photo_once`; `crates/adapter-vision/tests/detect.rs`: `detector_caches_anchors_on_load` |
| AC-7 | `DetectError::Vision`, `EmbedError::Vision`, `StorageError::NotFound` → `PersonError::UnknownPerson`, `HashMap` in `domain::recognize` | `crates/application/tests/person.rs`: `rename_and_merge_unknown_person_return_unknown_person`; `crates/application/tests/embed.rs`: `model_unavailable_returns_vision_error`; `crates/domain/src/recognition.rs`: `tie_breaking_is_deterministic_with_hashmap` |

## Sicherheit

- Keine Lockerung bestehender Sicherheitsregeln: `0600`-DB, Log-Datenschutz und Eingabe-Limits aus `cli-security-hardening` bleiben unverändert wirksam.
- `is_hidden` über `entry.file_type().is_dir()` vermeidet Symlink-Verfolgung beim Prüfen versteckter Verzeichnisse (Verfassung Security 5).
- Deterministisches Tie-Breaking nach `PersonId` in `domain::recognize` verhindert nicht-deterministische Zuordnungen durch `HashMap`-Randomisierung.

## Offene Punkte

- `WasmEmbedder::accept` (in `crates/adapter-plugin`) wird im späteren WASM-Paket (`wasm-sandbox-hardening`) ebenfalls auf `Embedding::with_dimensions` umgestellt, damit auch Embedding-Plugins beliebige Dimensionen jenseits von 512 nutzen können.
