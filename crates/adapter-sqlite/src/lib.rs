//! SQLite-Adapter für den Fotobestand.
//!
//! Eine Datenbank, zwei Tabellen: `photos` führt Bilder über ihre Prüfsumme,
//! `photo_files` führt die Fundstellen. Die Trennung ist der Grund, warum
//! dieselbe Bilddatei unter drei Pfaden nur einmal gezählt wird und trotzdem
//! beim nächsten Lauf nicht dreimal gehasht werden muss.
//!
//! Der Adapter ist der einzige Ort im Projekt, der `rusqlite` kennt. Der Kern
//! sieht nur den Port (`constitution.md`, Architektur 1, 2 und 6).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use photopersons_domain::{
    DetectedFace, FaceBox, FaceStore, ModelName, PhotoId, PhotoRepository, PhotoToProcess,
    Sha256Digest, StorageError, StoredFace, StoredFile,
};
use rusqlite::{Connection, OptionalExtension, params};

/// Schema-Version, die dieser Adapter anlegt und erwartet.
///
/// 1 — Bilder und Fundstellen.
/// 2 — erkannte Gesichter je Modell.
pub const SCHEMA_VERSION: i64 = 2;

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
            std::fs::create_dir_all(parent).map_err(|error| {
                StorageError::Unavailable(format!(
                    "Verzeichnis {} lässt sich nicht anlegen: {error}",
                    parent.display()
                ))
            })?;
        }
        let connection = Connection::open(path)
            .map_err(|error| StorageError::Unavailable(format!("open: {error}")))?;
        Self::from_connection(connection, path.to_path_buf())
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
                         (photo_id, x, y, width, height, confidence, model, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .map_err(|error| unavailable(&error))?;
            for face in faces {
                insert
                    .execute(params![
                        i64::try_from(photo.get()).unwrap_or(0),
                        i64::from(face.area().x()),
                        i64::from(face.area().y()),
                        i64::from(face.area().width()),
                        i64::from(face.area().height()),
                        f64::from(face.confidence()),
                        model.as_str(),
                        now()
                    ])
                    .map_err(|error| unavailable(&error))?;
            }
        }

        transaction.commit().map_err(|error| unavailable(&error))?;
        Ok(faces.len())
    }

    fn faces_of(&self, photo: PhotoId, model: &ModelName) -> Result<Vec<StoredFace>, StorageError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT x, y, width, height, confidence FROM faces
                  WHERE photo_id = ?1 AND model = ?2
                  ORDER BY id",
            )
            .map_err(|error| unavailable(&error))?;

        let rows = statement
            .query_map(
                params![i64::try_from(photo.get()).unwrap_or(0), model.as_str()],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, f64>(4)?,
                    ))
                },
            )
            .map_err(|error| unavailable(&error))?;

        let mut faces = Vec::new();
        for row in rows {
            let (x, y, width, height, confidence) = row.map_err(|error| unavailable(&error))?;
            let area = FaceBox::new(
                u32::try_from(x).unwrap_or(0),
                u32::try_from(y).unwrap_or(0),
                u32::try_from(width).unwrap_or(0),
                u32::try_from(height).unwrap_or(0),
            )
            .map_err(|error| StorageError::Unavailable(error.to_string()))?;
            // Die Zuversicht stammt aus einem f32 und wurde nur für SQLite
            // nach f64 gewandelt; zurück ist sie wieder f32.
            #[allow(clippy::cast_possible_truncation)]
            let confidence = confidence as f32;
            faces.push(StoredFace::new(photo, area, confidence, model.clone()));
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
