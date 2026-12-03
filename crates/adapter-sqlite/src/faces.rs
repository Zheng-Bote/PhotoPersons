//! Implementierung von [`FaceStore`] auf SQLite.

use photopersons_domain::{
    DetectedFace, FaceBox, FaceId, FaceStore, Landmarks, ModelName, PhotoId, PhotoToProcess,
    StorageError, StoredFace,
};
use rusqlite::params;

use crate::{SqlitePhotoRepository, face_id, now, photo_id, to_sql_id, unavailable};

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
                pending.push(PhotoToProcess::new(photo_id(id)?, path));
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
        let photo_value = to_sql_id(photo.get())?;
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| unavailable(&error))?;
        transaction
            .execute(
                "DELETE FROM faces WHERE photo_id = ?1 AND model = ?2",
                params![photo_value, model.as_str()],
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
                        photo_value,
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
                params![photo_value, model.as_str(), now()],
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
        let photo_value = to_sql_id(photo.get())?;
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
            .query_map(params![photo_value, model.as_str()], |row| {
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
            })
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
            faces.push((face_id(values[0])?, stored));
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
