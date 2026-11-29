---
feature: face-recognition
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - sdd.config.yaml
---

# Tech Spec — Neue Gesichter bekannten Personen zuordnen (`face-recognition`)

Setzt das PRD `docs/prd/face-recognition.md` um. Die Verfassung hat Vorrang; diese Tech
Spec darf sie präzisieren, nie lockern.

## Architektur

Ein Anwendungsfall neben den bestehenden. Die Entscheidung selbst ist eine reine
Funktion im Kern — sie hängt von Vektoren und zwei Zahlen ab und von nichts sonst.

```text
crates/cli ──► application::RecognizeService ──► domain::recognition (reine Funktion)
                     │                                   ▲
                     └── adapter-sqlite ─────────────────┘  (Referenzen lesen,
                                                             Zuordnung schreiben)
```

Warum die Entscheidung in den Kern gehört: „Liegt das innerhalb der Schwelle, und ist
es eindeutig?" ist eine Aussage über Personen und Abstände, nicht über SQL. Sie ist
damit ohne Datenbank prüfbar — und das ist nötig, weil die Grenzfälle (genau auf der
Schwelle, zwei Personen fast gleich weit weg) genau die Fälle sind, die im Betrieb
niemand nachstellen kann.

**Was ein Lauf anfasst.** Nur Gesichter, die noch zu keiner Person gehören. Ein Gesicht,
das bereits zugeordnet ist, wird nicht gelesen, nicht bewertet und nicht überschrieben
(AC-6). Das ist keine Vorsicht, sondern die Bedingung dafür, dass ein zweiter Lauf
harmlos ist.

## Schnittstellen

**Kern** (`domain::recognition`):

| Typ / Funktion | Bedeutung |
|---|---|
| `RecognitionSettings { threshold, ambiguity_margin }` | Vorgaben 0,68 und 0,02 |
| `Reference { person, face, embedding }` | ein Referenzgesicht einer Person |
| `Outcome` | `Assigned { person, reference, distance }`, `Unknown { nearest }`, `Ambiguous { first, second }` |
| `recognize(embedding, &[Reference], settings) -> Outcome` | reine Entscheidung |

Der Ablauf der Entscheidung:

1. Je Person den **kleinsten** Abstand über ihre Referenzgesichter bilden, mit dem
   Referenzgesicht, das ihn erzielt.
2. Personen nach diesem Abstand aufsteigend sortieren.
3. Keine Referenz oder kleinster Abstand über `threshold` → `Unknown`.
4. Zweitkleinster Abstand vorhanden und `zweit − erst < ambiguity_margin` → `Ambiguous`.
5. Sonst `Assigned` mit Abstand und Referenzgesicht.

Schritt 4 ist der Grund, warum `ambiguity_margin` existiert: Zwei Personen, deren
Abstände sich um 0,001 unterscheiden, sind kein Ergebnis, sondern ein Münzwurf. Ein
Münzwurf, der als Zuordnung erscheint, ist schlimmer als keine Zuordnung. `0` schaltet
die Prüfung ab — dann gewinnt immer der kleinste Abstand, und wer das will, hat den
Befund bewusst verworfen.

Die Schwelle ist **inklusive**: Abstand genau `0,68` wird zugeordnet. Die Grenze wird
einmal festgelegt und getestet, statt sich aus `<` und `<=` an verschiedenen Stellen
unterschiedlich zu ergeben.

**Port** (`domain::ports`):

```text
trait RecognitionStore: Send + Sync {
    fn unassigned_faces(&self, model: &ModelName) -> Result<UnassignedFaces, StorageError>;
    fn person_references(&self, model: &ModelName) -> Result<Vec<Reference>, StorageError>;
    fn record_recognition(
        &self, face: FaceId, person: PersonId, reference: FaceId, distance: f32,
    ) -> Result<bool, StorageError>;
}
```

`UnassignedFaces { with_embedding: Vec<(FaceId, Embedding)>, without_embedding: u64 }` —
die Trennung ist AC-7: Ein Gesicht ohne Vektor ist nicht „unbekannt", es ist gar nicht
bewertbar. Beides in einen Zähler zu legen würde eine fehlende Vorstufe als
Erkennungsergebnis ausgeben.

`record_recognition` gibt `false` zurück, wenn das Gesicht schon einer Person gehört.
Der Adapter entscheidet das über `ON CONFLICT(face_id) DO NOTHING` — dieselbe Invariante
wie in `person-assignment`, nicht eine zweite Prüfung in der Anwendung.

