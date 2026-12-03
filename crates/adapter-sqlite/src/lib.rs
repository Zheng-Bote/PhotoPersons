//! SQLite-Adapter für den Fotobestand.
//!
//! Eine Datenbank, mehrere klar getrennte Port-Module: `photos` führt Bilder
//! und Fundstellen, `faces` erkannte Gesichter, `embeddings` Merkmalsvektoren,
//! `clusters` Gruppen, `persons` dauerhafte Personen, `recognition` Erkennung
//! und `export` den Gesamtexport.
//!
//! Der Adapter ist der einzige Ort im Projekt, der `rusqlite` kennt. Der Kern
//! sieht nur den Port (`constitution.md`, Architektur 1, 2 und 6).

mod clusters;
mod embeddings;
mod export;
mod faces;
mod migrations;
mod persons;
mod photos;
mod recognition;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use photopersons_domain::{ClusterId, FaceId, PersonId, PhotoId, StorageError};
use rusqlite::Connection;

pub use migrations::SCHEMA_VERSION;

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
        migrations::migrate(&connection)?;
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
        migrations::version(&connection)
    }

    /// Wo der Bestand liegt.
    #[must_use]
    pub fn origin(&self) -> &Path {
        &self.origin
    }

    pub(crate) fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, StorageError> {
        self.connection
            .lock()
            .map_err(|_| StorageError::Unavailable("Verbindungssperre vergiftet".to_owned()))
    }

    pub(crate) fn rows(&self, sql: &str) -> Result<u64, StorageError> {
        let connection = self.lock()?;
        let count: i64 = connection
            .query_row(sql, [], |row| row.get(0))
            .map_err(|error| unavailable(&error))?;
        Ok(u64::try_from(count).unwrap_or(0))
    }
}

pub(crate) fn unavailable(error: &rusqlite::Error) -> StorageError {
    StorageError::Unavailable(error.to_string())
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Wandelt eine Domänen-Kennung (`u64`) fehlergeprüft in ein SQLite-`i64` um.
pub(crate) fn to_sql_id(value: u64) -> Result<i64, StorageError> {
    i64::try_from(value)
        .map_err(|_| StorageError::Unavailable(format!("Kennung {value} liegt außerhalb von i64.")))
}

/// Wandelt eine SQLite-`i64`-Kennung fehlergeprüft in `u64` um.
pub(crate) fn from_sql_id(value: i64) -> Result<u64, StorageError> {
    u64::try_from(value).map_err(|_| {
        StorageError::Unavailable(format!("Ungültige negative Kennung {value} aus SQLite."))
    })
}

pub(crate) fn photo_id(value: i64) -> Result<PhotoId, StorageError> {
    from_sql_id(value).map(PhotoId::new)
}

pub(crate) fn face_id(value: i64) -> Result<FaceId, StorageError> {
    from_sql_id(value).map(FaceId::new)
}

pub(crate) fn cluster_id(value: i64) -> Result<ClusterId, StorageError> {
    from_sql_id(value).map(ClusterId::new)
}

pub(crate) fn person_id(value: i64) -> Result<PersonId, StorageError> {
    from_sql_id(value).map(PersonId::new)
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

#[cfg(test)]
mod tests {
    use photopersons_domain::{PhotoRepository, Sha256Digest, StorageError};
    use rusqlite::Connection;

    use super::*;

    fn digest(seed: u8) -> Sha256Digest {
        let hex = format!("{seed:02x}").repeat(32);
        Sha256Digest::from_hex(&hex).expect("Prüfsumme")
    }

    // cli-clean-code-ci AC-1: ID-Konvertierungen zwischen Domäne (`u64`) und
    // SQLite (`i64`) lehnen Bereichsüberschreitungen und negative Werte mit
    // einem Fehler ab statt still `0` zu liefern.
    #[test]
    fn sql_id_conversion_rejects_out_of_range_values() {
        assert_eq!(to_sql_id(42), Ok(42));
        assert!(matches!(
            to_sql_id(u64::MAX),
            Err(StorageError::Unavailable(_))
        ));
        assert_eq!(from_sql_id(42), Ok(42));
        assert!(matches!(from_sql_id(-1), Err(StorageError::Unavailable(_))));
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
        let _ = repository.upsert_photo(&digest(1), 1024).expect("Foto");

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
}
