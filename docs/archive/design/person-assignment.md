---
feature: person-assignment
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - sdd.config.yaml
---

# Tech Spec — Cluster zu Personen machen (`person-assignment`)

Setzt das PRD `docs/prd/person-assignment.md` um. Die Verfassung hat Vorrang; diese Tech
Spec darf sie präzisieren, nie lockern.

## Architektur

Ein neuer Anwendungsfall `PersonService` neben den bestehenden; die Regeln über Namen und
Zugehörigkeit liegen im Kern, der Bestand im Adapter.

```text
crates/cli ──► application::PersonService ──► domain::person (Name, Zusammenführen)
                     │                              ▲
                     ├── adapter-sqlite ────────────┘  (persons, person_faces, clusters)
                     └── application::ClusterService   (unverändert, meldet Verluste)
```

Warum die Regeln in den Kern gehören: „Namen sind eindeutig" und „beim Zusammenführen
bleibt ein Gesicht genau einmal" sind Aussagen über Personen, nicht über SQL. Sie sind
damit ohne Datenbank prüfbar.

**Der entscheidende Punkt: was dauerhaft ist und was nicht.**

| Tabelle | Lebensdauer | Inhalt |
|---|---|---|
| `persons` | dauerhaft | Kennung, Name (eindeutig), `created_at` |
| `person_faces` | dauerhaft | Person → Gesicht, je Gesicht höchstens eine Person |
| `clusters` | **flüchtig** | wird bei jedem `cluster`-Lauf gelöscht und neu angelegt |
| `clusters.person_id` | **flüchtig** | Verweis auf eine Person, verschwindet mit der Gruppe |

Der Name hängt an `persons`, nie an einer Gruppenkennung. Eine Gruppenkennung ist eine
Momentaufnahme: `replace_clusters` macht `DELETE` und legt neu an, und SQLite vergibt
`rowid` erneut. Eine gespeicherte Kennung zeigt nach dem nächsten Lauf deshalb nicht ins
Leere, sondern auf eine **andere** Gruppe — der Grund, warum `person_id` in `clusters`
liegt und nicht umgekehrt.

Der Verlust einer Gruppe löscht damit **keinen Namen und kein Gesicht**. Er hinterlässt
eine Person, deren Gesichter in keiner aktuellen Gruppe mehr vorkommen; der Lauf meldet
sie (AC-7). Nichts passiert still.

## Datenmodell

Schema-Version 5, als weiterer Block in `migrate` (`crates/adapter-sqlite/src/lib.rs`),
im Muster der bestehenden Schritte `current < 5`:

```sql
CREATE TABLE IF NOT EXISTS persons (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_persons_name ON persons(name);

CREATE TABLE IF NOT EXISTS person_faces (
    person_id INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
    face_id   INTEGER NOT NULL UNIQUE REFERENCES faces(id) ON DELETE CASCADE,
    PRIMARY KEY (person_id, face_id)
);
CREATE INDEX IF NOT EXISTS idx_person_faces_person ON person_faces(person_id);

ALTER TABLE clusters ADD COLUMN person_id INTEGER REFERENCES persons(id);
CREATE INDEX IF NOT EXISTS idx_clusters_person ON clusters(person_id);
```

- `person_faces.face_id` ist `UNIQUE`: ein Gesicht gehört höchstens einer Person. Das ist
  die Invariante, die AC-5 beim Zusammenführen auflöst.
- `clusters.person_id` ist nullable (`NULL` = unbenannte Gruppe). Wird die Gruppe
  gelöscht, verschwindet der Verweis, nicht die Person. Das ist gewollt.
- `ON DELETE CASCADE` von `person_faces` auf `faces` hält die Verfassung ein: Wird ein
  Gesicht entfernt, verschwindet die Zugehörigkeit mit.
- **Namensvergleich:** Namen werden exakt verglichen, nicht normalisiert. Eine
  Schreibweisenvereinheitlichung (Groß-/Kleinschreibung, Unicode-Normalform) ist eine
  eigene Entscheidung; sie würde „Anna" und „anna" stillschweigend verschmelzen.

Migration von 4 nach 5: nur `CREATE TABLE` und `ALTER TABLE ADD COLUMN`, kein
Datenumbau. Bestehende `clusters`-Zeilen bekommen `person_id = NULL`. Alle Fotos,
Gesichter und Embeddings bleiben unberührt.

## Schnittstellen

**Kern** (`domain::person`):

| Typ / Funktion | Bedeutung |
|---|---|
| `PersonName::parse(&str) -> Result<Self, DomainError>` | lehnt leer und reine Leerraumfolge ab, ohne still zu trimmen |
| `StoredPerson` | Kennung, Name, Gesichter und Anzahl Fotos einer Person |

Das Zusammenführen ist bewusst keine Kernfunktion: Es ist eine Vereinigung zweier
Mengen, die `person_faces.face_id UNIQUE` bereits erzwingt. Eine eigene
`MergePlan`-Struktur ohne Aufrufer wäre ein Stub, und Stubs sind nach Verfassung
(Strikte Regeln 3) unzulässig.

**Port** (`domain::ports`):

