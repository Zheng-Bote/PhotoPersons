//! Schema-Versionierung und Migrationen des SQLite-Adapters.

use rusqlite::Connection;

use photopersons_domain::StorageError;

use crate::unavailable;

/// Schema-Version, die dieser Adapter anlegt und erwartet.
///
/// 1 — Bilder und Fundstellen.
/// 2 — erkannte Gesichter je Modell.
/// 3 — Landmarken an den Gesichtern, Embeddings je Gesicht und Modell.
/// 4 — Gruppen ähnlicher Gesichter.
/// 5 — Personen: benannte Gruppen mit dauerhaftem Bestand.
/// 6 — Herkunft einer Zugehoerigkeit: von Hand benannt oder erkannt.
/// 7 — Protokoll untersuchter Fotos je Detektormodell (auch bei 0 Gesichtern).
pub const SCHEMA_VERSION: i64 = 7;

pub(crate) fn version(connection: &Connection) -> Result<i64, StorageError> {
    connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|error| unavailable(&error))
}

/// Legt das Schema an oder prüft, dass es zur erwarteten Version passt.
pub(crate) fn migrate(connection: &Connection) -> Result<(), StorageError> {
    let current = version(connection)?;
    if current > SCHEMA_VERSION {
        return Err(StorageError::Unavailable(format!(
            "Der Bestand hat Schema-Version {current}, dieser Stand kennt nur {SCHEMA_VERSION}."
        )));
    }
    if current < 1 {
        connection
            .execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS photos (
                     id           INTEGER PRIMARY KEY,
                     sha256       TEXT    NOT NULL UNIQUE,
                     size_bytes   INTEGER NOT NULL,
                     created_at   INTEGER NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS photo_files (
                     path       TEXT    PRIMARY KEY,
                     photo_id   INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
                     size_bytes INTEGER NOT NULL,
                     modified   INTEGER NOT NULL,
                     last_seen  INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_photo_files_photo ON photo_files(photo_id);
                 PRAGMA user_version = 1;
                 COMMIT;",
            )
            .map_err(|error| unavailable(&error))?;
    }

    if current < 2 {
        connection
            .execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS faces (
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
                 CREATE INDEX IF NOT EXISTS idx_faces_photo_model ON faces(photo_id, model);
                 PRAGMA user_version = 2;
                 COMMIT;",
            )
            .map_err(|error| unavailable(&error))?;
    }

    if current < 3 {
        connection
            .execute_batch(
                "BEGIN;
                 ALTER TABLE faces ADD COLUMN lm1_x REAL;
                 ALTER TABLE faces ADD COLUMN lm1_y REAL;
                 ALTER TABLE faces ADD COLUMN lm2_x REAL;
                 ALTER TABLE faces ADD COLUMN lm2_y REAL;
                 ALTER TABLE faces ADD COLUMN lm3_x REAL;
                 ALTER TABLE faces ADD COLUMN lm3_y REAL;
                 ALTER TABLE faces ADD COLUMN lm4_x REAL;
                 ALTER TABLE faces ADD COLUMN lm4_y REAL;
                 ALTER TABLE faces ADD COLUMN lm5_x REAL;
                 ALTER TABLE faces ADD COLUMN lm5_y REAL;
                 CREATE TABLE IF NOT EXISTS embeddings (
                     face_id    INTEGER NOT NULL REFERENCES faces(id) ON DELETE CASCADE,
                     model      TEXT    NOT NULL,
                     vector     BLOB    NOT NULL,
                     created_at INTEGER NOT NULL,
                     PRIMARY KEY (face_id, model)
                 );
                 CREATE INDEX IF NOT EXISTS idx_embeddings_model ON embeddings(model);
                 PRAGMA user_version = 3;
                 COMMIT;",
            )
            .map_err(|error| unavailable(&error))?;
    }

    if current < 4 {
        migrate_clusters(connection)?;
    }

    // Schema 5: Personen.
    if current < 5 {
        migrate_persons(connection)?;
    }

    // Schema 6: Erkennung.
    if current < 6 {
        migrate_recognition(connection)?;
    }

    // Schema 7: untersuchte Fotos je Detektormodell (inkl. 0 Gesichter).
    if current < 7 {
        migrate_detections(connection)?;
    }

    Ok(())
}

/// Führt eine Tabelle für abgeschlossene Detektionsläufe je Foto und Modell ein
/// (Schema 7), damit Fotos mit 0 Gesichtern nicht erneut untersucht werden.
fn migrate_detections(connection: &Connection) -> Result<(), StorageError> {
    connection
        .execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS photo_detections (
                 photo_id   INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
                 model      TEXT    NOT NULL,
                 scanned_at INTEGER NOT NULL,
                 PRIMARY KEY (photo_id, model)
             );
             INSERT OR IGNORE INTO photo_detections (photo_id, model, scanned_at)
             SELECT photo_id, model, MAX(created_at)
               FROM faces
              GROUP BY photo_id, model;
             PRAGMA user_version = 7;
             COMMIT;",
        )
        .map_err(|error| unavailable(&error))?;
    Ok(())
}

