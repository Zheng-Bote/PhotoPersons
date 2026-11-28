---
feature: face-embedding
status: implemented
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - tools/**
  - NOTICE
---

# Tech Spec — Gesichts-Embeddings berechnen (`face-embedding`)

Setzt das PRD `docs/prd/face-embedding.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Eine neue Stufe im Vision-Adapter, ein neuer Anwendungsfall, eine Schema-Erweiterung:

```text
crates/cli ──► application::EmbedService ──► domain (FaceEmbedder, EmbeddingStore, ImageLoader)
                     │                          ▲
                     ├── adapter-scan ──────────┘   (Datei lesen)
                     └── adapter-sqlite ────────┘   (Vektoren speichern)

adapter-vision::align      Landmarken → Ähnlichkeitstransformation → 112×112
adapter-vision::arcface    Ausschnitt → ONNX → Vektor → Länge 1
```

**Ausrichtung** (`align`): Die fünf Landmarken werden auf die ArcFace-Vorlage abgebildet. Die Transformation ist eine Ähnlichkeitstransformation — Verschiebung, Drehung, gleichmäßige Skalierung — und hat in der Ebene eine geschlossene Lösung über komplexe Zahlen:

```text
c = Σ conj(aᵢ)·bᵢ / Σ |aᵢ|²        aᵢ = quelleᵢ − mittel_quelle, bᵢ = zielᵢ − mittel_ziel
ziel = c · quelle + verschiebung
```

Damit braucht es keine Singulärwertzerlegung und keine zusätzliche Abhängigkeit. Der Preis: Spiegelungen sind ausgeschlossen. Für Gesichter ist das richtig; eine verwechselte Landmarken-Reihenfolge fällt dadurch als schlechte Anpassung auf, statt als Spiegelung durchzugehen.

Der Zuschnitt tastet für jeden Zielpixel über die **inverse** Transformation die Quelle bilinear ab. Punkte außerhalb des Bildes werden auf den Rand gezogen — ein schwarzer Rand würde Kanten erzeugen, die das Modell als Merkmal liest.

**Embedding** (`arcface`): 112×112, RGB, `(pixel − 127.5) / 127.5`, Ausgabe 512 Werte, auf Länge 1 skaliert. Ein Gesicht ohne Landmarken wird abgelehnt, nicht ersatzweise beschnitten.

## Schnittstellen

**Kern (neu bzw. erweitert):**

| Typ / Port | Bedeutung |
|---|---|
| `Landmark`, `Landmarks` | Fünf Punkte in fester Reihenfolge (linkes Auge, rechtes Auge, Nase, linker und rechter Mundwinkel), als `f32` — ganze Pixel würden die Ausrichtung um bis zu einen halben Pixel verschieben. |
| `DetectedFace::landmarks()` / `with_landmarks()` | Der Detektor liefert sie optional; ohne sie entsteht kein Vektor. |
| `Embedding::normalized` | Skaliert auf Länge 1 und lehnt den Nullvektor ab. |
| `EmbeddingStore` | `embedding_scope(model)`, `save_embedding(face, model, &embedding)`, `embedding_of(face, model)`. |
| `EmbeddingScope` | `pending` (Gesichter mit Landmarken ohne Vektor), `skipped`, `no_landmarks` — die drei Zahlen ergeben alle Gesichter. |
| `FaceStore::faces_of` | Liefert jetzt `(FaceId, StoredFace)`, weil Vektoren an der Gesichts-Kennung hängen. |

**CLI:**

```text
photopersons [--config <PFAD>] [--log-format text|json] [-v|--verbose] embed
```

Ausgabe: `berechnet`, `übersprungen`, `ohne landmarken`, `fehlgeschlagen`.

**Konfiguration:**

```toml
[embedding]
size = 112
mean = [127.5, 127.5, 127.5]
std = [127.5, 127.5, 127.5]
dimensions = 512
```

Validierung: `size > 0`, `std` ohne Null, `dimensions > 0`. Ein Nullwert wäre eine stille Division durch null und würde NaN-Tensoren erzeugen.

## Datenmodell

Schema-Version 3, in zwei Schritten (Migration ist additiv, bestehende Daten bleiben):

```sql
ALTER TABLE faces ADD COLUMN lm1_x REAL;  -- … bis lm5_y, zehn Spalten
CREATE TABLE embeddings (
    face_id    INTEGER NOT NULL REFERENCES faces(id) ON DELETE CASCADE,
    model      TEXT    NOT NULL,
    vector     BLOB    NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (face_id, model)
);
```

Der Vektor liegt als BLOB aus 512 `f32` in Little-Endian, nicht als 512 Spalten: Die Dimension gehört zum Modell, nicht zum Schema — ein anderes Modell soll keine Migration erzwingen. Ein Vektor falscher Länge wird beim Lesen abgelehnt.

`faces_of` und `embedding_scope` filtern auf `lm1_x IS NOT NULL`; Gesichter ohne Landmarken erscheinen deshalb nie im Vorrat, sondern in `no_landmarks`.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `retinaface::decode` liest den optionalen `landms`-Tensor, `onnx` rechnet die Punkte über die Letterbox ins Bild, `adapter-sqlite` speichert sie in zehn Spalten | `adapter-vision/tests/detect.rs::{landmarks_are_reported_and_inside_the_image, model_without_landmarks_reports_none}` |
| AC-2 | `align::Similarity::estimate` (geschlossene Lösung), `apply`, `apply_inverse` | `align::tests::{translation_is_recovered, scale_and_rotation_are_recovered, inverse_matches_forward, degenerate_landmarks_are_rejected}` |
| AC-3 | `align::crop_aligned` mit bilinearer Abtastung und Randklemmung | `align::tests::{crop_has_template_size_and_keeps_colour, crop_positions_the_face_on_the_template}` |
| AC-4 | `Embedding::normalized` (Länge 1, Nullvektor abgelehnt), `EmbedderSettings::dimensions` gegen die Modellausgabe geprüft | `embedding::tests::{normalized_vector_has_unit_length, zero_vector_is_rejected, normalized_vector_is_validated}`, `adapter-vision/tests/embed.rs::{model_runs_and_returns_a_vector, embedding_matches_the_configured_dimensions}`, `config::tests::{embedding_defaults_match_arcface, zero_embedding_std_is_rejected}` |
| AC-5 | `ArcFaceEmbedder::load` über `ort`, Modell aus `models.embedding` | `adapter-vision/tests/embed.rs::{model_runs_and_returns_a_vector, missing_model_names_the_path}`, `cli/tests/embed.rs::missing_embedding_model_names_the_path` |
| AC-6 | `EmbeddingScope` je Modell, `save_embedding` ersetzt je Gesicht und Modell; Gesichter-Neuanlage räumt veraltete Vektoren ab | `application/tests/embed.rs::{second_run_skips_computed_faces, stored_embedding_carries_the_model, redetection_drops_stale_embeddings, photo_is_read_once_per_run}`, `cli/tests/embed.rs::second_run_skips_computed_faces` |
| AC-7 | `DetectedFace::landmarks()` ist optional; `embed` liefert ohne Landmarken einen Fehler, `EmbeddingScope` zählt sie | `adapter-vision/tests/embed.rs::face_without_landmarks_is_rejected`, `application/tests/embed.rs::faces_without_landmarks_are_counted`, `cli/tests/embed.rs::faces_without_landmarks_are_counted_not_embedded` |
| AC-8 | `EmbedService` gruppiert nach Foto und zählt; CLI gibt vier Zeilen aus | `application/tests/embed.rs::summary_covers_all_faces`, `cli/tests/embed.rs::{second_run_skips_computed_faces, summary_is_printed_and_quiet}` |

## Sicherheit

- **Vektoren sind biometrisch.** Gespeichert wird der Vektor, kein Bildausschnitt; er liegt in der lokalen SQLite-Datei. Das ist die Datenschutzentscheidung, die schon im Schema steckt.
- **Kein Netzwerk.** Die Inferenz läuft lokal, das Modell kommt aus einer Datei.
- **Pfade nur im ausführlichen Log.** `EmbedService` protokolliert Gründe auf `warn`, Pfade auf `debug`; ein Fehlschlag nennt im Standardfall nur den Grund.
- **Ein falscher Ausschnitt ist ein Fehler, kein Ergebnis.** Ohne Landmarken wird nichts berechnet. Ein Vektor aus einem unausgerichteten Bild wäre nicht als falsch erkennbar und würde beim Clustern Schaden anrichten, den niemand mehr einer Ursache zuordnen kann.
- **Kein `unsafe`.** `ort` und `image` bringen eigenen Code mit; das Projekt bleibt bei `unsafe_code = "forbid"`.

## Offene Punkte

- **Ohne echte Gewichte keine Aussage über Wiedererkennung.** Die Tests belegen die Kette — Ausrichtung gegen bekannte Transformationen, Vektorlänge, Speicherung. Ob ArcFace zwei Fotos derselben Person nah zusammenlegt, hängt am Modell; ein Test dafür braucht freigegebene Bilder und Gewichte.
- **Die Ausrichtung ist eine Ähnlichkeitstransformation**, keine affine. Scherung und perspektivische Verzerrung (Kamera von schräg oben) bleiben unberichtigt. Das entspricht der ArcFace-Referenz; eine affine Variante wäre ein eigener Schritt mit eigener Messung.
- **Länge eins ist Pflicht, nicht Option.** Modelle, die auf unnormalisierten Vektoren trainiert wurden, funktionieren damit weiter, weil die Richtung erhalten bleibt; der Vergleich über den Winkel ist danach der einzige sinnvolle.
- **Kein Ähnlichkeitsmaß in diesem Feature.** `Embedding` hat bewusst kein `cosine_similarity`; das gehört zum Clustering, wo auch die Schwelle diskutiert wird.
- **Alte Vektoren nach einem Detektorwechsel.** Wird mit einem anderen Detektormodell neu erkannt, entstehen neue Gesichts-Kennungen; die alten Vektoren verschwinden mit den alten Gesichtern (`ON DELETE CASCADE` und explizites Aufräumen im Speicher-Adapter). Das ist getestet; ein Migrationsweg für „Detektor geändert, Vektoren behalten“ wäre bewusst nicht sinnvoll, weil die Ausschnitte andere wären.
- **Speicherbedarf.** 512 `f32` sind 2 KB je Gesicht, bei 100.000 Gesichtern rund 200 MB in der Datenbank — plus Indizes. Für einen lokalen Bestand vertretbar; eine Quantisierung auf `f16` wäre ein eigener Schritt.
