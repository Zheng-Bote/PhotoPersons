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

# Tech Spec — Härtung von CLI, Persistenz und Eingabeprüfung (`cli-security-hardening`)

Setzt das PRD `docs/prd/cli-security-hardening.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Keine neuen Ports, keine neuen Crates, keine neuen externen Abhängigkeiten. Die Härtung greift gezielt an den Systemgrenzen jeder Schicht:

```text
TOML-Datei ──► infrastructure::Config::validate (AC-3)
                    │
Fotodateien ──► adapter-scan::FsPhotoSource::load (AC-5: Typ- & Größenlimit)
                    │
Bildbytes   ──► adapter-vision::decode (AC-5: image::Limits)
                    │
ONNX-Modell ──► adapter-vision::{OnnxDetector, ArcFaceEmbedder} (AC-7: Größen- & Thread-Limit)
                    │
Tensoren    ──► adapter-vision::{retinaface, preprocess} (AC-4: NaN/Inf-Filter & total_cmp)
                    │
Bestand     ──► adapter-sqlite::SqlitePhotoRepository::open (AC-1: atomar 0600 + WAL/SHM)
                    │
Protokoll   ──► application::{ClusterService, EmbedService} (AC-2: kein Name/Pfad auf WARN)
                    │
Export      ──► cli::export (AC-6: atomares Tempfile + Rename, kein Symlink-Follow)
```

## Schnittstellen

Die öffentlichen Ports in `crates/domain` bleiben unverändert.

- **`crates/adapter-sqlite`:** `SqlitePhotoRepository::open` behält seine Signatur; intern wird unter `#[cfg(unix)]` eine Hilfsfunktion `ensure_private_db_file(path)` vor `Connection::open` und `harden_sidecars(path)` nach dem Initialisieren von `PRAGMA journal_mode = WAL` aufgerufen.
- **`crates/adapter-scan`:** Neue Konstante `pub const MAX_IMAGE_BYTES: u64 = 128 * 1024 * 1024;` (und intern eine testbare Hilfsfunktion `load_with_limit(path, max_bytes)`), die `ImageLoader::load` nutzt.
- **`crates/adapter-vision`:**
  - `decode`: explizite `image::Limits` (`max_image_width = Some(32_768)`, `max_image_height = Some(32_768)`, `max_alloc = Some(256 * 1024 * 1024)`).
  - `onnx.rs` / `arcface.rs`: `pub const MAX_MODEL_BYTES: u64 = 2 * 1024 * 1024 * 1024;` sowie gemeinsame Session-Konfiguration (z. B. `with_intra_threads` / `with_inter_threads` begrenzt auf verfügbare Kerne bzw. sinnvolle Obergrenze).
  - `retinaface.rs`: `decode()` verwirft nicht-endliche `confidence`, `locations` und `landmarks`; `non_maximum_suppression()` sortiert mit `f32::total_cmp`.
  - `preprocess.rs`: `Letterbox::to_image()` weist nicht-endliche Koordinaten explizit mit `VisionError::Inference` zurück.
- **`crates/infrastructure`:** `Config::validate` ergänzt die fehlenden Prüfungen (AC-3) und entfernt die tote Doppelprüfung von `clustering.threshold`.
- **`crates/application`:**
  - `ClusterService::report_orphans`: `tracing::warn!(person = %person.id, faces = person.face_count(), ...)` ohne `name`.
  - `EmbedService::run`: bei `Err(ScanError::Unreadable { reason, .. })` wird auf `WARN` ausschließlich `reason = %reason` geloggt; der Pfad verbleibt auf `DEBUG`.
- **`crates/cli`:** `export()` prüft via `std::fs::symlink_metadata(target)`, ob das Ziel ein Symlink ist (Ablehnung als `CliError::ExportTarget` bzw. `CliError::Path`), schreibt in eine temporäre Datei im selben Elternverzeichnis und ersetzt das Ziel atomar per `persist` / `rename`.

## Datenmodell

Keine Änderung am SQLite-Schema (`SCHEMA_VERSION` bleibt `6`).

### Dateirechte unter Unix (AC-1)

