//! SQLite-Adapter für den Fotobestand.
//!
//! Eine Datenbank, zwei Tabellen: `photos` führt Bilder über ihre Prüfsumme,
//! `photo_files` führt die Fundstellen. Die Trennung ist der Grund, warum
//! dieselbe Bilddatei unter drei Pfaden nur einmal gezählt wird und trotzdem
//! beim nächsten Lauf nicht dreimal gehasht werden muss.
//!
//! Der Adapter ist der einzige Ort im Projekt, der `rusqlite` kennt. Der Kern
//! sieht nur den Port (`constitution.md`, Architektur 1, 2 und 6).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use photopersons_domain::{
    ClusterId, ClusterStore, DetectedFace, Embedding, EmbeddingScope, EmbeddingStore, ExportPerson,
    ExportPhoto, ExportStore, FaceBox, FaceId, FaceStore, FaceToEmbed, Landmarks, ModelName,
    PersonId, PersonName, PersonStore, PhotoId, PhotoRepository, PhotoToProcess, RecognitionStore,
    Reference, ReferenceScope, ScanBatchEntry, ScanBatchOutcome, Sha256Digest, StorageError,
    StoredCluster, StoredFace, StoredFile, StoredPerson, UnassignedFaces,
};
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};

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

/// Fotobestand in einer SQLite-Datei.
#[derive(Debug)]
pub struct SqlitePhotoRepository {
    connection: Mutex<Connection>,
    origin: PathBuf,
}

impl SqlitePhotoRepository {
    /// Öffnet oder legt den Bestand an.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn die Datei nicht zu öffnen
    /// ist, das Schema nicht angelegt werden kann oder einer neueren Version
    /// entstammt, als dieser Adapter kennt.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            create_private_dir(parent)?;
        }
        ensure_private_db_file(path)?;
        let connection = Connection::open(path)
            .map_err(|error| StorageError::Unavailable(format!("open: {error}")))?;
        let repository = Self::from_connection(connection, path.to_path_buf())?;
        harden_sidecars(path)?;
        Ok(repository)
    }

    /// Öffnet einen Bestand ohne Datei, nur für Tests und Werkzeuge.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn das Schema nicht angelegt
    /// werden kann.
    pub fn open_in_memory() -> Result<Self, StorageError> {
        let connection = Connection::open_in_memory()
            .map_err(|error| StorageError::Unavailable(format!("open: {error}")))?;
        Self::from_connection(connection, PathBuf::from(":memory:"))
    }

    fn from_connection(connection: Connection, origin: PathBuf) -> Result<Self, StorageError> {
        connection
            .busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|error| unavailable(&error))?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;",
            )
            .map_err(|error| unavailable(&error))?;
        migrate(&connection)?;
        Ok(Self {
            connection: Mutex::new(connection),
            origin,
        })
    }

    /// Das Schema, das dieser Adapter anlegt und erwartet.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn die Version nicht lesbar ist.
    pub fn schema_version(&self) -> Result<i64, StorageError> {
        let connection = self.lock()?;
        version(&connection)
    }

    /// Wo der Bestand liegt.
    #[must_use]
    pub fn origin(&self) -> &Path {
        &self.origin
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, StorageError> {
        self.connection
            .lock()
            .map_err(|_| StorageError::Unavailable("Verbindungssperre vergiftet".to_owned()))
    }

    fn rows(&self, sql: &str) -> Result<u64, StorageError> {
        let connection = self.lock()?;
        let count: i64 = connection
            .query_row(sql, [], |row| row.get(0))
            .map_err(|error| unavailable(&error))?;
        Ok(u64::try_from(count).unwrap_or(0))
    }
}

fn unavailable(error: &rusqlite::Error) -> StorageError {
    StorageError::Unavailable(error.to_string())
}

/// Legt fehlende Elternverzeichnisse an (unter Unix privat mit `0700`).
fn create_private_dir(parent: &Path) -> Result<(), StorageError> {
    if parent.exists() {
        return Ok(());
    }
    #[cfg(unix)]
    let result = {
        use std::os::unix::fs::DirBuilderExt as _;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(parent)
    };
    #[cfg(not(unix))]
    let result = std::fs::create_dir_all(parent);

    result.map_err(|error| {
        StorageError::Unavailable(format!(
            "Verzeichnis {} lässt sich nicht anlegen: {error}",
            parent.display()
        ))
    })
}

/// Erstellt eine neue Datenbankdatei atomar mit `0600` oder verengt eine
/// bestehende auf `0600` (`constitution.md`, Security 2).
#[cfg(unix)]
fn ensure_private_db_file(path: &Path) -> Result<(), StorageError> {
    use std::fs::{OpenOptions, Permissions};
    use std::io::ErrorKind;
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};

    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            std::fs::set_permissions(path, Permissions::from_mode(0o600)).map_err(|err| {
                StorageError::Unavailable(format!(
                    "Dateirechte 0600 für {} ließen sich nicht setzen: {err}",
                    path.display()
                ))
            })
        }
        Err(error) => Err(StorageError::Unavailable(format!(
            "Datenbankdatei {} lässt sich nicht anlegen: {error}",
            path.display()
        ))),
    }
}

#[cfg(not(unix))]
fn ensure_private_db_file(_path: &Path) -> Result<(), StorageError> {
    Ok(())
}

/// Verengt vorhandene SQLite-Nebendateien (`-wal`, `-shm`) unter Unix auf `0600`.
#[cfg(unix)]
fn harden_sidecars(path: &Path) -> Result<(), StorageError> {
    use std::ffi::OsString;
    use std::fs::Permissions;
    use std::io::ErrorKind;
    use std::os::unix::fs::PermissionsExt as _;

    for suffix in ["-wal", "-shm"] {
        let mut sidecar = OsString::from(path.as_os_str());
        sidecar.push(suffix);
        let sidecar_path = PathBuf::from(sidecar);
        match std::fs::set_permissions(&sidecar_path, Permissions::from_mode(0o600)) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(StorageError::Unavailable(format!(
                    "Dateirechte 0600 für {} ließen sich nicht setzen: {error}",
                    sidecar_path.display()
                )));
            }
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn harden_sidecars(_path: &Path) -> Result<(), StorageError> {
    Ok(())
}

fn version(connection: &Connection) -> Result<i64, StorageError> {
    connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|error| unavailable(&error))
}

