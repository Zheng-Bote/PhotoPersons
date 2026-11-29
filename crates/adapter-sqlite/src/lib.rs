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
    ClusterId, ClusterStore, DetectedFace, Embedding, EmbeddingScope, EmbeddingStore, FaceBox,
    FaceId, FaceStore, FaceToEmbed, Landmarks, ModelName, PhotoId, PhotoRepository, PhotoToProcess,
    Sha256Digest, StorageError, StoredCluster, StoredFace, StoredFile,
};
use rusqlite::{Connection, OptionalExtension, params};

/// Schema-Version, die dieser Adapter anlegt und erwartet.
///
/// 1 — Bilder und Fundstellen.
/// 2 — erkannte Gesichter je Modell.
/// 3 — Landmarken an den Gesichtern, Embeddings je Gesicht und Modell.
/// 4 — Gruppen ähnlicher Gesichter.
pub const SCHEMA_VERSION: i64 = 4;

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
    Embedding::new(values, model.clone())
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
