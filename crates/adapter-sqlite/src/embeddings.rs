//! Implementierung von [`EmbeddingStore`] und BLOB-Kodierung auf SQLite.

use photopersons_domain::{
    Embedding, EmbeddingScope, EmbeddingStore, FaceBox, FaceId, FaceToEmbed, Landmarks, ModelName,
    StorageError,
};
use rusqlite::{OptionalExtension, params};

use crate::{SqlitePhotoRepository, face_id, now, photo_id, to_sql_id, unavailable};

/// Packt einen Vektor als Bytes: je Wert vier Byte, kleinste zuerst.
///
/// Ein BLOB statt fester Spalten: Die Zahl der Dimensionen gehört zum Modell,
/// nicht zum Schema — ein anderes Modell mit anderer Dimension soll keine
/// Migration erzwingen.
pub(crate) fn pack_embedding(embedding: &Embedding) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(embedding.values().len() * 4);
    for value in embedding.values() {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

pub(crate) fn unpack_embedding(bytes: &[u8], model: &ModelName) -> Result<Embedding, StorageError> {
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
                face_id(id)?,
                photo_id(photo)?,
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
        let face_value = to_sql_id(face.get())?;
        let connection = self.lock()?;
        connection
            .execute(
                "INSERT INTO embeddings (face_id, model, vector, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(face_id, model) DO UPDATE SET
                     vector     = excluded.vector,
                     created_at = excluded.created_at",
                params![face_value, model.as_str(), pack_embedding(embedding), now()],
            )
            .map_err(|error| unavailable(&error))?;
        Ok(())
    }

    fn embedding_of(
        &self,
        face: FaceId,
        model: &ModelName,
    ) -> Result<Option<Embedding>, StorageError> {
        let face_value = to_sql_id(face.get())?;
        let connection = self.lock()?;
        let stored: Option<Vec<u8>> = connection
            .query_row(
                "SELECT vector FROM embeddings WHERE face_id = ?1 AND model = ?2",
                params![face_value, model.as_str()],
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

#[cfg(test)]
mod tests {
    use photopersons_domain::{
        DetectedFace, Embedding, EmbeddingStore, FaceBox, FaceStore, ModelName, PhotoRepository,
        Sha256Digest,
    };

    use crate::SqlitePhotoRepository;

    // cli-pipeline-correctness AC-4: Embeddings mit abweichender Dimension (z. B.
    // 128 statt 512) lassen sich verlustfrei in SQLite speichern und wieder laden.
    #[test]
    fn embeddings_with_custom_dimensions_round_trip() {
        let repository = SqlitePhotoRepository::open_in_memory().expect("Bestand");
        let digest = Sha256Digest::from_hex(&format!("{:02x}", 21_u8).repeat(32)).expect("Hash");
        let photo_id = repository.upsert_photo(&digest, 1024).expect("Foto");
        let area = FaceBox::new(0, 0, 10, 10).expect("Bereich");
        let detector = ModelName::new("arcface.onnx").expect("Modell");
        repository
            .save_faces(photo_id, &detector, &[DetectedFace::new(area, 0.9)])
            .expect("Gesicht");
        let face_id = repository.faces_of(photo_id, &detector).expect("Gesichter")[0].0;

        let custom_model = ModelName::new("mobilefacenet-128.onnx").expect("Modell");
        let mut values = vec![0.0_f32; 128];
        values[0] = 1.0;
        let embedding =
            Embedding::normalized_with_dimensions(values, 128, custom_model.clone()).expect("128");

        repository
            .save_embedding(face_id, &custom_model, &embedding)
            .expect("speichern");
        let loaded = repository
            .embedding_of(face_id, &custom_model)
            .expect("laden")
            .expect("vorhanden");
        assert_eq!(loaded.values().len(), 128);
        assert!((loaded.values()[0] - 1.0).abs() < 1e-6);
    }
}
