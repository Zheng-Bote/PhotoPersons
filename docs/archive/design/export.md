---
feature: export
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - sdd.config.yaml
---

# Tech Spec — Bestand als JSON ausgeben (`export`)

Setzt das PRD `docs/prd/export.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf
sie präzisieren, nie lockern.

## Architektur

```text
crates/cli ──► application::ExportService ──► domain::export (Dokument, Sortierung)
                     │                              ▲
                     └── adapter-sqlite ────────────┘  (Personen, Fotos, Pfade lesen)
```

Drei Schichten, drei Aufgaben:

- **Kern** (`domain::export`) baut aus den gelesenen Zeilen das Dokument und legt die
  Reihenfolge fest. Das ist Fachlogik: Was gehört in einen Export, und in welcher
  Ordnung. Sie ist ohne Datenbank prüfbar.
- **Anwendung** (`application::export`) holt die Daten über den Port und erzeugt den
  Text. Das Sortieren und das Serialisieren sind reine Funktionen ohne I/O.
- **CLI** schreibt die Datei. Das ist Ausgabe im Sinne von Architektur 8 — die
  Kommandozeile enthält keine Fachlogik, aber sie ist der Ort, an dem das Ergebnis die
  Maschine verlässt.

**Kein Zeitstempel.** Er wäre die einfachste Art, einen Export unbrauchbar zu machen:
Jeder Lauf erzeugt eine andere Datei, `diff` meldet immer Unterschiede, und „hat sich
der Bestand geändert?" lässt sich nicht mehr beantworten. Ein Erzeugungsdatum gehört in
die Kopfdatei des Aufrufers (`git commit`), nicht in das Dokument.

## Schnittstellen

**Kern** (`domain::export`):

| Typ | Inhalt |
|---|---|
| `ExportDocument` | `version: u32`, `persons: Vec<ExportPerson>` |
| `ExportPerson` | `id: PersonId`, `name: PersonName`, `faces: usize`, `photos: Vec<ExportPhoto>` |
| `ExportPhoto` | `id: PhotoId`, `paths: Vec<String>` |
| `ExportDocument::from_persons(Vec<ExportPerson>) -> ExportDocument` | sortiert Personen nach Kennung, Fotos nach Kennung, Pfade alphabetisch; setzt `version` |

`ExportDocument::VERSION` ist eine Konstante mit dem Wert `1`. Sie wird beim Bauen
gesetzt, nicht vom Aufrufer — eine Version, die man vergessen kann, ist keine Version.

Sortierung ist aufsteigend und stabil. **Verschiedene** Pfade bleiben erhalten: Ein Foto
mit zwei Fundstellen ist ein Foto mit zwei Fundstellen, und das ist eine Information,
kein Fehler. **Gleiche** Pfade werden entfernt — sie entstehen nicht aus dem Bestand,
sondern aus der Abfrage, die je Gesicht mit jeder Fundstelle verbindet (siehe unten).

**Port** (`domain::ports`):

```text
trait ExportStore: Send + Sync {
    fn export_persons(&self) -> Result<Vec<ExportPerson>, StorageError>;
}
```

Der Port liefert bereits die Kernstruktur. Ihn `Vec<Row>` liefern und in der Anwendung
zusammensetzen zu lassen würde die Zuordnung „welche Pfade gehören zu welchem Foto" in
die Anwendung verschieben — das ist SQL-Wissen an der falschen Stelle.

**Anwendung** (`application::export`):

```text
ExportService::new(store).run() -> Result<String, ExportError>
```

`run` liefert den fertigen Text (`serde_json` mit zwei Leerzeichen Einrückung, abschließender
Zeilenumbruch). Kein Dateizugriff: Der Dienst ist damit ohne Dateisystem prüfbar, und
eine Prüfung der Ausgabe braucht kein Temp-Verzeichnis.

**CLI**: `photopersons export <ziel>`.

- Elternverzeichnis fehlt → `CliError` mit dem Pfad, **kein** `create_dir_all`. Ein
  Werkzeug, das Verzeichnisse anlegt, legt sie irgendwann am falschen Ort an.
- Vorhandene Datei wird ersetzt (`std::fs::write`), nicht angehängt.

## Datenmodell

Keine Schemaänderung — der Export liest nur. Zwei Abfragen, in einer Transaktion
gelesen:

```sql
SELECT p.id, p.name,
       (SELECT COUNT(*) FROM person_faces pf WHERE pf.person_id = p.id)
  FROM persons p
 ORDER BY p.id;