```text
trait PersonStore: Send + Sync {
    fn person_by_name(&self, name: &PersonName) -> Result<Option<PersonId>, StorageError>;
    fn create_person(&self, name: &PersonName) -> Result<PersonId, StorageError>;
    fn rename_person(&self, id: PersonId, name: &PersonName) -> Result<(), StorageError>;
    fn cluster_faces(&self, cluster: ClusterId) -> Result<Vec<FaceId>, StorageError>;
    fn has_cluster(&self, cluster: ClusterId) -> Result<bool, StorageError>;
    fn assign_cluster(&self, cluster: ClusterId, person: PersonId) -> Result<usize, StorageError>;
    fn add_faces(&self, person: PersonId, faces: &[FaceId]) -> Result<usize, StorageError>;
    fn merge_persons(&self, target: PersonId, source: PersonId) -> Result<usize, StorageError>;
    fn persons(&self) -> Result<Vec<StoredPerson>, StorageError>;
    fn persons_without_cluster(&self, model: &ModelName) -> Result<Vec<StoredPerson>, StorageError>;
}
```

`has_cluster` ist eine eigene Abfrage: Eine unbekannte Gruppenkennung ist ein
fachlicher Befund, ein nicht erreichbarer Speicher ein technischer. Beides in
eine Fehlermeldung zu legen würde den Unterschied verwischen — und AC-2 verlangt
die Kennung im Text.

`persons_without_cluster` ist die Abfrage hinter AC-7:

```sql
SELECT p.id, p.name, COUNT(pf.face_id)
FROM persons p
JOIN person_faces pf ON pf.person_id = p.id
GROUP BY p.id
HAVING NOT EXISTS (
    SELECT 1 FROM cluster_members cm
    JOIN clusters c ON c.id = cm.cluster_id
    WHERE c.model = ?1 AND cm.face_id = pf.face_id
)
```

**CLI** (`crates/cli`), neue Unterbefehle im vorhandenen `Command`-Enum:

| Befehl | Wirkung |
|---|---|
| `assign-cluster <id> <name>` | Name anlegen oder wiederverwenden, Gruppe und ihre Gesichter übernehmen |
| `persons` | Tabelle: Kennung, Name, Gesichter, Fotos |
| `rename-person <id> <name>` | umbenennen |
| `merge-persons <ziel> <quelle>` | Quelle in Ziel überführen |

`cluster` bekommt keine neue Ausgabeform, sondern eine zusätzliche Meldung je verlorener
Person über `tracing::warn!` — mit Kennung und Name, gemäß AC-7.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `migrate`-Block `current < 5`; Bestand mit `user_version = 4` öffnen | `adapter-sqlite`: `schema_five_migrates_without_loss` |
| AC-2 | `PersonName::parse`, `assign_cluster` mit Fehler `UnknownCluster(id)` | `domain`: `blank_name_is_rejected`; `application`: `assign_unknown_cluster_names_the_id` |
| AC-3 | `person_by_name` vor `create_person`; sonst Wiederverwendung | `application`: `assigning_existing_name_reuses_person` |
| AC-4 | `rename_person` prüft Eindeutigkeit vor dem Schreiben | `application`: `rename_to_taken_name_is_rejected_and_old_name_kept` |
| AC-5 | `merge_persons` in einer Transaktion, `INSERT OR IGNORE` auf `person_faces` | `application`: `merge_moves_faces_once_and_removes_source` |
| AC-6 | `persons` mit `COUNT(DISTINCT pf.face_id)`, `COUNT(DISTINCT f.photo_id)` | `adapter-sqlite`: `persons_lists_counts_descending` |
| AC-7 | `persons_without_cluster` nach `replace_clusters`; Zähler als `orphaned` in der Zusammenfassung, jede Person im Log | `application`: `cluster_reports_persons_without_groups` |
| AC-8 | `assign_cluster` schreibt `clusters.person_id` der **aktuellen** Kennung; Name nie aus alter Kennung gelesen | `application`: `reclustered_id_does_not_rename_old_person` |

AC-8 ist der Test, der den Fehler ausschließt, den dieses Feature sonst einschleppen
würde: Er clustert, benennt, clustert erneut und prüft, dass die Person ihren Namen
behält und keine fremde Person entsteht.

## Sicherheit

- Personennamen sind personenbezogene Daten (Verfassung, Security 2 und 3). Sie liegen
  nur in der lokalen SQLite-Datenbank (Dateirechte `0600`, bereits gesetzt) und werden
  nicht geloggt.
- Fehlermeldungen nennen Kennungen, nie den Namen einer anderen Person (AC-4). Eine
  Ausgabe wie „Name gehört bereits Anna (12)" würde den Bestand an jeden verraten, der
  einen Befehl absetzen kann.
- Kein Netzwerk, keine Namensdienste, keine Telemetrie.
- Ein Ordnername begründet keine Person: Der Pfad wird nicht ausgewertet.

## Offene Punkte

- **Namensnormalisierung** ist bewusst ausgelassen (siehe oben). Wenn „Anna" und „anna"
  verschmelzen sollen, braucht es eine Entscheidung über die Normalform vor dem Code.
- **Große Personen** (mehrere tausend Gesichter) machen `assign-cluster` zu einem
  `INSERT` je Gesicht in einer Transaktion. Für 100.000 Gesichter ist das unkritisch,
  aber nicht gemessen.
- **`merge-persons` ohne Rücknahme.** Zusammenführen ist nicht umkehrbar. Ob ein `undo`
  nötig ist, entscheidet sich mit der Nutzung; der PRD sieht keins vor.
- **Personen ohne Gesichter** können durch kein Szenario dieses Features entstehen (eine
  Person entsteht über `assign-cluster` und behält ihre Gesichter). Ein späteres
  Gesichtslöschen könnte sie erzeugen; `persons` zählt dann `0`. Ob solche Personen
  verschwinden sollen, ist offen.