/// Legt das Schema an oder prüft, dass es zur erwarteten Version passt.
fn migrate(connection: &Connection) -> Result<(), StorageError> {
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

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

impl PhotoRepository for SqlitePhotoRepository {
    fn upsert_photo(
        &self,
        digest: &Sha256Digest,
        size_bytes: u64,
    ) -> Result<PhotoId, StorageError> {
        let connection = self.lock()?;
        let hex = digest.to_hex();
        let size = i64::try_from(size_bytes).unwrap_or(i64::MAX);
        connection
            .execute(
                "INSERT INTO photos (sha256, size_bytes, created_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(sha256) DO NOTHING",
                params![hex, size, now()],
            )
            .map_err(|error| unavailable(&error))?;
        let id: i64 = connection
            .query_row(
                "SELECT id FROM photos WHERE sha256 = ?1",
                params![hex],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;
        Ok(PhotoId::new(u64::try_from(id).unwrap_or(0)))
    }

    fn find_by_digest(&self, digest: &Sha256Digest) -> Result<Option<PhotoId>, StorageError> {
        let connection = self.lock()?;
        let id: Option<i64> = connection
            .query_row(
                "SELECT id FROM photos WHERE sha256 = ?1",
                params![digest.to_hex()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| unavailable(&error))?;
        Ok(id.map(|id| PhotoId::new(u64::try_from(id).unwrap_or(0))))
    }

    fn count(&self) -> Result<u64, StorageError> {
        self.rows("SELECT COUNT(*) FROM photos")
    }

    fn find_file(&self, path: &str) -> Result<Option<StoredFile>, StorageError> {
        let connection = self.lock()?;
        let found = connection
            .query_row(
                "SELECT photo_id, size_bytes, modified FROM photo_files WHERE path = ?1",
                params![path],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| unavailable(&error))?;

        Ok(found.map(|(photo, size, modified)| {
            StoredFile::new(
                path.to_owned(),
                PhotoId::new(u64::try_from(photo).unwrap_or(0)),
                u64::try_from(size).unwrap_or(0),
                u64::try_from(modified).unwrap_or(0),
            )
        }))
    }

    fn save_file(&self, file: &StoredFile) -> Result<(), StorageError> {
        let connection = self.lock()?;
        connection
            .execute(
                "INSERT INTO photo_files (path, photo_id, size_bytes, modified, last_seen)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(path) DO UPDATE SET
                     photo_id   = excluded.photo_id,
                     size_bytes = excluded.size_bytes,
                     modified   = excluded.modified,
                     last_seen  = excluded.last_seen",
                params![
                    file.path,
                    i64::try_from(file.photo.get()).unwrap_or(0),
                    i64::try_from(file.size_bytes).unwrap_or(i64::MAX),
                    i64::try_from(file.modified).unwrap_or(i64::MAX),
                    now()
                ],
            )
            .map_err(|error| unavailable(&error))?;
        Ok(())
    }

    fn count_files(&self) -> Result<u64, StorageError> {
        self.rows("SELECT COUNT(*) FROM photo_files")
    }

    fn save_scan_batch(
        &self,
        entries: &[ScanBatchEntry],
    ) -> Result<ScanBatchOutcome, StorageError> {
        if entries.is_empty() {
            return Ok(ScanBatchOutcome::default());
        }
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| unavailable(&error))?;

        let timestamp = now();
        let mut outcome = ScanBatchOutcome::default();
        {
            let mut find_photo = transaction
                .prepare("SELECT id FROM photos WHERE sha256 = ?1")
                .map_err(|error| unavailable(&error))?;
            let mut insert_photo = transaction
                .prepare(
                    "INSERT INTO photos (sha256, size_bytes, created_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(sha256) DO NOTHING",
                )
                .map_err(|error| unavailable(&error))?;
            let mut upsert_file = transaction
                .prepare(
                    "INSERT INTO photo_files (path, photo_id, size_bytes, modified, last_seen)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(path) DO UPDATE SET
                         photo_id   = excluded.photo_id,
                         size_bytes = excluded.size_bytes,
                         modified   = excluded.modified,
                         last_seen  = excluded.last_seen",
                )
                .map_err(|error| unavailable(&error))?;

            for entry in entries {
                let hex = entry.digest.to_hex();
                let size = i64::try_from(entry.file.size_bytes).unwrap_or(i64::MAX);
                let modified = i64::try_from(entry.file.modified).unwrap_or(i64::MAX);

                let existing: Option<i64> = find_photo
                    .query_row(params![hex], |row| row.get(0))
                    .optional()
                    .map_err(|error| unavailable(&error))?;
                let content_known = existing.is_some();

                let photo_id = if let Some(id) = existing {
                    id
                } else {
                    insert_photo
                        .execute(params![hex, size, timestamp])
                        .map_err(|error| unavailable(&error))?;
                    find_photo
                        .query_row(params![hex], |row| row.get(0))
                        .map_err(|error| unavailable(&error))?
                };

                upsert_file
                    .execute(params![
                        entry.file.path,
                        photo_id,
                        size,
                        modified,
                        timestamp
                    ])
                    .map_err(|error| unavailable(&error))?;

                if entry.known_path {
                    outcome.changed += 1;
                } else if content_known {
                    outcome.duplicates += 1;
                } else {
                    outcome.added += 1;
                }
            }
        }

        transaction.commit().map_err(|error| unavailable(&error))?;
        Ok(outcome)
    }
}

impl FaceStore for SqlitePhotoRepository {
    fn photos_without_faces(&self, model: &ModelName) -> Result<Vec<PhotoToProcess>, StorageError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT p.id,
                        (SELECT f.path FROM photo_files f
                          WHERE f.photo_id = p.id
                          ORDER BY f.path LIMIT 1)
                 FROM photos p
                 WHERE NOT EXISTS (
                     SELECT 1 FROM photo_detections done
                      WHERE done.photo_id = p.id AND done.model = ?1
                 )
                   AND NOT EXISTS (
                     SELECT 1 FROM faces known
                      WHERE known.photo_id = p.id AND known.model = ?1
                 )
                 ORDER BY p.id",
            )
            .map_err(|error| unavailable(&error))?;

        let rows = statement
            .query_map(params![model.as_str()], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .map_err(|error| unavailable(&error))?;

        let mut pending = Vec::new();
        for row in rows {
            let (id, path) = row.map_err(|error| unavailable(&error))?;
            // Fotos ohne Fundstelle können nicht gelesen werden; sie werden
            // übergangen, nicht als Fehler gemeldet.
            if let Some(path) = path {
                pending.push(PhotoToProcess::new(
                    PhotoId::new(u64::try_from(id).unwrap_or(0)),
                    path,
                ));
            }
        }
        Ok(pending)
    }

    fn save_faces(
        &self,
        photo: PhotoId,
        model: &ModelName,
        faces: &[DetectedFace],
    ) -> Result<usize, StorageError> {
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| unavailable(&error))?;
        transaction
            .execute(
                "DELETE FROM faces WHERE photo_id = ?1 AND model = ?2",
                params![i64::try_from(photo.get()).unwrap_or(0), model.as_str()],
            )
            .map_err(|error| unavailable(&error))?;

        {
            let mut insert = transaction
                .prepare(
                    "INSERT INTO faces
                         (photo_id, x, y, width, height, confidence, model, created_at,
                          lm1_x, lm1_y, lm2_x, lm2_y, lm3_x, lm3_y, lm4_x, lm4_y, lm5_x, lm5_y)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                             ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
                )
                .map_err(|error| unavailable(&error))?;
            for face in faces {
                // Landmarken sind optional; ohne sie bleiben die Spalten leer
                // und das Gesicht bekommt kein Embedding (AC-1, AC-7).
                let points = face.landmarks().map(Landmarks::to_flat);
                let at =
                    |index: usize| -> Option<f64> { points.map(|values| f64::from(values[index])) };
                insert
                    .execute(params![
                        i64::try_from(photo.get()).unwrap_or(0),
                        i64::from(face.area().x()),
                        i64::from(face.area().y()),
                        i64::from(face.area().width()),
                        i64::from(face.area().height()),
                        f64::from(face.confidence()),
                        model.as_str(),
                        now(),
                        at(0),
                        at(1),
                        at(2),
                        at(3),
                        at(4),
                        at(5),
                        at(6),
                        at(7),
                        at(8),
                        at(9)
                    ])
                    .map_err(|error| unavailable(&error))?;
            }
        }

        transaction
            .execute(
                "INSERT INTO photo_detections (photo_id, model, scanned_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(photo_id, model) DO UPDATE SET
                     scanned_at = excluded.scanned_at",
                params![
                    i64::try_from(photo.get()).unwrap_or(0),
                    model.as_str(),
                    now()
                ],
            )
            .map_err(|error| unavailable(&error))?;

        transaction.commit().map_err(|error| unavailable(&error))?;
        Ok(faces.len())
    }

    fn faces_of(
        &self,
        photo: PhotoId,
        model: &ModelName,
    ) -> Result<Vec<(FaceId, StoredFace)>, StorageError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT id, x, y, width, height, confidence,
                        lm1_x, lm1_y, lm2_x, lm2_y, lm3_x, lm3_y, lm4_x, lm4_y, lm5_x, lm5_y
                   FROM faces
                  WHERE photo_id = ?1 AND model = ?2
                  ORDER BY id",
            )
            .map_err(|error| unavailable(&error))?;

        let rows = statement
            .query_map(
                params![i64::try_from(photo.get()).unwrap_or(0), model.as_str()],
                |row| {
                    let mut values = Vec::with_capacity(5);
                    for index in 0..5 {
                        values.push(row.get::<_, i64>(index)?);
                    }
                    // `confidence` ist REAL. Sie als Ganzzahl zu lesen ließ jede
                    // Abfrage mit Treffern scheitern — aufgefallen erst, als der
                    // Adapter eigene Tests bekam.
                    let confidence = row.get::<_, f64>(5)?;
                    let mut flat = Vec::with_capacity(10);
                    for index in 6..16 {
                        flat.push(row.get::<_, Option<f64>>(index)?);
                    }
                    Ok((values, confidence, flat))
                },
            )
            .map_err(|error| unavailable(&error))?;

        let mut faces = Vec::new();
        for row in rows {
            let (values, confidence, flat) = row.map_err(|error| unavailable(&error))?;
            let area = FaceBox::new(
                u32::try_from(values[1]).unwrap_or(0),
                u32::try_from(values[2]).unwrap_or(0),
                u32::try_from(values[3]).unwrap_or(0),
                u32::try_from(values[4]).unwrap_or(0),
            )
            .map_err(|error| StorageError::Unavailable(error.to_string()))?;
            // Die Zuversicht wurde als f64 gespeichert; sie stammt aus einem
            // f32 und kehrt dahin zurück.
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            let confidence = confidence as f32;
            let mut stored = StoredFace::new(photo, area, confidence, model.clone());
            if flat.iter().all(Option::is_some) {
                // Landmarken wurden als f64 gespeichert; sie stammen aus einem
                // f32 und kehren dahin zurück.
                #[allow(clippy::cast_possible_truncation)]
                let points: Vec<f32> = flat.iter().flatten().map(|value| *value as f32).collect();
                if let Ok(Some(landmarks)) = Landmarks::from_flat(&points) {
                    stored = stored.with_landmarks(landmarks);
                }
            }
            faces.push((FaceId::new(u64::try_from(values[0]).unwrap_or(0)), stored));
        }
        Ok(faces)
    }

    fn count_photos(&self) -> Result<u64, StorageError> {
        self.rows("SELECT COUNT(*) FROM photos")
    }

    fn count_faces(&self) -> Result<u64, StorageError> {
        self.rows("SELECT COUNT(*) FROM faces")
    }
}

