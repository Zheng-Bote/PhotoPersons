---
feature: photo-scan
status: implemented
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - sdd.config.yaml
  - README.md
---

# Tech Spec — Fotobestand scannen (`photo-scan`)

Setzt das PRD `docs/prd/photo-scan.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Zwei neue Adapter, ein neuer Anwendungsfall, ein erweiterter Port:

```text
crates/cli ──► application::ScanService ──► domain (PhotoRepository, PhotoSource)
                   │                                    ▲            ▲
                   ├── adapter-sqlite ─────────────────-┘            │
                   └── adapter-scan ─────────────────────────────────┘
```

- **`domain`** — zwei neue Ports-Methoden und ein neuer Port. `PhotoRepository` bekommt `find_file`, `save_file`, `count_files` und ein idempotentes `upsert_photo`; `PhotoSource` (`list`, `hash_all`) kapselt Dateisystem und Hashing. Der Kern kennt weder `rusqlite` noch `walkdir` noch `sha2`.
- **`application::ScanService`** — entscheidet je Datei zwischen unverändert, geändert, neu, Duplikat und fehlgeschlagen. Schreibt jede Datei sofort nach dem Hashen, damit ein Abbruch nichts kaputt macht.
- **`adapter-sqlite`** — zwei Tabellen, Migration über `PRAGMA user_version`. Einziger Ort mit `rusqlite`.
- **`adapter-scan`** — Durchlauf mit `walkdir` (ohne Symlink-Verfolgung), Hashing im Strom mit `sha2`, parallel über `rayon`. Liest ausschließlich.

Die Reihenfolge im Dienst ist bewusst: erst Zustand prüfen (billig, nur `stat`), dann hashen (teuer, Bytes lesen), dann schreiben. Ein zweiter Lauf über 100.000 unveränderte Fotos liest damit keine einzige Datei.

## Schnittstellen

**`PhotoRepository`** (neu bzw. geändert):

| Methode | Zweck |
|---|---|
| `upsert_photo(digest, size_bytes) -> PhotoId` | idempotent über die Prüfsumme; ersetzt `insert` |
| `find_by_digest(digest) -> Option<PhotoId>` | Duplikaterkennung |
| `find_file(path) -> Option<StoredFile>` | Zustand einer Fundstelle |
| `save_file(&StoredFile)` | Anlegen oder Aktualisieren |
| `count()` / `count_files()` | Bilder bzw. Fundstellen |

**`PhotoSource`**: `list(roots) -> Vec<SourceFile>`, `hash_all(&[SourceFile]) -> Vec<HashOutcome>`. `HashOutcome` ist entweder `Hashed(digest)` oder `Failed { path, reason }`; ein Fehler je Datei statt eines Abbruchs.

**CLI**:

```text
photopersons [--config <PFAD>] [--log-format text|json] [-v|--verbose] scan <PFAD>...
```

Ausgabe auf stdout, je eine Zeile: `gefunden`, `neu`, `geändert`, `unverändert`, `duplikate`, `fehlgeschlagen`. Logs auf stderr; Pfade erscheinen nur bei `--verbose` (Stufe `debug`).

**Invariante der Zusammenfassung**: `seen = unchanged + changed + added + duplicates + failed`. `ScanSummary::is_consistent` prüft sie, mehrere Tests nutzen sie als Zusicherung.

## Datenmodell

```sql
CREATE TABLE photos (
    id         INTEGER PRIMARY KEY,
    sha256     TEXT    NOT NULL UNIQUE,
    size_bytes INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE photo_files (
    path       TEXT    PRIMARY KEY,
    photo_id   INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    size_bytes INTEGER NOT NULL,
    modified   INTEGER NOT NULL,
    last_seen  INTEGER NOT NULL
);
CREATE INDEX idx_photo_files_photo ON photo_files(photo_id);
```

Ein Bild ist ein Inhalt (`photos.sha256` eindeutig). Ein Pfad ist eine Fundstelle (`photo_files.path` eindeutig). Daraus folgen die Eigenschaften des Features direkt:

- Dieselbe Datei zweimal scannen: `photo_files.path` ist der Schlüssel, der zweite Lauf schreibt dieselbe Zeile neu.
- Zwei Pfade, ein Inhalt: eine Zeile in `photos`, zwei in `photo_files`.
- Inkrementell: `photo_files.size_bytes` und `modified` gegen den `stat`-Wert vergleichen; bei Gleichheit wird nicht gelesen.

Schema-Version 1 in `PRAGMA user_version`. Eine höhere Version im Bestand führt zu einem Fehler statt zu einem stillen Fehlschlag.

`modified` sind Nanosekunden seit der Epoche als `INTEGER`. Zwei Dateien mit gleicher Größe und gleicher Änderungszeit gelten als unverändert — die bekannte Grenze dieses Verfahrens; sie steht unter „Offene Punkte“.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `ImageFormat::from_extension` (Schreibweise egal) + `walkdir`-Durchlauf in `adapter-scan` | `domain::ports::tests::formats_are_recognized_case_insensitively`, `adapter_scan::tests::{image_extensions_are_recognized, list_finds_images_recursively}`, `cli/tests/scan.rs::scan_finds_images_recursively` |
| AC-2 | `upsert_photo` idempotent über `sha256 UNIQUE`, `photo_files.path` als Schlüssel; SHA-256 im Strom | `adapter_scan::tests::{hash_depends_on_content, hash_matches_sha256_of_empty_file}`, `application/tests/scan.rs::second_run_skips_unchanged_files`, `cli/tests/scan.rs::second_scan_is_idempotent` |
| AC-3 | `photos` je Inhalt, `photo_files` je Pfad; `duplicates` zählt neue Pfade mit bekanntem Inhalt | `adapter_persistence::tests::files_share_one_photo`, `application/tests/scan.rs::identical_content_is_counted_once`, `cli/tests/scan.rs::duplicate_content_is_counted_once` |
| AC-4 | Vergleich `size_bytes`/`modified` gegen `StoredFile`; geänderte Datei wird neu gehasht und ihre Fundstelle nachgeführt | `domain::scan::tests::unchanged_state_is_recognized`, `application/tests/scan.rs::{changed_file_is_detected, unreadable_file_is_counted_not_fatal, vanished_path_keeps_its_entry}`, `cli/tests/scan.rs::changed_file_is_reported` |
| AC-5 | Schreiben je Datei nach dem Hashen; kein Sammel-Commit über den ganzen Lauf | `application/tests/scan.rs::interrupted_run_can_be_resumed`, `cli/tests/scan.rs::resumed_scan_adds_only_missing_files` |
| AC-6 | `SqlitePhotoRepository::open` mit Migration, `PRAGMA user_version = 1` | `cli/tests/scan.rs::bestand_survives_process_restart` (zwei Prozesse, eine Datei) |
| AC-7 | `tracing` auf stderr; Pfade nur auf Stufe `debug`, `--verbose` schaltet sie ein | `cli/tests/scan.rs::paths_appear_only_in_verbose_log` |
| AC-8 | Benchmark als `#[ignore]`-Test über 5.000 Dateien mit Zeitbudget | `cli/tests/scan.rs::bench_scan` |

## Sicherheit

- **Nur lesend:** `adapter-scan` öffnet Dateien mit `File::open`, verändert nichts und folgt keinen Symlinks. Der Scan kann den Bestand an Fotos nicht beschädigen.
- **Keine Pfade im Standard-Log:** Pfade erscheinen ausschließlich auf Stufe `debug` (`--verbose`). Auch Fehlermeldungen nennen im Standardfall nur den Grund. Ein Test prüft, dass ein Dateiname mit Personennamen im Standardlog fehlt.
- **Kein EXIF:** Der Scan liest Bytes, keine Metadaten. `enable_exif` bleibt für dieses Feature wirkungslos.
- **Speicher:** Hashing im Strom mit 64-KiB-Puffer; ein Bestand aus 100.000 Fotos wird nie am Stück geladen.
- **Kein `unsafe`:** `rusqlite` und `sha2` bringen eigenen Code mit, das Projekt selbst bleibt bei `unsafe_code = "forbid"`.

## Offene Punkte

- **Gleiche Größe und gleiche Änderungszeit bei geändertem Inhalt** werden als „unverändert“ gewertet. Das ist die übliche Heuristik (`make`, `rsync` arbeiten ähnlich) und der Preis dafür, dass ein zweiter Lauf über 100.000 Fotos keine Bytes liest. Wer es genauer braucht, kann später einen `--rehash`-Schalter bekommen.
- **Verwaiste Einträge** bleiben stehen, wenn eine Datei zwischen zwei Läufen verschwindet; das PRD schließt die Reparatur aus. Ein späterer `verify`- oder `prune`-Schritt kann darauf aufsetzen, ohne das Schema zu ändern.
- **`modified` in Nanosekunden** ist auf Dateisystemen mit Sekundenauflösung gröber, als es aussieht. Für die Heuristik reicht es; bei Bedarf ließe sich zusätzlich die Inode-Nummer speichern.
- **Ein Schreiber.** Zwei gleichzeitige Scans auf derselben Datei blockieren sich über den SQLite-Lock (`busy_timeout` 5 s) und scheitern danach mit einem Fehler. Bewusst nicht ausgebaut.
- **Benchmark-Ergebnis:** 5.000 Dateien in 0,61 s (rund 8.200 Dateien/s) auf Apple Silicon mit `--release`. Die Zahl gilt für kleine Dateien; bei echten Fotos dominiert die Lesegeschwindigkeit der Platte. Sie ist der Vergleichswert für spätere Änderungen, keine Zusage für jede Hardware.
