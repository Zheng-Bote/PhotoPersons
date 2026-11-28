---
feature: workspace-scaffold
status: implemented
archive-after:
touches:
  - Cargo.toml
  - crates/**
  - sdd.config.yaml
---

# Tech Spec — Workspace-Grundgerüst (`workspace-scaffold`)

Setzt das PRD `docs/prd/workspace-scaffold.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Fünf Crates in einem Cargo Workspace (Edition 2024), Abhängigkeiten ausschließlich nach innen:

```text
crates/cli ─────────► application ─────► domain
     │                   ▲                 ▲
     └──► infrastructure │                 │
                          └── adapter-persistence
```

- `domain` — Kennungen (`PhotoId`, `PersonId`, `FaceId`), Wertobjekte (`PhotoPath`, `Sha256Digest`, `FaceBox`, `Embedding`, `ModelName`), Fehler und Ports. Keine Abhängigkeit außer `std`.
- `application` — `Application` hält die Ports als `Arc<dyn …>` und stellt sie zusammen. Keine Fachlogik der Pipeline; sie kommt mit ihren Features.
- `infrastructure` — `config` (Serde + toml) und `logging` (tracing). Kennt den Kern nicht.
- `adapter-persistence` — `InMemoryPhotoRepository` implementiert `PhotoRepository`. Flüchtig, aber vollständig: Duplikaterkennung über die Prüfsumme, fortlaufende Kennungen.
- `cli` — clap-Parser, verdrahtet Infrastruktur und Anwendung, gibt Ergebnisse auf stdout, Logs auf stderr aus.

Der Kern kennt keine Infrastruktur, die Adapter kennen den Kern. Wer die Richtung umdreht, bekommt einen roten Test (`crates/domain/tests/arch.rs`), nicht nur einen Review-Kommentar.

## Schnittstellen

**Ports** (`domain::ports`):

- `PhotoRepository` — `insert`, `find_by_digest`, `count`, `is_empty` (Default über `count`). Fehler: `StorageError::{Conflict, Unavailable}`.
- `FaceDetector` — `detect(ImageRef) -> Vec<DetectedFace>`, `model_name`. Fehler: `VisionError`.
- `FaceEmbedder` — `embed(ImageRef, &DetectedFace) -> Embedding`, `model_name`.

`ImageRef<'a>` borgt Bytes und Format; `ImageFormat` deckt JPG, PNG, WebP, HEIF/HEIC, TIFF und AVIF ab. Ein Bild wird damit ohne Kopie durch die Pipeline gereicht.

**CLI:**

```text
photopersons [--config <PFAD>] [--log-format text|json] [--version]
```

Ohne Unterbefehl werden Logging und Konfiguration aufgesetzt und das wirksame Backend gemeldet. Pipeline-Unterbefehle fehlen bewusst; ein leerer Befehl wäre ein Stub.

**Konfiguration:** TOML mit den Abschnitten `database`, `models`, `inference`, `metadata`, `clustering`; alle optional, `deny_unknown_fields`. Defaults: `photopersons.db`, `retinaface.onnx`, `arcface.onnx`, `backend = auto`, `enable_exif = false`, `method = hdbscan`, `threshold = 0.45`.

**Logging:** `tracing_subscriber` mit `EnvFilter` (`RUST_LOG`, sonst `info`), Ausgabe auf stderr, `text` oder `json`, ohne ANSI. Die Feldliste `ALLOWED_FIELDS` ist auf `photo_id`, `face_id`, `count` beschränkt.

## Datenmodell

Noch keine Persistenz. Der Kern hält die Formen fest, die später in SQLite liegen:

- `PhotoRecord { path: PhotoPath, digest: Sha256Digest, size_bytes: u64 }` — der Schlüssel für die Duplikaterkennung ist die Prüfsumme, nicht der Pfad.
- `Embedding { values: Vec<f32>, model: ModelName }` — 512 Dimensionen, endliche Werte, Modellkennung mitgeführt, damit Vektoren verschiedener Modelle nicht vermischt werden.
- `FaceBox { x, y, width, height }` — nicht-leere Fläche; `DetectedFace` ergänzt die Zuversicht.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | Workspace mit fünf Crates, CI-Job `rust` auf ubuntu-latest und macos-latest | `crates/cli/tests/cli.rs::version_is_reported`, CI-Job `rust` |
| AC-2 | `domain` ohne Abhängigkeiten, Ports als Traits; `arch.rs` liest `cargo tree` und lehnt Adapter-Crates sowie Infrastruktur-Bibliotheken ab | `crates/domain/tests/arch.rs::domain_stays_free_of_infrastructure`, `application_does_not_depend_on_adapters` |
| AC-3 | `Config::load` liest, `from_toml_str` parst mit `deny_unknown_fields`, `validate` prüft Pfade, Modellnamen und Schwellwert; `ConfigError` trägt Pfad und Feld | `config::tests::{defaults_are_safe, valid_file_is_loaded, invalid_value_names_file_and_field, unknown_field_names_the_field, missing_file_names_the_path}` |
| AC-4 | clap-Parser mit `--config`, `--log-format`, `--version`; `CliError` endet mit `ExitCode::FAILURE`, clap mit Usage-Meldung | `crates/cli/tests/cli.rs::{defaults_are_reported, unknown_command_fails_with_usage, missing_config_file_is_reported, config_file_overrides_defaults}` |
| AC-5 | `logging::subscriber` mit Text- oder JSON-Format auf stderr, `ALLOWED_FIELDS` als Freigabeliste | `logging::tests::{text_format_writes_readable_line, json_format_writes_json_object, logged_fields_are_allowlisted, unknown_format_is_rejected}`, `crates/cli/tests/cli.rs::{log_format_switches_between_text_and_json, log_does_not_leak_person_data}` |
| AC-6 | Clippy mit `-D warnings` und `pedantic`, rustfmt; CI-Job `rust` führt beide vor den Tests aus | `crates/cli/tests/quality.rs::{clippy_denies_warnings, sources_are_formatted}` |
| AC-7 | `sdd.config.yaml`: fünf Layer-Globs, `touched_paths` für `Cargo.toml`/`Cargo.lock`, `tests.include` für Rust | `crates/domain/tests/arch.rs::sdd_layer_threshold_covers_the_crates` |

## Sicherheit

- **Offline:** keine Netzwerkabhängigkeit im Code; Abhängigkeiten sind `clap`, `serde`, `toml`, `tracing`, `tracing-subscriber`. Keine davon spricht im Betrieb nach außen.
- **Keine Personendaten im Log:** `ALLOWED_FIELDS` beschränkt strukturierte Felder auf Kennungen und Zähler. Ein Test prüft, dass ein Pfad mit Personennamen nicht im Log erscheint.
- **EXIF aus:** `metadata.enable_exif` ist der einzige Zugang zu Metadaten und steht standardmäßig auf `false`.
- **Unbekannte Konfiguration ist ein Fehler:** `deny_unknown_fields` verhindert, dass ein Tippfehler eine Sicherheitseinstellung stillschweigend wirkungslos macht.
- **Kein `unsafe`:** `unsafe_code = "forbid"` in den Workspace-Lints.

## Offene Punkte

- **Kein `adapter-vision`-Crate.** Das PRD nennt Adapter für Persistence, Vision und Infrastructure. Ein Crate ohne Implementierung wäre ein Stub und verstieße gegen Strikte Regel 3; der Vision-Adapter entsteht mit `face-detection` zusammen mit dem ersten Modell. Die Ports (`FaceDetector`, `FaceEmbedder`) stehen bereits.
- **`InMemoryPhotoRepository` ist flüchtig.** Er ersetzt die Datenbank bis `photo-scan` und ist als solcher im Code benannt. Der SQLite-Adapter ersetzt ihn, ohne den Kern zu ändern.
- **`FaceBox` prüft nicht gegen die Bildgröße.** Das gehört zur Detektion, wo die Bildmaße bekannt sind.
- **`photo_count` im CLI schluckt Fehler.** Der Port kann derzeit nicht scheitern; sobald der SQLite-Adapter existiert, muss das CLI den Fehler melden statt `unwrap_or_default()` zu verwenden.