/// Packt einen Vektor als Bytes: 512 Werte, je vier Byte, kleinste zuerst.
///
/// Ein BLOB statt 512 Spalten: Die Zahl der Dimensionen gehört zum Modell, nicht
/// zum Schema — ein anderes Modell mit anderer Dimension soll keine Migration
/// erzwingen.
fn pack_embedding(embedding: &Embedding) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(embedding.values().len() * 4);
    for value in embedding.values() {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn unpack_embedding(bytes: &[u8], model: &ModelName) -> Result<Embedding, StorageError> {
    if bytes.len() % 4 != 0 {
        return Err(StorageError::Unavailable(
            "Der gespeicherte Vektor hat keine gültige Länge.".to_owned(),
        ));
    }
    let values = bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect::<Vec<f32>>();
    Embedding::from_stored(values, model.clone())
        .map_err(|error| StorageError::Unavailable(error.to_string()))
}

impl EmbeddingStore for SqlitePhotoRepository {
    fn embedding_scope(&self, model: &ModelName) -> Result<EmbeddingScope, StorageError> {
        let connection = self.lock()?;

        // Ein Gesicht braucht eine lesbare Fundstelle: Ohne Pfad gibt es kein
        // Bild und damit keinen Ausschnitt.
        let mut statement = connection
            .prepare(
                "SELECT f.id, f.photo_id,
                        (SELECT pf.path FROM photo_files pf
                          WHERE pf.photo_id = f.photo_id
                          ORDER BY pf.path LIMIT 1),
                        f.x, f.y, f.width, f.height,
                        f.lm1_x, f.lm1_y, f.lm2_x, f.lm2_y, f.lm3_x, f.lm3_y,
                        f.lm4_x, f.lm4_y, f.lm5_x, f.lm5_y
                   FROM faces f
                  WHERE f.lm1_x IS NOT NULL
                    AND NOT EXISTS (
                        SELECT 1 FROM embeddings e
                         WHERE e.face_id = f.id AND e.model = ?1
                    )
                  ORDER BY f.id",
            )
            .map_err(|error| unavailable(&error))?;

        let rows = statement
            .query_map(params![model.as_str()], |row| {
                let id = row.get::<_, i64>(0)?;
                let photo = row.get::<_, i64>(1)?;
                let path = row.get::<_, Option<String>>(2)?;
                let x = row.get::<_, i64>(3)?;
                let y = row.get::<_, i64>(4)?;
                let width = row.get::<_, i64>(5)?;
                let height = row.get::<_, i64>(6)?;
                let mut flat = Vec::with_capacity(10);
                for index in 7..17 {
                    flat.push(row.get::<_, Option<f64>>(index)?);
                }
                Ok((id, photo, path, x, y, width, height, flat))
            })
            .map_err(|error| unavailable(&error))?;

        let mut pending = Vec::new();
        for row in rows {
            let (id, photo, path, x, y, width, height, flat) =
                row.map_err(|error| unavailable(&error))?;
            let Some(path) = path else {
                // Ohne Fundstelle ist das Gesicht nicht erreichbar; es zählt
                // wie ein Gesicht ohne Landmarken, weil es nicht bearbeitet
                // werden kann.
                continue;
            };
            // Landmarken wurden als f64 gespeichert; sie stammen aus einem
            // f32 und kehren dahin zurück.
            #[allow(clippy::cast_possible_truncation)]
            let points: Vec<f32> = flat.iter().flatten().map(|value| *value as f32).collect();
            let Ok(Some(landmarks)) = Landmarks::from_flat(&points) else {
                continue;
            };
            let area = FaceBox::new(
                u32::try_from(x).unwrap_or(0),
                u32::try_from(y).unwrap_or(0),
                u32::try_from(width).unwrap_or(0),
                u32::try_from(height).unwrap_or(0),
            )
            .map_err(|error| StorageError::Unavailable(error.to_string()))?;
            pending.push(FaceToEmbed::new(
                FaceId::new(u64::try_from(id).unwrap_or(0)),
                PhotoId::new(u64::try_from(photo).unwrap_or(0)),
                path,
                area,
                landmarks,
            ));
        }

        let skipped: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM embeddings WHERE model = ?1",
                params![model.as_str()],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;
        let no_landmarks: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM faces
                  WHERE lm1_x IS NULL
                    AND NOT EXISTS (
                        SELECT 1 FROM embeddings e
                         WHERE e.face_id = faces.id AND e.model = ?1
                    )",
                params![model.as_str()],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;

        Ok(EmbeddingScope {
            pending,
            skipped: u64::try_from(skipped).unwrap_or(0),
            no_landmarks: u64::try_from(no_landmarks).unwrap_or(0),
        })
    }

    fn save_embedding(
        &self,
        face: FaceId,
        model: &ModelName,
        embedding: &Embedding,
    ) -> Result<(), StorageError> {
        let connection = self.lock()?;
        connection
            .execute(
                "INSERT INTO embeddings (face_id, model, vector, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(face_id, model) DO UPDATE SET
                     vector     = excluded.vector,
                     created_at = excluded.created_at",
                params![
                    i64::try_from(face.get()).unwrap_or(0),
                    model.as_str(),
                    pack_embedding(embedding),
                    now()
                ],
            )
            .map_err(|error| unavailable(&error))?;
        Ok(())
    }

    fn embedding_of(
        &self,
        face: FaceId,
        model: &ModelName,
    ) -> Result<Option<Embedding>, StorageError> {
        let connection = self.lock()?;
        let stored: Option<Vec<u8>> = connection
            .query_row(
                "SELECT vector FROM embeddings WHERE face_id = ?1 AND model = ?2",
                params![i64::try_from(face.get()).unwrap_or(0), model.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| unavailable(&error))?;

        match stored {
            Some(bytes) => unpack_embedding(&bytes, model).map(Some),
            None => Ok(None),
        }
    }
}

impl ClusterStore for SqlitePhotoRepository {
    fn embeddings_for_clustering(
        &self,
        model: &ModelName,
    ) -> Result<Vec<(FaceId, Embedding)>, StorageError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT face_id, vector FROM embeddings
                  WHERE model = ?1
                  ORDER BY face_id",
            )
            .map_err(|error| unavailable(&error))?;

        let rows = statement
            .query_map(params![model.as_str()], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .map_err(|error| unavailable(&error))?;

        let mut vectors = Vec::new();
        for row in rows {
            let (face, bytes) = row.map_err(|error| unavailable(&error))?;
            // Ein Vektor, der nicht zur vereinbarten Dimension passt, würde
            // jede Distanz verfälschen; er wird gemeldet, nicht übergangen.
            let embedding = unpack_embedding(&bytes, model)?;
            vectors.push((FaceId::new(u64::try_from(face).unwrap_or(0)), embedding));
        }
        Ok(vectors)
    }

    fn replace_clusters(
        &self,
        model: &ModelName,
        method: &str,
        clusters: &[Vec<FaceId>],
    ) -> Result<(), StorageError> {
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| unavailable(&error))?;

        // Alte Gruppen dieses Modells entfernen; die Mitglieder verschwinden
        // über den Fremdschlüssel mit.
        transaction
            .execute(
                "DELETE FROM clusters WHERE model = ?1",
                params![model.as_str()],
            )
            .map_err(|error| unavailable(&error))?;

        for faces in clusters {
            transaction
                .execute(
                    "INSERT INTO clusters (model, method, created_at) VALUES (?1, ?2, ?3)",
                    params![model.as_str(), method, now()],
                )
                .map_err(|error| unavailable(&error))?;
            let cluster = transaction.last_insert_rowid();

            {
                let mut insert = transaction
                    .prepare("INSERT INTO cluster_members (cluster_id, face_id) VALUES (?1, ?2)")
                    .map_err(|error| unavailable(&error))?;
                for face in faces {
                    insert
                        .execute(params![cluster, i64::try_from(face.get()).unwrap_or(0)])
                        .map_err(|error| unavailable(&error))?;
                }
            }
        }

        transaction.commit().map_err(|error| unavailable(&error))?;
        Ok(())
    }

    fn clusters(&self, model: &ModelName) -> Result<Vec<StoredCluster>, StorageError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT c.id, m.face_id
                   FROM clusters c
                   LEFT JOIN cluster_members m ON m.cluster_id = c.id
                  WHERE c.model = ?1
                  ORDER BY c.id, m.face_id",
            )
            .map_err(|error| unavailable(&error))?;

        let rows = statement
            .query_map(params![model.as_str()], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?))
            })
            .map_err(|error| unavailable(&error))?;

        let mut clusters: Vec<StoredCluster> = Vec::new();
        for row in rows {
            let (id, face) = row.map_err(|error| unavailable(&error))?;
            let id = ClusterId::new(u64::try_from(id).unwrap_or(0));
            if clusters.last().map(|cluster| cluster.id) != Some(id) {
                clusters.push(StoredCluster {
                    id,
                    faces: Vec::new(),
                });
            }
            if let Some(face) = face {
                if let Some(cluster) = clusters.last_mut() {
                    cluster
                        .faces
                        .push(FaceId::new(u64::try_from(face).unwrap_or(0)));
                }
            }
        }
        Ok(clusters)
    }
}

