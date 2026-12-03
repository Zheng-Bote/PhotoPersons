//! Implementierung von [`ClusterStore`] auf SQLite.

use photopersons_domain::{
    ClusterStore, Embedding, FaceId, ModelName, StorageError, StoredCluster,
};
use rusqlite::params;

use crate::{
    SqlitePhotoRepository, cluster_id, embeddings::unpack_embedding, face_id, now, to_sql_id,
    unavailable,
};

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
            vectors.push((face_id(face)?, embedding));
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
                        .execute(params![cluster, to_sql_id(face.get())?])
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
            let id = cluster_id(id)?;
            if clusters.last().map(|cluster| cluster.id) != Some(id) {
                clusters.push(StoredCluster {
                    id,
                    faces: Vec::new(),
                });
            }
            if let Some(face) = face
                && let Some(cluster) = clusters.last_mut()
            {
                cluster.faces.push(face_id(face)?);
            }
        }
        Ok(clusters)
    }
}