SELECT pf.person_id, f.photo_id, phf.path
  FROM person_faces pf
  JOIN faces f   ON f.id  = pf.face_id
  JOIN photo_files phf ON phf.photo_id = f.photo_id
 ORDER BY pf.person_id, f.photo_id, phf.path;
```

Die zweite Abfrage ist ein `JOIN` über `photo_files`: Ein Foto mit zwei Fundstellen
erscheint zweimal, mit demselben `photo_id` und zwei Pfaden. Der Adapter gruppiert nach
`photo_id` — das ist die Stelle, an der `AC-2` entsteht.

**Die Zeilenzahl ist das Produkt, nicht die Summe.** Ein Foto mit zwei Gesichtern und
zwei Fundstellen liefert `2 × 2 = 4` Zeilen. Ohne Bereinigung stünde jeder Pfad zweimal
im Export; im ersten Durchlauf gegen eine echte Datenbank war genau das zu sehen. Die
Pfade werden deshalb je Foto in ein `BTreeSet` gesammelt — das entfernt Doppelte und
sortiert in einem Schritt.

Ein Foto ohne Fundstelle kann es nicht geben (`photo_files.path` ist der Primärschlüssel
des Scans), aber ein Gesicht ohne Foto wäre ein Bestandsfehler; es fällt dann aus dem
Export, ohne dass die Gesichterzahl kleiner wird. Das ist eine bewusste Ungenauigkeit
zugunsten der Zählung `faces` — siehe offene Punkte.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | CLI prüft `parent().exists()` vor dem Schreiben | `cli`: `export_rejects_missing_directory`, `export_writes_the_file` |
| AC-2 | `export_persons` gruppiert Pfade je `photo_id` in ein `BTreeSet` | `adapter-sqlite`: `export_lists_every_path_of_a_photo`, `paths_are_not_multiplied_by_faces`; `domain`: `photo_keeps_both_paths` |
| AC-3 | Sortierung in `ExportDocument::from_persons`, kein Zeitstempel | `domain`: `document_is_sorted_and_stable`; `application`: `two_runs_are_byte_identical` |
| AC-4 | `LEFT JOIN`, Person ohne Fotos behält leere Liste | `adapter-sqlite`: `person_without_photos_is_kept` |
| AC-5 | `ExportDocument::VERSION` als oberstes Feld | `application`: `document_carries_version` |
| AC-6 | Dokument hat kein Feld dafür; Test prüft den Text | `application`: `document_has_no_vectors_or_boxes` |
| AC-7 | `std::fs::write` ersetzt | `cli`: `second_export_replaces_the_file` |

## Sicherheit

- **Nur das genannte Ziel.** Kein Vorgabepfad, kein Schreiben ohne Argument (Security 5:
  „Schreiben ausschließlich Datenbank, Konfiguration, Cache und ausdrücklich genannte
  Exportziele").
- **Was nicht hinausgeht:** Vektoren (biometrisch, ohne äußeren Nutzen), Bildbereiche,
  EXIF. Der Export enthält Personen, Pfade und Zählungen — das ist der Zweck.
- **Dateirechte:** Der Export erbt die Rechte des umgebenden Verzeichnisses; er wird
  nicht auf `0600` gesetzt, weil er ein ausdrücklich angefordertes Ergebnis ist, das der
  Nutzer weitergeben darf. Die Datenbank bleibt `0600`.
- Namen und Pfade erscheinen im Export — das ist unvermeidlich und der Sinn des
  Features; er ist lokal und wird vom Nutzer selbst ausgelöst.

## Offene Punkte

- **Gesichter ohne Foto.** Zählt `faces` mehr als die Summe der Fotos, liegt ein
  Bestandsfehler vor (Gesicht ohne Foto). Der Export zeigt dann beide Zahlen, ohne zu
  warnen. Eine Warnung wäre besser, braucht aber eine Definition, was „auffällig" ist.
- **Große Bestände** vollständig im Speicher (siehe PRD). Ab einer Million Fotos wäre
  Streaming nötig.
- **Weitere Formate** (CSV) sind bewusst nicht Teil dieses Features.