/// Verdichtet einen Constraint-Verstoß auf [`StorageError::Conflict`].
///
/// Ein doppelter Name ist ein fachlicher Konflikt, den die Anwendung als
/// solchen behandeln soll — keine technische Störung.
fn conflict_or(error: &rusqlite::Error) -> StorageError {
    if let rusqlite::Error::SqliteFailure(failure, _) = error
        && failure.code == ErrorCode::ConstraintViolation
    {
        return StorageError::Conflict;
    }
    unavailable(error)
}

fn person_id(value: i64) -> PersonId {
    PersonId::new(u64::try_from(value).unwrap_or(0))
}

fn face_id(value: i64) -> FaceId {
    FaceId::new(u64::try_from(value).unwrap_or(0))
}

/// Baut Personen aus Zeilen der Form (person, name, gesicht, foto).
///
/// Personen ohne Gesichter kommen mit leerem `gesicht` an; die Fotos werden
/// über ein Set gezählt, damit ein Gesicht mit zwei Fundstellen nicht doppelt
/// zählt.
fn collect_persons(
    rows: impl Iterator<Item = Result<(i64, String, Option<i64>, Option<i64>), rusqlite::Error>>,
) -> Result<Vec<StoredPerson>, StorageError> {
    let mut persons: Vec<(PersonId, PersonName, Vec<FaceId>, BTreeSet<i64>)> = Vec::new();

    for row in rows {
        let (person, name, face, photo) = row.map_err(|error| unavailable(&error))?;
        let id = person_id(person);
        if persons.last().map(|entry| entry.0) != Some(id) {
            let name = PersonName::parse(&name)
                .map_err(|error| StorageError::Unavailable(error.to_string()))?;
            persons.push((id, name, Vec::new(), BTreeSet::new()));
        }
        if let Some(entry) = persons.last_mut() {
            if let Some(face) = face {
                entry.2.push(face_id(face));
            }
            if let Some(photo) = photo {
                entry.3.insert(photo);
            }
        }
    }

    let mut stored: Vec<StoredPerson> = persons
        .into_iter()
        .map(|(id, name, faces, photos)| StoredPerson {
            id,
            name,
            faces,
            photos: u64::try_from(photos.len()).unwrap_or(0),
        })
        .collect();
    stored.sort_by(|left, right| {
        right
            .faces
            .len()
            .cmp(&left.faces.len())
            .then(left.id.cmp(&right.id))
    });
    Ok(stored)
}

