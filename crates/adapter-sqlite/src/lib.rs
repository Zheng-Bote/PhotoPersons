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

use photopersons_domain::{PhotoId, PhotoRepository, Sha256Digest, StorageError, StoredFile};
use rusqlite::{Connection, OptionalExtension, params};

/// Schema-Version, die dieser Adapter anlegt und erwartet.
pub const SCHEMA_VERSION: i64 = 1;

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
    if current == SCHEMA_VERSION {
        return Ok(());
    }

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