**Anwendung** (`application::recognize`):

```text
RecognizeService::new(store, model, settings).run() -> RecognizeSummary
```

`RecognizeSummary { examined, assigned, ambiguous, unknown, skipped }`. `examined` ist
die Summe der drei Entscheidungszähler; `skipped` steht daneben und ist nicht Teil der
Summe (AC-8).

**CLI**: `photopersons recognize`. Keine Argumente; der Lauf betrifft den ganzen
Bestand, so wie `cluster`.

## Datenmodell

Schema-Version 6, ein Block in `migrate`:

```sql
ALTER TABLE person_faces ADD COLUMN origin TEXT NOT NULL DEFAULT 'assigned';
ALTER TABLE person_faces ADD COLUMN distance REAL;
ALTER TABLE person_faces ADD COLUMN reference_face_id INTEGER REFERENCES faces(id);
```

- `origin` unterscheidet `assigned` (von Hand benannt) von `recognized` (entschieden).
  Bestehende Zeilen bekommen `assigned` — das ist die Wahrheit über sie.
- `distance` und `reference_face_id` sind die Begründung. Sie sind `NULL` bei
  `assigned`, weil dort nichts zu begründen ist.
- Beide neuen Spalten sind nullable oder haben einen Default; die Migration baut keine
  Daten um, und `INSERT` in `person_faces` aus `person-assignment` bleibt gültig.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `Recognition`-Abschnitt in der Konfiguration, Prüfung in `validate` | `infrastructure`: `recognition_threshold_defaults_to_068`, `recognition_threshold_out_of_range_names_the_field` |
| AC-2 | `recognize` → `Assigned`, `record_recognition` schreibt Herkunft, Abstand, Referenz | `domain`: `assigns_when_inside_threshold`; `adapter-sqlite`: `recognition_records_distance_and_reference` |
| AC-3 | `Outcome::Unknown` über der Schwelle, kein Schreiben | `domain`: `beyond_threshold_is_unknown`; `application`: `unknown_face_stays_unassigned` |
| AC-4 | `Outcome::Ambiguous` bei Abstandsdifferenz unter dem Spielraum | `domain`: `close_second_person_is_ambiguous`; `application`: `ambiguous_face_is_reported_with_both_ids` |
| AC-5 | Entscheidung für den kleinsten Abstand, wenn der zweite klar weiter weg ist | `domain`: `clear_winner_is_assigned` |
| AC-6 | `ON CONFLICT(face_id) DO NOTHING`, nur unbenannte Gesichter werden gelesen | `adapter-sqlite`: `second_run_changes_nothing` |
| AC-7 | `UnassignedFaces` trennt mit und ohne Vektor | `application`: `face_without_embedding_is_skipped` |
| AC-8 | `RecognizeSummary` mit vier Zählern | `application`: `counts_add_up`; `cli`: `recognize_on_empty_bestand_reports_zeros` |
| AC-9 | `ReferenceScope` in Konfiguration und Port; `origin = 'assigned'` filtert in SQL | `application`: `recognized_faces_are_not_references_by_default`; `adapter-sqlite`: `reference_scope_filters_recognized_faces` |

## Sicherheit

- Zuordnungen sind personenbezogene Daten. Sie liegen in der lokalen Datenbank;
  `distance` und `reference_face_id` sind Zahlen und Kennungen, keine Bildinhalte.
- Das Protokoll nennt bei Mehrdeutigkeit **Kennungen**, keine Namen (Security 3): Wer
  den Befehl absetzen kann, sieht, dass zwei Personen in Frage kommen, aber nicht, wer.
- Kein Netz, keine Cloud, keine Telemetrie. Die Entscheidung rechnet über lokale
  Vektoren.

## Offene Punkte

- **Referenzen: entschieden.** `ReferenceScope::Assigned` ist die Vorgabe und filtert
  in SQL auf `origin = 'assigned'`. Der Grund steht in der PRD: Im Betriebstest wurde
  ein im ersten Lauf unbekanntes Gesicht im zweiten zugeordnet, weil das Ergebnis des
  ersten Laufs zur Referenz geworden war. `All` bleibt als bewusste Wahl verfügbar.
- **Laufzeit** ist linear in unbenannte Gesichter × Referenzen. Bei 100.000 neuen
  Gesichtern und 1.000 Referenzen sind das 10⁸ Abstandsberechnungen. Rechenbar, aber
  nicht gemessen; ein Index wäre ein eigenes Feature.
- **Kein `--dry-run`** (siehe PRD).