impl PersonStore for SqlitePhotoRepository {
    fn person_by_name(&self, name: &PersonName) -> Result<Option<PersonId>, StorageError> {
        let connection = self.lock()?;
        let found: Option<i64> = connection
            .query_row(
                "SELECT id FROM persons WHERE name = ?1",
                params![name.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| unavailable(&error))?;
        Ok(found.map(person_id))
    }

    fn create_person(&self, name: &PersonName) -> Result<PersonId, StorageError> {
        let connection = self.lock()?;
        connection
            .execute(
                "INSERT INTO persons (name, created_at) VALUES (?1, ?2)",
                params![name.as_str(), now()],
            )
            .map_err(|error| conflict_or(&error))?;
        Ok(person_id(connection.last_insert_rowid()))
    }

    fn rename_person(&self, person: PersonId, name: &PersonName) -> Result<(), StorageError> {
        let connection = self.lock()?;
        let changed = connection
            .execute(
                "UPDATE persons SET name = ?1 WHERE id = ?2",
                params![name.as_str(), i64::try_from(person.get()).unwrap_or(0)],
            )
            .map_err(|error| conflict_or(&error))?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!(
                "Die Person {person} gibt es nicht."
            )));
        }
        Ok(())
    }

    fn cluster_faces(&self, cluster: ClusterId) -> Result<Vec<FaceId>, StorageError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT face_id FROM cluster_members
                  WHERE cluster_id = ?1
                  ORDER BY face_id",
            )
            .map_err(|error| unavailable(&error))?;
        let rows = statement
            .query_map(params![i64::try_from(cluster.get()).unwrap_or(0)], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|error| unavailable(&error))?;

        let mut faces = Vec::new();
        for row in rows {
            faces.push(face_id(row.map_err(|error| unavailable(&error))?));
        }
        Ok(faces)
    }

    fn has_cluster(&self, cluster: ClusterId) -> Result<bool, StorageError> {
        let connection = self.lock()?;
        let exists: i64 = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM clusters WHERE id = ?1)",
                params![i64::try_from(cluster.get()).unwrap_or(0)],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;
        Ok(exists != 0)
    }

    fn assign_cluster(&self, cluster: ClusterId, person: PersonId) -> Result<usize, StorageError> {
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| unavailable(&error))?;

        let cluster_value = i64::try_from(cluster.get()).unwrap_or(0);
        let person_value = i64::try_from(person.get()).unwrap_or(0);

        let exists: i64 = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM persons WHERE id = ?1)",
                params![person_value],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;
        if exists == 0 {
            return Err(StorageError::NotFound(format!(
                "Die Person {person} gibt es nicht."
            )));
        }

        transaction
            .execute(
                "UPDATE clusters SET person_id = ?1 WHERE id = ?2",
                params![person_value, cluster_value],
            )
            .map_err(|error| unavailable(&error))?;

        // `DO NOTHING` statt Überschreiben: Ein Gesicht, das schon zu einer
        // anderen Person gehört, bleibt dort. Die Person, die es führt, wurde
        // ausdrücklich benannt; eine zweite Benennung soll sie nicht aushebeln.
        transaction
            .execute(
                "INSERT INTO person_faces (person_id, face_id)
                 SELECT ?1, cm.face_id FROM cluster_members cm
                  WHERE cm.cluster_id = ?2
                 ON CONFLICT(face_id) DO NOTHING",
                params![person_value, cluster_value],
            )
            .map_err(|error| unavailable(&error))?;

        let taken: i64 = transaction
            .query_row(
                "SELECT COUNT(*) FROM cluster_members cm
                   JOIN person_faces pf ON pf.face_id = cm.face_id
                  WHERE cm.cluster_id = ?1 AND pf.person_id = ?2",
                params![cluster_value, person_value],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;

        transaction.commit().map_err(|error| unavailable(&error))?;
        Ok(usize::try_from(taken).unwrap_or(0))
    }

    fn add_faces(&self, person: PersonId, faces: &[FaceId]) -> Result<usize, StorageError> {
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| unavailable(&error))?;

        let person_value = i64::try_from(person.get()).unwrap_or(0);
        let mut added = 0_usize;
        {
            let mut insert = transaction
                .prepare(
                    "INSERT INTO person_faces (person_id, face_id) VALUES (?1, ?2)
                     ON CONFLICT(face_id) DO NOTHING",
                )
                .map_err(|error| unavailable(&error))?;
            for face in faces {
                added += insert
                    .execute(params![
                        person_value,
                        i64::try_from(face.get()).unwrap_or(0)
                    ])
                    .map_err(|error| unavailable(&error))?;
            }
        }

        transaction.commit().map_err(|error| unavailable(&error))?;
        Ok(added)
    }

    fn merge_persons(&self, target: PersonId, source: PersonId) -> Result<usize, StorageError> {
        if target == source {
            return Err(StorageError::Unavailable(format!(
                "Person {target} lässt sich nicht mit sich selbst zusammenführen."
            )));
        }

        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| unavailable(&error))?;

        let target_value = i64::try_from(target.get()).unwrap_or(0);
        let source_value = i64::try_from(source.get()).unwrap_or(0);

        let target_exists: i64 = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM persons WHERE id = ?1)",
                params![target_value],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;
        if target_exists == 0 {
            return Err(StorageError::NotFound(format!(
                "Die Person {target} gibt es nicht."
            )));
        }
        let source_exists: i64 = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM persons WHERE id = ?1)",
                params![source_value],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;
        if source_exists == 0 {
            return Err(StorageError::NotFound(format!(
                "Die Person {source} gibt es nicht."
            )));
        }

        let moved = transaction
            .execute(
                "UPDATE person_faces SET person_id = ?1 WHERE person_id = ?2",
                params![target_value, source_value],
            )
            .map_err(|error| unavailable(&error))?;

        transaction
            .execute(
                "UPDATE clusters SET person_id = ?1 WHERE person_id = ?2",
                params![target_value, source_value],
            )
            .map_err(|error| unavailable(&error))?;

        transaction
            .execute("DELETE FROM persons WHERE id = ?1", params![source_value])
            .map_err(|error| unavailable(&error))?;

        transaction.commit().map_err(|error| unavailable(&error))?;
        Ok(moved)
    }

    fn persons(&self) -> Result<Vec<StoredPerson>, StorageError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT p.id, p.name, pf.face_id, f.photo_id
                   FROM persons p
                   LEFT JOIN person_faces pf ON pf.person_id = p.id
                   LEFT JOIN faces f ON f.id = pf.face_id
                  ORDER BY p.id, pf.face_id",
            )
            .map_err(|error| unavailable(&error))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                ))
            })
            .map_err(|error| unavailable(&error))?;

        collect_persons(rows)
    }

    fn persons_without_cluster(
        &self,
        model: &ModelName,
    ) -> Result<Vec<StoredPerson>, StorageError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT p.id, p.name, pf.face_id, f.photo_id
                   FROM persons p
                   JOIN person_faces pf ON pf.person_id = p.id
                   LEFT JOIN faces f ON f.id = pf.face_id
                  WHERE NOT EXISTS (
                      SELECT 1 FROM cluster_members cm
                        JOIN clusters c ON c.id = cm.cluster_id
                       WHERE c.model = ?1 AND cm.face_id = pf.face_id
                  )
                  ORDER BY p.id, pf.face_id",
            )
            .map_err(|error| unavailable(&error))?;
        let rows = statement
            .query_map(params![model.as_str()], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                ))
            })
            .map_err(|error| unavailable(&error))?;

        collect_persons(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photopersons_domain::{FaceBox, PersonName};

    fn repo() -> SqlitePhotoRepository {
        SqlitePhotoRepository::open_in_memory().expect("Bestand")
    }

    fn digest(seed: u8) -> Sha256Digest {
        let hex = format!("{seed:02x}").repeat(32);
        Sha256Digest::from_hex(&hex).expect("Prüfsumme")
    }

    fn model() -> ModelName {
        ModelName::new("arcface.onnx").expect("Modell")
    }

    fn photo(repo: &SqlitePhotoRepository, seed: u8) -> PhotoId {
        repo.upsert_photo(&digest(seed), 1024).expect("Foto")
    }

    fn faces(repo: &SqlitePhotoRepository, photo: PhotoId, count: usize) -> Vec<FaceId> {
        let area = FaceBox::new(0, 0, 10, 10).expect("Bereich");
        let detected: Vec<DetectedFace> =
            (0..count).map(|_| DetectedFace::new(area, 0.9)).collect();
        repo.save_faces(photo, &model(), &detected)
            .expect("Gesichter");
        repo.faces_of(photo, &model())
            .expect("Gesichter")
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    fn person_name(value: &str) -> PersonName {
        PersonName::parse(value).expect("Name")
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

    // person-assignment AC-3: Ein Name ist eindeutig; ein zweiter Versuch mit
    // demselben Namen meldet einen Konflikt statt eine zweite Person anzulegen.
    #[test]
    fn name_is_unique() {
        let repository = repo();
        let anna = repository
            .create_person(&person_name("Anna"))
            .expect("Person");

        assert_eq!(
            repository.person_by_name(&person_name("Anna")),
            Ok(Some(anna))
        );
        assert_eq!(
            repository.create_person(&person_name("Anna")),
            Err(StorageError::Conflict)
        );
        assert_eq!(repository.persons().expect("Personen").len(), 1);
    }

    // person-assignment AC-3: Namen werden exakt verglichen. „anna" ist eine
    // eigene Person, keine Schreibweise von „Anna".
    #[test]
    fn names_are_distinct_by_spelling() {
        let repository = repo();
        repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        repository
            .create_person(&person_name("anna"))
            .expect("Person");
        assert_eq!(repository.persons().expect("Personen").len(), 2);
    }

    // person-assignment AC-4: Ein Name, der einer anderen Person gehört, wird
    // abgelehnt; der alte Name der umzubenennenden Person bleibt gültig.
    #[test]
    fn rename_to_taken_name_keeps_old_name() {
        let repository = repo();
        repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        let bernd = repository
            .create_person(&person_name("Bernd"))
            .expect("Person");

        assert_eq!(
            repository.rename_person(bernd, &person_name("Anna")),
            Err(StorageError::Conflict)
        );
        assert_eq!(
            repository.person_by_name(&person_name("Bernd")),
            Ok(Some(bernd)),
            "der alte Name gilt weiter"
        );
    }

    // person-assignment AC-5: Beim Zusammenführen wandern alle Gesichter ins
    // Ziel, ein doppeltes Gesicht bleibt genau einmal, die Quelle verschwindet.
    #[test]
    fn merge_moves_faces_once_and_removes_source() {
        let repository = repo();
        let first = photo(&repository, 1);
        let second = photo(&repository, 2);
        let a = faces(&repository, first, 2);
        let b = faces(&repository, second, 1);

        let anna = repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        let doppel = repository
            .create_person(&person_name("Doppel"))
            .expect("Person");
        repository.add_faces(anna, &a).expect("Gesichter");
        repository.add_faces(doppel, &b).expect("Gesichter");

        let moved = repository
            .merge_persons(anna, doppel)
            .expect("Zusammenführen");

        assert_eq!(moved, 1, "ein Gesicht wandert");
        assert_eq!(
            repository.person_by_name(&person_name("Doppel")),
            Ok(None),
            "Quelle ist weg"
        );
        let persons = repository.persons().expect("Personen");
        assert_eq!(persons.len(), 1);
        assert_eq!(persons[0].id, anna);
        assert_eq!(persons[0].face_count(), 3, "zwei bleiben, eines kommt dazu");
    }

    // person-assignment AC-5: Personen ohne Gesichter entstehen beim
    // Zusammenführen nicht; ein leeres Ziel nimmt die Gesichter der Quelle auf.
    #[test]
    fn merge_into_empty_person_takes_all_faces() {
        let repository = repo();
        let first = photo(&repository, 1);
        let a = faces(&repository, first, 2);

        let leer = repository
            .create_person(&person_name("Leer"))
            .expect("Person");
        let voll = repository
            .create_person(&person_name("Voll"))
            .expect("Person");
        repository.add_faces(voll, &a).expect("Gesichter");

        assert_eq!(repository.merge_persons(leer, voll), Ok(2));
        let persons = repository.persons().expect("Personen");
        assert_eq!(persons.len(), 1);
        assert_eq!(persons[0].id, leer);
        assert_eq!(persons[0].face_count(), 2);
    }

    // person-assignment AC-6: Personen werden absteigend nach Gesichtern
    // gemeldet, die Fotos werden je Person gezählt, nicht je Gesicht.
    #[test]
    fn persons_lists_counts_descending() {
        let repository = repo();
        let first = photo(&repository, 1);
        let second = photo(&repository, 2);
        let a = faces(&repository, first, 2);
        let b = faces(&repository, second, 1);

        let klein = repository
            .create_person(&person_name("Klein"))
            .expect("Person");
        let gross = repository
            .create_person(&person_name("Groß"))
            .expect("Person");
        repository.add_faces(klein, &b).expect("Gesichter");
        repository.add_faces(gross, &a).expect("Gesichter");

        let persons = repository.persons().expect("Personen");
        assert_eq!(persons.len(), 2);
        assert_eq!(persons[0].name.as_str(), "Groß", "größte zuerst");
        assert_eq!(persons[0].face_count(), 2);
        assert_eq!(persons[1].name.as_str(), "Klein");
        assert_eq!(persons[1].face_count(), 1);
    }

    // person-assignment AC-6: Zwei Gesichter auf demselben Foto zählen als ein
    // Foto, nicht als zwei.
    #[test]
    fn photos_are_counted_once_per_person() {
        let repository = repo();
        let first = photo(&repository, 1);
        let a = faces(&repository, first, 2);

        let anna = repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        repository.add_faces(anna, &a).expect("Gesichter");

        let persons = repository.persons().expect("Personen");
        assert_eq!(persons[0].face_count(), 2);
        assert_eq!(persons[0].photos, 1);
    }

    // person-assignment AC-8: Eine Gruppenkennung ist eine Momentaufnahme.
    // Nach einem erneuten Clustering bezeichnet dieselbe Kennung andere
    // Gesichter — und das darf keine bestehende Person umbenennen oder ihre
    // Gesichter übernehmen.
    #[test]
    fn reclustered_id_does_not_rename_old_person() {
        let repository = repo();
        let first = photo(&repository, 1);
        let all = faces(&repository, first, 3);
        let (left, right) = (vec![all[0], all[1]], vec![all[2]]);

        repository
            .replace_clusters(&model(), "dbscan", &[left, right.clone()])
            .expect("Gruppen");
        let anna = repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        repository
            .assign_cluster(ClusterId::new(1), anna)
            .expect("Zuordnung");

        // Neu clustern: nur noch eine Gruppe, und die enthält Annas Gesichter nicht.
        repository
            .replace_clusters(&model(), "dbscan", std::slice::from_ref(&right))
            .expect("Gruppen");

        let persons = repository.persons().expect("Personen");
        assert_eq!(persons.len(), 1);
        assert_eq!(persons[0].name.as_str(), "Anna", "Name bleibt");
        assert_eq!(
            persons[0].face_count(),
            2,
            "Anna behält ihre Gesichter, obwohl keine Gruppe sie mehr führt"
        );

        // Kennung 1 bezeichnet jetzt eine andere Gruppe. Sie einer neuen Person
        // zuzuschlagen darf Anna nicht berühren.
        let bernd = repository
            .create_person(&person_name("Bernd"))
            .expect("Person");
        repository
            .assign_cluster(ClusterId::new(1), bernd)
            .expect("Zuordnung");

        let persons = repository.persons().expect("Personen");
        let anna_after = persons
            .iter()
            .find(|person| person.id == anna)
            .expect("Anna");
        assert_eq!(anna_after.name.as_str(), "Anna");
        assert_eq!(anna_after.face_count(), 2, "keine fremden Gesichter");
    }

    // person-assignment AC-7: Personen, deren Gesichter in keiner Gruppe des
    // Modells mehr liegen, werden gefunden — nach Kennung, ohne sie zu verlieren.
    #[test]
    fn persons_without_cluster_are_named() {
        let repository = repo();
        let first = photo(&repository, 1);
        let all = faces(&repository, first, 2);

        repository
            .replace_clusters(&model(), "dbscan", std::slice::from_ref(&all))
            .expect("Gruppen");
        let anna = repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        repository
            .assign_cluster(ClusterId::new(1), anna)
            .expect("Zuordnung");

        assert_eq!(
            repository.persons_without_cluster(&model()),
            Ok(Vec::new()),
            "solange die Gruppe steht, ist Anna nicht verloren"
        );

        repository
            .replace_clusters(&model(), "dbscan", &[vec![all[0]]])
            .expect("Gruppen");

        let orphans = repository
            .persons_without_cluster(&model())
            .expect("Personen");
        assert_eq!(orphans.len(), 1);
        assert_eq!(orphans[0].name.as_str(), "Anna");
    }

    // person-assignment AC-2: Eine unbekannte Gruppenkennung wird als solche
    // gemeldet, nicht als nicht erreichbarer Speicher.
    #[test]
    fn has_cluster_distinguishes_missing_group() {
        let repository = repo();
        assert_eq!(repository.has_cluster(ClusterId::new(99)), Ok(false));
        assert_eq!(repository.cluster_faces(ClusterId::new(99)), Ok(Vec::new()));
    }

    // cli-security-hardening AC-1: Neue Datenbank und WAL/SHM-Nebendateien
    // werden unter Unix mit 0600 angelegt.
    #[cfg(unix)]
    #[test]
    fn database_and_sidecars_have_mode_0600() {
        use std::ffi::OsString;
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().expect("Verzeichnis");
        let nested = directory.path().join("private");
        let path = nested.join("bestand.sqlite");

        let repository = SqlitePhotoRepository::open(&path).expect("Bestand öffnen");
        let _ = photo(&repository, 1);

        let db_mode = std::fs::metadata(&path)
            .expect("Metadaten")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(db_mode, 0o600, "Datenbank muss 0600 haben, war {db_mode:o}");

        let dir_mode = std::fs::metadata(&nested)
            .expect("Verzeichnis")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            dir_mode, 0o700,
            "neu angelegtes Verzeichnis muss 0700 haben"
        );

        for suffix in ["-wal", "-shm"] {
            let mut sidecar = OsString::from(path.as_os_str());
            sidecar.push(suffix);
            let sidecar_path = PathBuf::from(sidecar);
            if sidecar_path.exists() {
                let mode = std::fs::metadata(&sidecar_path)
                    .expect("Sidecar")
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(
                    mode,
                    0o600,
                    "Nebendatei {} muss 0600 haben, war {mode:o}",
                    sidecar_path.display()
                );
            }
        }
    }

    // cli-security-hardening AC-1: Eine bestehende weltlesbare Datenbank (0644)
    // und vorhandene Nebendateien werden beim Öffnen auf 0600 verengt.
    #[cfg(unix)]
    #[test]
    fn existing_world_readable_db_is_tightened_to_0600() {
        use std::ffi::OsString;
        use std::fs::Permissions;
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().expect("Verzeichnis");
        let path = directory.path().join("alt.sqlite");
        {
            let connection = Connection::open(&path).expect("Altbestand");
            connection
                .execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE dummy (id INTEGER);")
                .expect("Tabelle");
        }
        std::fs::set_permissions(&path, Permissions::from_mode(0o644)).expect("0644 setzen");
        let mut wal = OsString::from(path.as_os_str());
        wal.push("-wal");
        let wal_path = PathBuf::from(wal);
        std::fs::write(&wal_path, b"").expect("WAL anlegen");
        std::fs::set_permissions(&wal_path, Permissions::from_mode(0o644)).expect("WAL 0644");

        let _repository = SqlitePhotoRepository::open(&path).expect("Bestand öffnen");

        let db_mode = std::fs::metadata(&path).expect("DB").permissions().mode() & 0o777;
        assert_eq!(db_mode, 0o600, "DB muss auf 0600 verengt werden");
        if wal_path.exists() {
            let wal_mode = std::fs::metadata(&wal_path)
                .expect("WAL")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(wal_mode, 0o600, "WAL muss auf 0600 verengt werden");
        }
    }

    // cli-pipeline-correctness AC-1: Schema 7 migriert Altbestände verlustfrei
    // und merkt sich auch Fotos mit 0 Gesichtern, damit detect sie überspringt.
    #[test]
    fn schema_seven_migrates_and_skips_zero_face_photos() {
        let repository = repo();
        assert_eq!(repository.schema_version(), Ok(SCHEMA_VERSION));

        let photo_id = photo(&repository, 11);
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

    // cli-pipeline-correctness AC-3: `save_scan_batch` persistiert neue,
    // doppelte und geänderte Dateien in einer Transaktion mit stimmigen Zählern.
    #[test]
    fn save_scan_batch_commits_atomically() {
        let repository = repo();
        let batch = vec![
            ScanBatchEntry {
                file: photopersons_domain::SourceFile::new("/a/1.jpg".to_owned(), 100, 10),
                digest: digest(1),
                known_path: false,
            },
            ScanBatchEntry {
                file: photopersons_domain::SourceFile::new("/a/1-copy.jpg".to_owned(), 100, 10),
                digest: digest(1),
                known_path: false,
            },
            ScanBatchEntry {
                file: photopersons_domain::SourceFile::new("/a/2.jpg".to_owned(), 200, 20),
                digest: digest(2),
                known_path: false,
            },
        ];

        let outcome = repository.save_scan_batch(&batch).expect("Batch");
        assert_eq!(
            outcome,
            ScanBatchOutcome {
                added: 2,
                changed: 0,
                duplicates: 1,
            }
        );
        assert_eq!(repository.count(), Ok(2));
        assert_eq!(repository.count_files(), Ok(3));
    }

    // cli-pipeline-correctness AC-4: Embeddings mit abweichender Dimension (z. B.
    // 128 statt 512) lassen sich verlustfrei in SQLite speichern und wieder laden.
    #[test]
    fn embeddings_with_custom_dimensions_round_trip() {
        let repository = repo();
        let photo_id = photo(&repository, 21);
        let face_ids = faces(&repository, photo_id, 1);
        let custom_model = ModelName::new("mobilefacenet-128.onnx").expect("Modell");
        let mut values = vec![0.0_f32; 128];
        values[0] = 1.0;
        let embedding =
            Embedding::normalized_with_dimensions(values, 128, custom_model.clone()).expect("128");

        repository
            .save_embedding(face_ids[0], &custom_model, &embedding)
            .expect("speichern");
        let loaded = repository
            .embedding_of(face_ids[0], &custom_model)
            .expect("laden")
            .expect("vorhanden");
        assert_eq!(loaded.values().len(), 128);
        assert!((loaded.values()[0] - 1.0).abs() < 1e-6);
    }
}

impl RecognitionStore for SqlitePhotoRepository {
    fn unassigned_faces(&self, model: &ModelName) -> Result<UnassignedFaces, StorageError> {
        let connection = self.lock()?;

        // Bewertbar: Vektor vorhanden, noch keiner Person zugeordnet.
        let mut ready = Vec::new();
        {
            let mut statement = connection
                .prepare(
                    "SELECT f.id, e.vector
                       FROM faces f
                       JOIN embeddings e ON e.face_id = f.id AND e.model = ?1
                      WHERE NOT EXISTS (
                          SELECT 1 FROM person_faces pf WHERE pf.face_id = f.id
                      )
                      ORDER BY f.id",
                )
                .map_err(|error| unavailable(&error))?;
            let rows = statement
                .query_map(params![model.as_str()], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
                })
                .map_err(|error| unavailable(&error))?;
            for row in rows {
                let (face, bytes) = row.map_err(|error| unavailable(&error))?;
                ready.push((face_id(face), unpack_embedding(&bytes, model)?));
            }
        }

        // Nicht bewertbar: offen, aber ohne Vektor. Getrennt gezählt, damit
        // eine fehlende Vorstufe nicht als „unbekannt" erscheint.
        let without_embedding: i64 = connection
            .query_row(
                "SELECT COUNT(*)
                   FROM faces f
                  WHERE NOT EXISTS (
                      SELECT 1 FROM embeddings e WHERE e.face_id = f.id AND e.model = ?1
                  )
                    AND NOT EXISTS (
                      SELECT 1 FROM person_faces pf WHERE pf.face_id = f.id
                  )",
                params![model.as_str()],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;

        Ok(UnassignedFaces {
            with_embedding: ready,
            without_embedding: u64::try_from(without_embedding).unwrap_or(0),
        })
    }

    fn person_references(
        &self,
        model: &ModelName,
        scope: ReferenceScope,
    ) -> Result<Vec<Reference>, StorageError> {
        let connection = self.lock()?;
        // Die strenge Variante filtert in SQL statt in der Anwendung: Weniger
        // Zeilen zu lesen ist der billigere Weg, und die Bedingung steht dort,
        // wo `origin` herkommt.
        let sql = match scope {
            ReferenceScope::Assigned => {
                "SELECT pf.person_id, pf.face_id, e.vector
                   FROM person_faces pf
                   JOIN embeddings e ON e.face_id = pf.face_id AND e.model = ?1
                  WHERE pf.origin = 'assigned'
                  ORDER BY pf.person_id, pf.face_id"
            }
            ReferenceScope::All => {
                "SELECT pf.person_id, pf.face_id, e.vector
                   FROM person_faces pf
                   JOIN embeddings e ON e.face_id = pf.face_id AND e.model = ?1
                  ORDER BY pf.person_id, pf.face_id"
            }
        };
        let mut statement = connection
            .prepare(sql)
            .map_err(|error| unavailable(&error))?;
        let rows = statement
            .query_map(params![model.as_str()], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            })
            .map_err(|error| unavailable(&error))?;

        let mut references = Vec::new();
        for row in rows {
            let (person, face, bytes) = row.map_err(|error| unavailable(&error))?;
            references.push(Reference {
                person: person_id(person),
                face: face_id(face),
                embedding: unpack_embedding(&bytes, model)?,
            });
        }
        Ok(references)
    }

    fn record_recognition(
        &self,
        face: FaceId,
        person: PersonId,
        reference: FaceId,
        distance: f32,
    ) -> Result<bool, StorageError> {
        let connection = self.lock()?;
        let written = connection
            .execute(
                "INSERT INTO person_faces (person_id, face_id, origin, distance, reference_face_id)
                 VALUES (?1, ?2, 'recognized', ?3, ?4)
                 ON CONFLICT(face_id) DO NOTHING",
                params![
                    i64::try_from(person.get()).unwrap_or(0),
                    i64::try_from(face.get()).unwrap_or(0),
                    f64::from(distance),
                    i64::try_from(reference.get()).unwrap_or(0)
                ],
            )
            .map_err(|error| unavailable(&error))?;
        Ok(written > 0)
    }
}

#[cfg(test)]
mod recognition_tests {
    use super::*;
    use photopersons_domain::{Embedding, FaceBox, PersonName};

    const DIMENSIONS: usize = photopersons_domain::EMBEDDING_DIMENSIONS;

    fn repo() -> SqlitePhotoRepository {
        SqlitePhotoRepository::open_in_memory().expect("Bestand")
    }

    fn model() -> ModelName {
        ModelName::new("arcface.onnx").expect("Modell")
    }

    fn vector(seed: u8) -> Embedding {
        let mut values = vec![0.0_f32; DIMENSIONS];
        values[0] = f32::from(seed);
        values[1] = 1.0;
        Embedding::normalized(values, model()).expect("Vektor")
    }

    /// Ein Foto mit `count` Gesichtern; alle bekommen einen Vektor.
    fn face_set(repo: &SqlitePhotoRepository, seed: u8, count: usize) -> Vec<FaceId> {
        let digest = format!("{seed:02x}").repeat(32);
        let photo = repo
            .upsert_photo(&Sha256Digest::from_hex(&digest).expect("Prüfsumme"), 1024)
            .expect("Foto");
        let area = FaceBox::new(0, 0, 10, 10).expect("Bereich");
        let detected: Vec<DetectedFace> =
            (0..count).map(|_| DetectedFace::new(area, 0.9)).collect();
        repo.save_faces(photo, &model(), &detected)
            .expect("Gesichter");
        let faces: Vec<FaceId> = repo
            .faces_of(photo, &model())
            .expect("Gesichter")
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        for face in &faces {
            repo.save_embedding(*face, &model(), &vector(seed))
                .expect("Vektor");
        }
        faces
    }

    fn person(repo: &SqlitePhotoRepository, name: &str) -> PersonId {
        repo.create_person(&PersonName::parse(name).expect("Name"))
            .expect("Person")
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

    // face-recognition AC-2: Eine erkannte Zuordnung trägt Abstand und
    // Referenzgesicht; die Personenzählung stimmt danach.
    #[test]
    fn recognition_records_distance_and_reference() {
        let repository = repo();
        let faces = face_set(&repository, 1, 2);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &[faces[0]]).expect("Referenz");

        assert!(
            repository
                .record_recognition(faces[1], anna, faces[0], 0.42)
                .expect("schreiben")
        );

        let persons = repository.persons().expect("Personen");
        assert_eq!(persons[0].face_count(), 2);

        let (origin, distance, reference): (String, f64, i64) = {
            let connection = repository.lock().expect("Sperre");
            connection
                .query_row(
                    "SELECT origin, distance, reference_face_id FROM person_faces
                      WHERE face_id = ?1",
                    params![i64::try_from(faces[1].get()).unwrap_or(0)],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .expect("Herkunft")
        };
        assert_eq!(origin, "recognized");
        assert!((distance - 0.42).abs() < 1e-6, "Abstand {distance}");
        assert_eq!(
            reference,
            i64::try_from(faces[0].get()).unwrap_or(0),
            "Referenzgesicht"
        );
    }

    // face-recognition AC-6: Ein zweiter Lauf überschreibt nichts — auch dann
    // nicht, wenn jemand dieselbe Zugehörigkeit erneut schreiben will.
    #[test]
    fn second_run_changes_nothing() {
        let repository = repo();
        let faces = face_set(&repository, 1, 3);
        let anna = person(&repository, "Anna");
        let bernd = person(&repository, "Bernd");

        assert!(
            repository
                .record_recognition(faces[2], anna, faces[0], 0.3)
                .expect("erste Zuordnung")
        );
        assert!(
            !repository
                .record_recognition(faces[2], bernd, faces[1], 0.2)
                .expect("zweite Zuordnung"),
            "bestehende Zugehörigkeit bleibt"
        );

        let persons = repository.persons().expect("Personen");
        let anna_after = persons.iter().find(|entry| entry.id == anna).expect("Anna");
        assert_eq!(anna_after.face_count(), 1);
        assert!(
            persons
                .iter()
                .all(|entry| entry.id != bernd || entry.face_count() == 0),
            "Bernd bekommt nichts"
        );
    }

    // face-recognition AC-6/AC-7: Offene Gesichter sind die ohne Person; nach
    // einer Zugehörigkeit verschwinden sie aus der Liste.
    #[test]
    fn unassigned_faces_shrink_with_assignments() {
        let repository = repo();
        let faces = face_set(&repository, 1, 3);
        let anna = person(&repository, "Anna");

        let before = repository.unassigned_faces(&model()).expect("offen");
        assert_eq!(before.with_embedding.len(), 3);
        assert_eq!(before.without_embedding, 0);

        repository
            .record_recognition(faces[0], anna, faces[1], 0.3)
            .expect("Zuordnung");

        let after = repository.unassigned_faces(&model()).expect("offen");
        assert_eq!(after.with_embedding.len(), 2);
        assert!(
            after
                .with_embedding
                .iter()
                .all(|(face, _)| *face != faces[0]),
            "das zugeordnete Gesicht ist weg"
        );
    }

    // face-recognition AC-7: Ein Gesicht ohne Vektor wird getrennt gezählt und
    // nicht als unbekannt geführt.
    #[test]
    fn faces_without_embedding_are_counted_separately() {
        let repository = repo();
        let digest = format!("{:02x}", 7_u8).repeat(32);
        let photo = repository
            .upsert_photo(&Sha256Digest::from_hex(&digest).expect("Prüfsumme"), 10)
            .expect("Foto");
        let area = FaceBox::new(0, 0, 5, 5).expect("Bereich");
        repository
            .save_faces(photo, &model(), &[DetectedFace::new(area, 0.9)])
            .expect("Gesicht");

        let unassigned = repository.unassigned_faces(&model()).expect("offen");
        assert_eq!(
            unassigned.with_embedding.len(),
            0,
            "keine bewertbaren Gesichter"
        );
        assert_eq!(unassigned.without_embedding, 1);
    }

    // face-recognition AC-9: Die Vorgabe nimmt nur ausdrücklich zugeordnete
    // Gesichter als Referenz; `all` nimmt auch erkannte.
    #[test]
    fn reference_scope_filters_recognized_faces() {
        let repository = repo();
        let faces = face_set(&repository, 1, 3);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &[faces[0]]).expect("von Hand");
        repository
            .record_recognition(faces[1], anna, faces[0], 0.2)
            .expect("erkannt");

        let strict = repository
            .person_references(&model(), ReferenceScope::Assigned)
            .expect("streng");
        assert_eq!(strict.len(), 1, "nur das benannte Gesicht");

        let all = repository
            .person_references(&model(), ReferenceScope::All)
            .expect("alle");
        assert_eq!(all.len(), 2);
    }

    // face-recognition AC-2: Die Referenzen sind die Gesichter der Personen —
    // und nur die, zu denen ein Vektor des Modells existiert.
    #[test]
    fn references_come_from_person_faces() {
        let repository = repo();
        let faces = face_set(&repository, 1, 2);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &faces).expect("Gesichter");

        let references = repository
            .person_references(&model(), ReferenceScope::All)
            .expect("Referenzen");
        assert_eq!(references.len(), 2);
        assert!(references.iter().all(|entry| entry.person == anna));
    }
}