/// Legt Gruppen und ihre Mitglieder an (Schema 4).
fn migrate_clusters(connection: &Connection) -> Result<(), StorageError> {
    connection
        .execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS clusters (
                 id         INTEGER PRIMARY KEY,
                 model      TEXT    NOT NULL,
                 method     TEXT    NOT NULL,
                 created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS cluster_members (
                 cluster_id INTEGER NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
                 face_id    INTEGER NOT NULL REFERENCES faces(id) ON DELETE CASCADE,
                 PRIMARY KEY (cluster_id, face_id)
             );
             CREATE INDEX IF NOT EXISTS idx_clusters_model ON clusters(model);
             CREATE INDEX IF NOT EXISTS idx_cluster_members_face ON cluster_members(face_id);
             PRAGMA user_version = 4;
             COMMIT;",
        )
        .map_err(|error| unavailable(&error))?;
    Ok(())
}

/// Legt Personen und die Zuordnung Gruppe → Person an (Schema 5).
///
/// Personen und ihre Gesichter sind dauerhaft, die Zuordnung gehört zur Gruppe
/// und verschwindet mit ihr. Sie liegt deshalb in `clusters` und nicht in einer
/// eigenen Tabelle: Ein Name, der eine Gruppenkennung überlebt, würde nach dem
/// nächsten Lauf auf eine andere Gruppe zeigen — SQLite vergibt `rowid` nach
/// dem Löschen neu.
fn migrate_persons(connection: &Connection) -> Result<(), StorageError> {
    connection
        .execute_batch(
            "BEGIN;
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
             PRAGMA user_version = 5;
             COMMIT;",
        )
        .map_err(|error| unavailable(&error))?;
    Ok(())
}

