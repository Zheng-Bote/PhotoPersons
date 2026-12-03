//! Implementierung von [`PhotoRepository`] auf SQLite.

use photopersons_domain::{
    PhotoId, PhotoRepository, ScanBatchEntry, ScanBatchOutcome, Sha256Digest, StorageError,
    StoredFile,
};
use rusqlite::{OptionalExtension, params};

use crate::{SqlitePhotoRepository, now, photo_id, to_sql_id, unavailable};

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
        photo_id(id)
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
        id.map(photo_id).transpose()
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

        found
            .map(|(photo, size, modified)| {
                Ok(StoredFile::new(
                    path.to_owned(),
                    photo_id(photo)?,
                    u64::try_from(size).unwrap_or(0),
                    u64::try_from(modified).unwrap_or(0),
                ))
            })
            .transpose()
    }

    fn save_file(&self, file: &StoredFile) -> Result<(), StorageError> {
        let connection = self.lock()?;
        let photo_value = to_sql_id(file.photo.get())?;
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
                    photo_value,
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

#[cfg(test)]
mod tests {
    use photopersons_domain::{
        PhotoRepository, ScanBatchEntry, ScanBatchOutcome, Sha256Digest, SourceFile,
    };

    use crate::SqlitePhotoRepository;

    fn digest(seed: u8) -> Sha256Digest {
        let hex = format!("{seed:02x}").repeat(32);
        Sha256Digest::from_hex(&hex).expect("Prüfsumme")
    }

    // cli-pipeline-correctness AC-3: `save_scan_batch` persistiert neue,
    // doppelte und geänderte Dateien in einer Transaktion mit stimmigen Zählern.
    #[test]
    fn save_scan_batch_commits_atomically() {
        let repository = SqlitePhotoRepository::open_in_memory().expect("Bestand");
        let batch = vec![
            ScanBatchEntry {
                file: SourceFile::new("/a/1.jpg".to_owned(), 100, 10),
                digest: digest(1),
                known_path: false,
            },
            ScanBatchEntry {
                file: SourceFile::new("/a/1-copy.jpg".to_owned(), 100, 10),
                digest: digest(1),
                known_path: false,
            },
            ScanBatchEntry {
                file: SourceFile::new("/a/2.jpg".to_owned(), 200, 20),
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
}