impl ExportStore for SqlitePhotoRepository {
    fn export_persons(&self) -> Result<Vec<ExportPerson>, StorageError> {
        let connection = self.lock()?;

        // Die Fotos je Person, mit allen Fundstellen. Ein Foto mit zwei Pfaden
        // kommt zweimal an; die Gruppierung nach `photo_id` passiert hier, nicht
        // in der Anwendung — die weiss nichts von `photo_files`.
        let mut by_person: std::collections::BTreeMap<i64, Vec<(i64, String)>> =
            std::collections::BTreeMap::new();
        {
            let mut statement = connection
                .prepare(
                    "SELECT pf.person_id, f.photo_id, phf.path
                       FROM person_faces pf
                       JOIN faces f ON f.id = pf.face_id
                       JOIN photo_files phf ON phf.photo_id = f.photo_id
                      ORDER BY pf.person_id, f.photo_id, phf.path",
                )
                .map_err(|error| unavailable(&error))?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })
                .map_err(|error| unavailable(&error))?;
            for row in rows {
                let (person, photo, path) = row.map_err(|error| unavailable(&error))?;
                by_person.entry(person).or_default().push((photo, path));
            }
        }

        let mut statement = connection
            .prepare(
                "SELECT p.id, p.name,
                        (SELECT COUNT(*) FROM person_faces pf WHERE pf.person_id = p.id)
                   FROM persons p
                  ORDER BY p.id",
            )
            .map_err(|error| unavailable(&error))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|error| unavailable(&error))?;

        let mut persons = Vec::new();
        for row in rows {
            let (id, name, faces) = row.map_err(|error| unavailable(&error))?;
            let name = PersonName::parse(&name)
                .map_err(|error| StorageError::Unavailable(error.to_string()))?;

            // Pfade je Foto sammeln. `BTreeSet` entfernt Doppelte: Die Abfrage
            // verbindet je Gesicht mit jeder Fundstelle, ein Foto mit zwei
            // Gesichtern und zwei Pfaden käme also vier Mal an. Vier Pfade für
            // zwei Fundstellen wäre falsch — das ist kein Detail, sondern
            // sichtbarer Unsinn im Export.
            let mut photos: Vec<ExportPhoto> = Vec::new();
            let mut current: Option<(PhotoId, std::collections::BTreeSet<String>)> = None;
            for (photo, path) in by_person.remove(&id).unwrap_or_default() {
                let photo_id = PhotoId::new(u64::try_from(photo).unwrap_or(0));
                match &mut current {
                    Some((id, paths)) if *id == photo_id => {
                        paths.insert(path);
                    }
                    _ => {
                        if let Some((id, paths)) = current.take() {
                            photos.push(ExportPhoto {
                                id,
                                paths: paths.into_iter().collect(),
                            });
                        }
                        current = Some((photo_id, std::collections::BTreeSet::from([path])));
                    }
                }
            }
            if let Some((id, paths)) = current {
                photos.push(ExportPhoto {
                    id,
                    paths: paths.into_iter().collect(),
                });
            }

            persons.push(ExportPerson {
                id: person_id(id),
                name,
                faces: usize::try_from(faces).unwrap_or(0),
                photos,
            });
        }

        Ok(persons)
    }
}