/// Ergänzt die Herkunft einer Zugehörigkeit (Schema 6).
///
/// `origin` unterscheidet „von Hand benannt" von „erkannt"; `distance` und
/// `reference_face_id` sind die Begründung einer Erkennung. Bestehende Zeilen
/// bekommen `assigned` — das ist die Wahrheit über sie, und es baut nichts um.
fn migrate_recognition(connection: &Connection) -> Result<(), StorageError> {
    connection
        .execute_batch(
            "BEGIN;
             ALTER TABLE person_faces ADD COLUMN origin TEXT NOT NULL DEFAULT 'assigned';
             ALTER TABLE person_faces ADD COLUMN distance REAL;
             ALTER TABLE person_faces ADD COLUMN reference_face_id INTEGER REFERENCES faces(id);
             PRAGMA user_version = 6;
             COMMIT;",
        )
        .map_err(|error| unavailable(&error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use photopersons_domain::{
        ClusterStore, FaceStore, ModelName, PersonStore, PhotoRepository, Sha256Digest, StoredFile,
    };
    use rusqlite::Connection;

    use crate::{SCHEMA_VERSION, SqlitePhotoRepository};

    fn model() -> ModelName {
        ModelName::new("arcface.onnx").expect("Modell")
    }

    // person-assignment AC-1: Ein Bestand mit Schema 4 wird auf 5 gehoben und
    // behält Fotos, Gesichter und Gruppen; die Personentabellen entstehen.
    #[test]
    fn schema_five_migrates_without_loss() {
        let directory = tempfile::tempdir().expect("Verzeichnis");
        let path = directory.path().join("bestand.sqlite");

        {
            // Der alte Stand, unabhängig vom heutigen Code aufgebaut: Genau
            // darum geht es — ein Bestand, den diese Version nicht angelegt hat.
            let connection = Connection::open(&path).expect("alte Datenbank");
            connection
                .execute_batch(
                    "BEGIN;
                     CREATE TABLE photos (
                         id INTEGER PRIMARY KEY, sha256 TEXT NOT NULL UNIQUE,
                         size_bytes INTEGER NOT NULL, created_at INTEGER NOT NULL);
                     CREATE TABLE photo_files (
                         path TEXT PRIMARY KEY,
                         photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
                         size_bytes INTEGER NOT NULL, modified INTEGER NOT NULL,
                         last_seen INTEGER NOT NULL);
                     CREATE TABLE faces (
                         id INTEGER PRIMARY KEY,
                         photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
                         x INTEGER NOT NULL, y INTEGER NOT NULL,
                         width INTEGER NOT NULL, height INTEGER NOT NULL,
                         confidence REAL NOT NULL, model TEXT NOT NULL,
                         created_at INTEGER NOT NULL);
                     CREATE TABLE clusters (
                         id INTEGER PRIMARY KEY, model TEXT NOT NULL,
                         method TEXT NOT NULL, created_at INTEGER NOT NULL);
                     CREATE TABLE cluster_members (
                         cluster_id INTEGER NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
                         face_id INTEGER NOT NULL REFERENCES faces(id) ON DELETE CASCADE,
                         PRIMARY KEY (cluster_id, face_id));
                     INSERT INTO photos VALUES (1, 'aa', 10, 0);
                     INSERT INTO faces (id, photo_id, x, y, width, height, confidence, model, created_at)
                         VALUES (1, 1, 0, 0, 5, 5, 0.9, 'arcface.onnx', 0),
                                (2, 1, 0, 0, 5, 5, 0.9, 'arcface.onnx', 0);
                     INSERT INTO clusters VALUES (1, 'arcface.onnx', 'dbscan', 0);
                     INSERT INTO cluster_members VALUES (1, 1), (1, 2);
                     PRAGMA user_version = 4;
                     COMMIT;",
                )
                .expect("alter Stand");
        }

        let repository = SqlitePhotoRepository::open(&path).expect("Migration");

        assert_eq!(repository.schema_version(), Ok(SCHEMA_VERSION));
        assert_eq!(repository.count(), Ok(1), "Foto bleibt");
        assert_eq!(repository.count_faces(), Ok(2), "Gesichter bleiben");
        assert_eq!(
            repository.clusters(&model()).expect("Gruppen").len(),
            1,
            "Gruppe bleibt"
        );
        assert_eq!(
            repository.persons().expect("Personen"),
            Vec::new(),
            "keine Person erfunden"
        );
    }

    // face-recognition AC-1: Ein Bestand mit Schema 5 (Personen, keine
    // Erkennung) wird auf 6 gehoben; bestehende Zugehörigkeiten gelten als von
    // Hand benannt, nichts geht verloren.
    #[test]
    fn schema_six_migrates_existing_persons() {
        let directory = tempfile::tempdir().expect("Verzeichnis");
        let path = directory.path().join("bestand.sqlite");

        {
            // Stand 5, von Hand aufgebaut: Das ist der Bestand, den diese
            // Version vorher hinterlassen hat.
            let connection = Connection::open(&path).expect("alte Datenbank");
            connection
                .execute_batch(
                    "BEGIN;
                     CREATE TABLE photos (
                         id INTEGER PRIMARY KEY, sha256 TEXT NOT NULL UNIQUE,
                         size_bytes INTEGER NOT NULL, created_at INTEGER NOT NULL);
                     CREATE TABLE faces (
                         id INTEGER PRIMARY KEY,
                         photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
                         x INTEGER NOT NULL, y INTEGER NOT NULL,
                         width INTEGER NOT NULL, height INTEGER NOT NULL,
                         confidence REAL NOT NULL, model TEXT NOT NULL,
                         created_at INTEGER NOT NULL);
                     CREATE TABLE persons (
                         id INTEGER PRIMARY KEY, name TEXT NOT NULL,
                         created_at INTEGER NOT NULL);
                     CREATE TABLE person_faces (
                         person_id INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
                         face_id INTEGER NOT NULL UNIQUE REFERENCES faces(id) ON DELETE CASCADE,
                         PRIMARY KEY (person_id, face_id));
                     INSERT INTO photos VALUES (1, 'aa', 10, 0);
                     INSERT INTO faces (id, photo_id, x, y, width, height, confidence, model, created_at)
                         VALUES (1, 1, 0, 0, 5, 5, 0.9, 'arcface.onnx', 0);
                     INSERT INTO persons VALUES (1, 'Anna', 0);
                     INSERT INTO person_faces VALUES (1, 1);
                     PRAGMA user_version = 5;
                     COMMIT;",
                )
                .expect("alter Stand");
        }

        let repository = SqlitePhotoRepository::open(&path).expect("Migration");

        assert_eq!(repository.schema_version(), Ok(SCHEMA_VERSION));
        let persons = repository.persons().expect("Personen");
        assert_eq!(persons.len(), 1);
        assert_eq!(persons[0].name.as_str(), "Anna");
        assert_eq!(persons[0].face_count(), 1, "Zugehörigkeit bleibt");

        let origin: String = {
            let connection = repository.lock().expect("Sperre");
            connection
                .query_row(
                    "SELECT origin FROM person_faces WHERE face_id = 1",
                    [],
                    |row| row.get(0),
                )
                .expect("Herkunft")
        };
        assert_eq!(origin, "assigned", "bestehende Zugehörigkeit ist benannt");
    }

    // cli-pipeline-correctness AC-1: Schema 7 migriert Altbestände verlustfrei
    // und merkt sich auch Fotos mit 0 Gesichtern, damit detect sie überspringt.
    #[test]
    fn schema_seven_migrates_and_skips_zero_face_photos() {
        let repository = SqlitePhotoRepository::open_in_memory().expect("Bestand");
        assert_eq!(repository.schema_version(), Ok(SCHEMA_VERSION));

        let digest = Sha256Digest::from_hex(&format!("{:02x}", 11_u8).repeat(32)).expect("Hash");
        let photo_id = repository.upsert_photo(&digest, 1024).expect("Foto");
        repository
            .save_file(&StoredFile::new("/a/leer.jpg".to_owned(), photo_id, 500, 1))
            .expect("Fundstelle");
        let detector = ModelName::new("retinaface.onnx").expect("Modell");

        assert_eq!(
            repository
                .photos_without_faces(&detector)
                .expect("offen")
                .len(),
            1
        );
        // 0 Gesichter speichern: Foto gilt für dieses Modell als untersucht.
        assert_eq!(repository.save_faces(photo_id, &detector, &[]), Ok(0));
        assert!(
            repository
                .photos_without_faces(&detector)
                .expect("offen")
                .is_empty(),
            "Foto ohne Gesichter darf nicht erneut untersucht werden"
        );

        // Ein anderes Detektormodell sieht das Foto weiterhin als offen.
        let other = ModelName::new("scrfd.onnx").expect("anderes Modell");
        assert_eq!(
            repository
                .photos_without_faces(&other)
                .expect("offen")
                .len(),
            1
        );
    }
}