1. Wenn das Elternverzeichnis noch nicht existiert, wird es angelegt (falls neu erstellt: Modus `0700` über `DirBuilderExt::mode(0o700)`).
2. Existiert die DB-Datei noch nicht, wird sie vor `Connection::open` mit `OpenOptions::new().write(true).create_new(true).mode(0o600)` atomar erzeugt — es gibt zu keinem Zeitpunkt eine `0644`-Datei.
3. Existiert die DB-Datei bereits (z. B. Altbestand vor diesem Feature), werden ihre Rechte per `set_permissions(Permissions::from_mode(0o600))` verengt.
4. Nach `PRAGMA journal_mode = WAL` werden vorhandene Nebendateien (`<pfad>-wal`, `<pfad>-shm`) ebenfalls auf `0600` gesetzt.
5. `SqlitePhotoRepository::open_in_memory()` berührt das Dateisystem nicht.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `adapter-sqlite`: `ensure_private_db_file` (`0o600`) + `harden_sidecars` | `crates/adapter-sqlite/src/lib.rs`: `database_and_sidecars_have_mode_0600`, `existing_world_readable_db_is_tightened_to_0600` |
| AC-2 | `application`: `ClusterService::report_orphans` ohne `name`, `EmbedService` trennt `reason` und `path` | `crates/application/tests/cluster.rs`: `orphan_warning_omits_person_name`; `crates/application/tests/embed.rs`: `unreadable_photo_warning_omits_path` |
| AC-3 | `infrastructure/config.rs`: vollständige `Detector`-/`Embedding`-Validierung | `crates/infrastructure/src/config.rs`: `invalid_detector_and_embedding_bounds_are_rejected` |
| AC-4 | `adapter-vision`: `is_finite()`-Filter in `retinaface::decode` & `Letterbox::to_image`, `f32::total_cmp` in NMS | `crates/adapter-vision/src/retinaface.rs`: `nan_confidence_and_offsets_do_not_panic_or_match`; `crates/adapter-vision/src/preprocess.rs`: `nan_box_is_rejected` |
| AC-5 | `adapter-scan`: Metadaten- & Größenprüfung in `ImageLoader::load`; `adapter-vision/decode.rs`: explizite `image::Limits` | `crates/adapter-scan/src/lib.rs`: `oversized_and_non_regular_files_are_rejected`; `crates/adapter-vision/src/decode.rs`: `oversized_image_dimensions_are_rejected` |
| AC-6 | `cli`: Symlink-Prüfung (`symlink_metadata`) + atomares Schreiben über Tempdatei im Zielverzeichnis | `crates/cli/tests/cli.rs`: `export_writes_atomically_and_rejects_symlinks` |
| AC-7 | `adapter-vision`: `MAX_MODEL_BYTES`-Prüfung vor `commit_from_file` + Thread-Konfiguration in gemeinsamer Session-Hilfsfunktion | `crates/adapter-vision/tests/detect.rs`: `oversized_model_file_is_rejected_and_threads_are_bounded` |

## Sicherheit

- **Biometrische Daten (Security 2):** `0600` ohne TOCTOU-Fenster beim Erstellen; Altbestände werden beim nächsten Öffnen automatisch nachgehärtet.
- **Datenschutz im Log (Security 3):** Kein `person.name` und kein Fotopfad mehr auf `INFO`/`WARN`. `--verbose` (`DEBUG`) bleibt für die Fehlersuche verfügbar.
- **Untrusted Input (Security 6):** Kein `div_ceil(0)`-Panic aus TOML, kein `sort_by`-Panic auf `NaN`-Tensoren, kein unbegrenztes Einlesen beliebiger Dateien oder Dekompressionsbomben.
- **Export-Integrität (Security 5):** Kein Überschreiben fremder Dateien über Symlinks am Exportpfad; keine halben Exportdateien bei Abbruch.
- **Keine `unsafe`-Ausnahmen:** Alle Unix-Rechte nutzen ausschließlich sichere Standardbibliothek-Traits (`std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt}`).

## Offene Punkte

- **Wanduhrzeit-Timeout für ONNX-Inferenz:** `ort` 2.0.0-rc.15 bietet für synchrone `Session::run`-Aufrufe keinen eingebauten Abbruch-Timer. Eine echte Zeitgrenze (z. B. über isolierten Worker-Prozess oder Abbruch-Signal) wäre eine Architekturentscheidung und erfordert ggf. einen eigenen ADR.
- **`ALLOWED_FIELDS` in `infrastructure/logging.rs`:** Nach Klärung von AC-2 ist im Folge-Feature `cli-clean-code-ci` zu entscheiden, ob `ALLOWED_FIELDS` als echter `tracing`-Layer durchgesetzt oder durch gezielte Privacy-Tests abgelöst wird.