#[cfg(test)]
mod export_tests {
    use super::*;
    use photopersons_domain::{ExportStore, FaceBox, PersonName};

    fn repo() -> SqlitePhotoRepository {
        SqlitePhotoRepository::open_in_memory().expect("Bestand")
    }

    fn model() -> ModelName {
        ModelName::new("arcface.onnx").expect("Modell")
    }

    /// Ein Foto mit einer Fundstelle; gibt die Kennung zurück.
    fn photo(repo: &SqlitePhotoRepository, seed: u8, path: &str) -> PhotoId {
        let digest = format!("{seed:02x}").repeat(32);
        let id = repo
            .upsert_photo(&Sha256Digest::from_hex(&digest).expect("Prüfsumme"), 1024)
            .expect("Foto");
        repo.save_file(&StoredFile::new(path.to_owned(), id, 1024, 0))
            .expect("Fundstelle");
        id
    }

    fn faces(repo: &SqlitePhotoRepository, photo: PhotoId, count: usize) -> Vec<FaceId> {
        let area = FaceBox::new(0, 0, 10, 10).expect("Bereich");
        let detected: Vec<DetectedFace> =
            (0..count).map(|_| DetectedFace::new(area, 0.9)).collect();
        repo.save_faces(photo, &model(), &detected)
            .expect("Gesichter");
        repo.faces_of(photo, &model())
            .expect("Gesichter")
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    fn person(repo: &SqlitePhotoRepository, name: &str) -> PersonId {
        repo.create_person(&PersonName::parse(name).expect("Name"))
            .expect("Person")
    }

    // export AC-2: Ein Foto mit zwei Fundstellen erscheint als ein Foto mit
    // beiden Pfaden.
    #[test]
    fn export_lists_every_path_of_a_photo() {
        let repository = repo();
        let first = photo(&repository, 1, "/b/a.jpg");
        // Dieselbe Prüfsumme, anderer Pfad: eine zweite Fundstelle.
        repository
            .save_file(&StoredFile::new("/a/a.jpg".to_owned(), first, 1024, 0))
            .expect("zweite Fundstelle");
        let all = faces(&repository, first, 1);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &all).expect("Gesichter");

        let exported = repository.export_persons().expect("Export");
        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0].photos.len(), 1, "ein Foto");
        assert_eq!(
            exported[0].photos[0].paths,
            vec!["/a/a.jpg".to_owned(), "/b/a.jpg".to_owned()],
            "beide Fundstellen, alphabetisch"
        );
    }

    // export AC-2: Zwei Gesichter auf einem Foto mit zwei Fundstellen ergeben
    // zwei Pfade, nicht vier. Die Abfrage verbindet je Gesicht mit jeder
    // Fundstelle; ohne Bereinigung stünde jeder Pfad zweimal im Export.
    #[test]
    fn paths_are_not_multiplied_by_faces() {
        let repository = repo();
        let first = photo(&repository, 1, "/a/x.jpg");
        repository
            .save_file(&StoredFile::new("/b/x.jpg".to_owned(), first, 1024, 0))
            .expect("zweite Fundstelle");
        let all = faces(&repository, first, 2);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &all).expect("Gesichter");

        let exported = repository.export_persons().expect("Export");
        assert_eq!(exported[0].faces, 2);
        assert_eq!(exported[0].photos.len(), 1);
        assert_eq!(
            exported[0].photos[0].paths,
            vec!["/a/x.jpg".to_owned(), "/b/x.jpg".to_owned()],
            "zwei Fundstellen, nicht vier"
        );
    }

    // export AC-4: Eine Person ohne Fotos bleibt im Export, mit leerer Liste.
    #[test]
    fn person_without_photos_is_kept() {
        let repository = repo();
        person(&repository, "Leer");

        let exported = repository.export_persons().expect("Export");
        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0].name.as_str(), "Leer");
        assert_eq!(exported[0].photos.len(), 0);
        assert_eq!(exported[0].faces, 0);
    }

    // export AC-2: Die Gesichterzahl zählt die Zugehörigkeiten, nicht die Fotos.
    #[test]
    fn face_count_is_reported_per_person() {
        let repository = repo();
        let first = photo(&repository, 1, "/a.jpg");
        let all = faces(&repository, first, 2);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &all).expect("Gesichter");

        let exported = repository.export_persons().expect("Export");
        assert_eq!(exported[0].faces, 2);
        assert_eq!(exported[0].photos.len(), 1, "ein Foto, zwei Gesichter");
    }

    // export AC-3: Der Export ist nach Personen geordnet, unabhängig von der
    // Reihenfolge des Anlegens.
    #[test]
    fn export_is_ordered_by_person() {
        let repository = repo();
        person(&repository, "Zweite");
        person(&repository, "Erste");

        let exported = repository.export_persons().expect("Export");
        let ids: Vec<u64> = exported.iter().map(|entry| entry.id.get()).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids, sorted, "aufsteigend nach Kennung");
    }
}
