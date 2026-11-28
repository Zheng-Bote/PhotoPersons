---
feature: face-detection
status: implemented
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - sdd.config.yaml
  - README.md
  - docs/adr/**
  - tools/**
  - .github/**
---

# Tech Spec — Gesichter erkennen (`face-detection`)

Setzt das PRD `docs/prd/face-detection.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Ein neuer Adapter, ein neuer Anwendungsfall, ein erweitertes Schema:

```text
crates/cli ──► application::DetectService ──► domain
                   │        │         │   (FaceDetector, FaceStore, ImageLoader)
                   │        │         └── adapter-scan  (Datei lesen)
                   │        └──────────── adapter-sqlite (Gesichter speichern)
                   └───────────────────── adapter-vision (dekodieren, inferieren)
```

- **`adapter-vision`** — vier Stufen, jede einzeln prüfbar: `decode` (Bytes → RGB), `preprocess` (RGB → NCHW-Tensor mit Letterbox), `retinaface` (Modellausgabe → Boxen: Anker, Dekodierung, NMS), `onnx` (Sitzung und Ausführung). Dazu `backend` für die Wahl des Ausführungsorts.
- **`application::DetectService`** — fragt den Bestand nach Fotos ohne Gesichter, liest genau diese, schreibt das Ergebnis zurück.
- **`adapter-sqlite`** — Schema-Version 2, Tabelle `faces`.
- **Schema-Erweiterung im Kern** — Port `FaceStore`, Typen `StoredFace` und `PhotoToProcess`, Port `ImageLoader`.

## Schnittstellen

**Neue Ports** (`domain::ports`):

| Port | Methoden |
|---|---|
| `FaceStore` | `photos_without_faces(model)`, `save_faces(photo, model, faces)`, `faces_of(photo, model)`, `count_photos()`, `count_faces()` |
| `ImageLoader` | `load(path) -> Vec<u8>` |

`FaceStore` ist bewusst modellbezogen: Gesichter eines Modells sind Ergebnisse dieses Modells. Ein zweites Modell erzeugt eigene Einträge, und `photos_without_faces` fragt für genau das laufende Modell.

**`adapter-vision`:**

- `DetectorSettings` — Größe, Mittelwert, Streuung, Anker-Layout, Schwellwerte, Backend. Alles aus der Konfiguration; nichts davon im Code.
- `OnnxDetector::load(path, settings)` erfüllt `FaceDetector`. `detect` dekodiert, verarbeitet vor, führt aus, dekodiert zurück, unterdrückt Überlappungen und rechnet die Koordinaten ins Bild.
- `backend::resolve(Requested)` entscheidet über den Ausführungsort.

**Konfiguration** (neu bzw. erweitert):

```toml
[models]
detector = "retinaface.onnx"

[detector]
size = 640
mean = [0.0, 0.0, 0.0]
std = [1.0, 1.0, 1.0]
score_threshold = 0.5
nms_iou = 0.4
max_faces = 750
strides = [8, 16, 32]
min_sizes = [[16.0, 32.0], [64.0, 128.0], [256.0, 512.0]]
aspect_ratios = [1.0]
variance = [0.1, 0.2]
```

**CLI:**

```text
photopersons [--config <PFAD>] [--log-format text|json] [-v|--verbose] detect
```

Ausgabe auf stdout: `untersucht`, `gesichter`, `übersprungen`, `fehlgeschlagen`. Logs auf stderr; Pfade nur bei `--verbose`.

## Datenmodell

```sql
CREATE TABLE faces (
    id         INTEGER PRIMARY KEY,
    photo_id   INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    x          INTEGER NOT NULL,
    y          INTEGER NOT NULL,
    width      INTEGER NOT NULL,
    height     INTEGER NOT NULL,
    confidence REAL    NOT NULL,
    model      TEXT    NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX idx_faces_photo_model ON faces(photo_id, model);
```

`save_faces` löscht die Einträge desselben Modells für dieses Foto und schreibt die neuen in einer Transaktion. Ein zweiter Lauf erzeugt deshalb keine doppelten Gesichter, sondern ersetzt sie.

Migration: `PRAGMA user_version` 1 → 2, schrittweise. Ein Bestand mit höherer Version wird abgelehnt, nicht stillschweigend benutzt.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `decode::decode` über `image` für JPEG/PNG/WebP/TIFF/AVIF; HEIF liefert `VisionError::UnsupportedFormat` | `decode::tests::{decodes_png, heif_is_reported_as_unsupported, broken_bytes_are_an_error, mismatched_pixels_are_rejected}`, `adapter-vision/tests/detect.rs::heif_is_reported_not_silently_skipped` |
| AC-2 | `preprocess::prepare` mit Letterbox; `Letterbox::to_image` rechnet zurück und schneidet am Bildrand ab | `preprocess::tests::{letterbox_keeps_aspect_ratio, letterbox_round_trips_coordinates, box_in_padding_is_rejected, square_image_has_no_padding_and_is_normalised}` |
| AC-3 | `retinaface::anchors` über Strides, Mindestgrößen, Seitenverhältnisse | `retinaface::tests::{anchor_count_matches_reference_layout, anchors_follow_stride_layout, aspect_ratios_multiply_anchors}` |
| AC-4 | `retinaface::decode` mit Varianzen und Schwellwert | `retinaface::tests::{decoding_turns_offsets_into_boxes, threshold_filters_weak_detections, mismatched_tensor_lengths_are_reported}` |
| AC-5 | `retinaface::non_maximum_suppression` | `retinaface::tests::{nms_keeps_the_most_confident_box, nms_keeps_neighbours_of_different_size, nms_respects_the_limit}` |
| AC-6 | `OnnxDetector::load` über `ort`, Ausführung mit Fixture-Modell | `adapter-vision/tests/detect.rs::{model_runs_and_reports_the_anchor_box, missing_model_names_the_path, model_name_is_the_path}`, `cli/tests/detect.rs::missing_model_ends_the_run_with_the_path` |
| AC-7 | `backend::resolve` mit Feature- und Plattformprüfung | `backend::tests::{auto_always_resolves, cpu_is_always_available, explicit_backend_without_feature_is_rejected, metal_is_platform_bound, unknown_name_is_rejected}`, `adapter-vision/tests/detect.rs::unavailable_backend_is_rejected` |
| AC-8 | `FaceStore` modellbezogen, `save_faces` ersetzt je Foto und Modell | `cli/tests/detect.rs::{second_run_skips_detected_photos, faces_are_stored_with_the_model}` |
| AC-9 | `DetectService` zählt, CLI gibt die Zusammenfassung aus, Pfade nur auf `debug` | `cli/tests/detect.rs::summary_counts_and_quiet_log` |

## Sicherheit

- **Nur lesend auf Fotos:** `ImageLoader` liest Bytes; geschrieben wird ausschließlich in die Datenbank.
- **Keine Gesichtsbilder:** Gespeichert werden Bereich und Zuversicht, kein Ausschnitt. Das ist die Datenschutzentscheidung hinter dem Datenmodell.
- **Pfade nur im ausführlichen Log:** `DetectService` protokolliert Gründe auf `warn`, Pfade auf `debug`.
- **Modelle sind untrusted input:** Ein Modell wird aus einer Datei geladen, die der Nutzer benennt; ein fehlendes Modell bricht den Lauf mit Pfadangabe ab, statt stillschweigend ohne Erkennung weiterzulaufen.
- **Kein `unsafe` im Projektcode:** `ort` und `image` bringen eigenen Code mit; die Workspace-Lints verbieten `unsafe` für das Projekt.
- **Speicher:** Ein Bild wird einzeln dekodiert und verarbeitet, nicht der Bestand.

## Offene Punkte

- **Ohne Gewichte keine Genauigkeitsaussage.** Die Tests belegen die Kette mit einem Fixture-Modell, dessen Ausgaben konstant sind. Ob RetinaFace auf echten Fotos gut erkennt, hängt am Modell und ist hier nicht gemessen. Das steht so im PRD unter Nicht-Ziele.
- **HEIF/HEIC wird nicht dekodiert.** Der Scan erfasst solche Dateien, die Erkennung meldet sie als nicht unterstützt. Eine C-Bibliothek dafür würde die CI plattformabhängig machen.
- **GPU-Backends sind opt-in.** Ohne Cargo-Feature baut das Projekt nur mit CPU. `inference.backend = "metal"` verlangt `--features coreml`; die Fehlermeldung nennt das Feature.
- **CoreML ist nicht gemessen.** Die Verdrahtung ist vorhanden, ein Lauf auf echter Hardware mit echten Gewichten steht aus. Der `auto`-Pfad landet ohne Feature auf CPU — bewusst, damit das Werkzeug ohne GPU nutzbar bleibt.
- **Das Bauen braucht Netz** (ADR 0001): `ort-sys` lädt ONNX Runtime nach. Ohne Netz schlägt `cargo build` fehl; die README nennt es.
- **Ein Fixture-Modell im Repository** (`crates/adapter-vision/fixtures/detector-fixture.onnx`, 1,3 kB, erzeugt von `tools/model-fixture.py`). Es enthält keine Gewichte, sondern konstante Tensoren, und macht die Kette ohne fremde Dateien prüfbar.
- **Kein Alignment.** Für ArcFace braucht es ausgerichtete Ausschnitte (Augen, Mundwinkel). Das gehört zum nächsten Feature; die gespeicherten Bereiche reichen dafür nicht, es kommt also eine Erkennung der Landmarken dazu.
