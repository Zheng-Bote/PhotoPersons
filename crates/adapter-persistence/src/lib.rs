//! Persistenz-Adapter von PhotoPersons ohne Datenträger.
//!
//! Der Bestand lebt im Arbeitsspeicher. Er dient Tests und Werkzeugen, die
//! keinen Bestand auf der Platte hinterlassen wollen; für den Betrieb ist
//! `photopersons-adapter-sqlite` zuständig. Beide erfüllen dieselben Ports, und
//! der Kern kennt keinen von beiden.
//!
//! Die Datenhaltung hat bewusst dieselbe Form wie in SQLite: Bilder über ihre
//! Prüfsumme, Fundstellen über ihren Pfad, Gesichter mit eigenen Kennungen,
//! Vektoren je Gesicht und Modell. Wer hier etwas anders macht als dort, baut
//! einen Test, der nichts über den Betrieb aussagt.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use photopersons_domain::{
    ClusterId, ClusterStore, DetectedFace, Embedding, EmbeddingScope, EmbeddingStore, FaceId,
    FaceStore, FaceToEmbed, ModelName, PhotoId, PhotoRepository, PhotoToProcess, Sha256Digest,
    StorageError, StoredCluster, StoredFace, StoredFile,
};

/// Fotobestand im Arbeitsspeicher.
#[derive(Debug, Default)]
pub struct InMemoryPhotoRepository {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    next_photo_id: u64,
    next_face_id: u64,
    by_digest: HashMap<Sha256Digest, PhotoId>,
    sizes: HashMap<PhotoId, u64>,
    files: HashMap<String, StoredFile>,
    faces: Vec<(FaceId, StoredFace)>,
    scanned: HashSet<(PhotoId, ModelName)>,
    embeddings: Vec<(FaceId, ModelName, Embedding)>,
    next_cluster_id: u64,
    clusters: Vec<(ClusterId, ModelName, String, Vec<FaceId>)>,
}

impl InMemoryPhotoRepository {
    /// Legt einen leeren Bestand an.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Alle gespeicherten Fundstellen, sortiert nach Pfad.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn die interne Sperre vergiftet
    /// ist.
    pub fn files(&self) -> Result<Vec<StoredFile>, StorageError> {
        let state = self.lock()?;
        let mut files: Vec<StoredFile> = state.files.values().cloned().collect();
        files.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(files)
    }

    /// Die gespeicherte Größe eines Bildes.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn die interne Sperre vergiftet
    /// ist.
    pub fn size_of(&self, photo: PhotoId) -> Result<Option<u64>, StorageError> {
        let state = self.lock()?;
        Ok(state.sizes.get(&photo).copied())
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>, StorageError> {
        self.state
            .lock()
            .map_err(|_| StorageError::Unavailable("Sperre vergiftet".to_owned()))
    }
}

/// Die erste Fundstelle eines Fotos.
fn path_of(state: &State, photo: PhotoId) -> Option<String> {
    state
        .files
        .values()
        .filter(|file| file.photo == photo)
        .map(|file| file.path.clone())
        .min()
}

impl PhotoRepository for InMemoryPhotoRepository {
    fn upsert_photo(
        &self,
        digest: &Sha256Digest,
        size_bytes: u64,
    ) -> Result<PhotoId, StorageError> {
        let mut state = self.lock()?;
        if let Some(id) = state.by_digest.get(digest) {
            return Ok(*id);
        }
        state.next_photo_id += 1;
        let id = PhotoId::new(state.next_photo_id);
        state.by_digest.insert(*digest, id);
        state.sizes.insert(id, size_bytes);
        Ok(id)
    }

    fn find_by_digest(&self, digest: &Sha256Digest) -> Result<Option<PhotoId>, StorageError> {
        let state = self.lock()?;
        Ok(state.by_digest.get(digest).copied())
    }

    fn count(&self) -> Result<u64, StorageError> {
        let state = self.lock()?;
        Ok(state.by_digest.len() as u64)
    }

    fn find_file(&self, path: &str) -> Result<Option<StoredFile>, StorageError> {
        let state = self.lock()?;
        Ok(state.files.get(path).cloned())
    }

    fn save_file(&self, file: &StoredFile) -> Result<(), StorageError> {
        let mut state = self.lock()?;
        state.files.insert(file.path.clone(), file.clone());
        Ok(())
    }

    fn count_files(&self) -> Result<u64, StorageError> {
        let state = self.lock()?;
        Ok(state.files.len() as u64)
    }
}

impl FaceStore for InMemoryPhotoRepository {
    fn photos_without_faces(&self, model: &ModelName) -> Result<Vec<PhotoToProcess>, StorageError> {
        let state = self.lock()?;
        let mut pending: Vec<PhotoToProcess> = state
            .by_digest
            .values()
            .filter(|photo| {
                !state.scanned.contains(&(**photo, model.clone()))
                    && !state
                        .faces
                        .iter()
                        .any(|(_, face)| face.photo == **photo && &face.model == model)
            })
            .filter_map(|photo| {
                path_of(&state, *photo).map(|path| PhotoToProcess::new(*photo, path))
            })
            .collect();
        pending.sort_by_key(|job| job.photo);
        Ok(pending)
    }

    fn save_faces(
        &self,
        photo: PhotoId,
        model: &ModelName,
        faces: &[DetectedFace],
    ) -> Result<usize, StorageError> {
        let mut state = self.lock()?;

        // Alte Gesichter dieses Fotos und Modells entfernen — samt ihrer
        // Vektoren, sonst zeigten die auf gelöschte Gesichter.
        let removed: Vec<FaceId> = state
            .faces
            .iter()
            .filter(|(_, face)| face.photo == photo && &face.model == model)
            .map(|(id, _)| *id)
            .collect();
        state.faces.retain(|(id, _)| !removed.contains(id));
        state
            .embeddings
            .retain(|(face, _, _)| !removed.contains(face));

        for detected in faces {
            state.next_face_id += 1;
            let id = FaceId::new(state.next_face_id);
            let mut stored =
                StoredFace::new(photo, detected.area(), detected.confidence(), model.clone());
            if let Some(landmarks) = detected.landmarks() {
                stored = stored.with_landmarks(landmarks);
            }
            state.faces.push((id, stored));
        }

        state.scanned.insert((photo, model.clone()));

        Ok(faces.len())
    }

    fn faces_of(
        &self,
        photo: PhotoId,
        model: &ModelName,
    ) -> Result<Vec<(FaceId, StoredFace)>, StorageError> {
        let state = self.lock()?;
        Ok(state
            .faces
            .iter()
            .filter(|(_, face)| face.photo == photo && &face.model == model)
            .cloned()
            .collect())
    }

    fn count_photos(&self) -> Result<u64, StorageError> {
        let state = self.lock()?;
        Ok(state.by_digest.len() as u64)
    }

    fn count_faces(&self) -> Result<u64, StorageError> {
        let state = self.lock()?;
        Ok(state.faces.len() as u64)
    }
}

impl EmbeddingStore for InMemoryPhotoRepository {
    fn embedding_scope(&self, model: &ModelName) -> Result<EmbeddingScope, StorageError> {
        let state = self.lock()?;

        let mut pending = Vec::new();
        let mut skipped = 0_u64;
        let mut no_landmarks = 0_u64;

        for (id, face) in &state.faces {
            let has_embedding = state
                .embeddings
                .iter()
                .any(|(known, known_model, _)| known == id && known_model == model);
            if has_embedding {
                skipped += 1;
                continue;
            }
            let (Some(landmarks), Some(path)) = (face.landmarks, path_of(&state, face.photo))
            else {
                no_landmarks += 1;
                continue;
            };
            pending.push(FaceToEmbed::new(
                *id, face.photo, path, face.area, landmarks,
            ));
        }

        Ok(EmbeddingScope {
            pending,
            skipped,
            no_landmarks,
        })
    }

    fn save_embedding(
        &self,
        face: FaceId,
        model: &ModelName,
        embedding: &Embedding,
    ) -> Result<(), StorageError> {
        let mut state = self.lock()?;
        state
            .embeddings
            .retain(|(known, known_model, _)| !(*known == face && known_model == model));
        state
            .embeddings
            .push((face, model.clone(), embedding.clone()));
        Ok(())
    }

    fn embedding_of(
        &self,
        face: FaceId,
        model: &ModelName,
    ) -> Result<Option<Embedding>, StorageError> {
        let state = self.lock()?;
        Ok(state
            .embeddings
            .iter()
            .find(|(known, known_model, _)| *known == face && known_model == model)
            .map(|(_, _, embedding)| embedding.clone()))
    }
}

impl ClusterStore for InMemoryPhotoRepository {
    fn embeddings_for_clustering(
        &self,
        model: &ModelName,
    ) -> Result<Vec<(FaceId, Embedding)>, StorageError> {
        let state = self.lock()?;
        let mut vectors: Vec<(FaceId, Embedding)> = state
            .embeddings
            .iter()
            .filter(|(_, known_model, _)| known_model == model)
            .map(|(face, _, embedding)| (*face, embedding.clone()))
            .collect();
        vectors.sort_by_key(|(face, _)| *face);
        Ok(vectors)
    }

    fn replace_clusters(
        &self,
        model: &ModelName,
        method: &str,
        clusters: &[Vec<FaceId>],
    ) -> Result<(), StorageError> {
        let mut state = self.lock()?;
        state
            .clusters
            .retain(|(_, known_model, _, _)| known_model != model);

        for faces in clusters {
            state.next_cluster_id += 1;
            let id = ClusterId::new(state.next_cluster_id);
            state
                .clusters
                .push((id, model.clone(), method.to_owned(), faces.clone()));
        }
        Ok(())
    }

    fn clusters(&self, model: &ModelName) -> Result<Vec<StoredCluster>, StorageError> {
        let state = self.lock()?;
        let mut clusters: Vec<StoredCluster> = state
            .clusters
            .iter()
            .filter(|(_, known_model, _, _)| known_model == model)
            .map(|(id, _, _, faces)| {
                let mut faces = faces.clone();
                faces.sort_unstable();
                StoredCluster { id: *id, faces }
            })
            .collect();
        clusters.sort_by_key(|cluster| cluster.id);
        Ok(clusters)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(byte: u8) -> Sha256Digest {
        Sha256Digest::from_hex(&format!("{byte:02x}").repeat(32)).expect("gültige Prüfsumme")
    }

    // photo-scan AC-2: Derselbe Inhalt zweimal ergibt eine Kennung, nicht zwei
    // Einträge — der Adapter ist idempotent über die Prüfsumme.
    #[test]
    fn upsert_is_idempotent() {
        let repository = InMemoryPhotoRepository::new();
        let first = repository.upsert_photo(&digest(0x01), 1024);
        let second = repository.upsert_photo(&digest(0x01), 1024);
        assert_eq!(first, Ok(PhotoId::new(1)));
        assert_eq!(second, first);
        assert_eq!(repository.count(), Ok(1));
    }

    // photo-scan AC-3: Zwei Pfade mit demselben Inhalt teilen sich ein Bild.
    #[test]
    fn files_share_one_photo() {
        let repository = InMemoryPhotoRepository::new();
        let photo = repository
            .upsert_photo(&digest(0x02), 2048)
            .expect("Bild anlegen");
        repository
            .save_file(&StoredFile::new("/a/eins.jpg".to_owned(), photo, 2048, 10))
            .expect("Fundstelle");
        repository
            .save_file(&StoredFile::new("/b/eins.jpg".to_owned(), photo, 2048, 10))
            .expect("Fundstelle");

        assert_eq!(repository.count(), Ok(1));
        assert_eq!(repository.count_files(), Ok(2));
        assert_eq!(
            repository
                .find_file("/b/eins.jpg")
                .map(|file| file.map(|f| f.photo)),
            Ok(Some(photo))
        );
        assert_eq!(repository.size_of(photo), Ok(Some(2048)));
    }

    // cli-pipeline-correctness AC-1: Ein Foto mit 0 gespeicherten Gesichtern
    // gilt für dieses Modell als untersucht und wird nicht erneut geliefert.
    #[test]
    fn zero_face_photo_is_not_reprocessed() {
        let repository = InMemoryPhotoRepository::new();
        let photo = repository
            .upsert_photo(&digest(0x03), 512)
            .expect("Bild anlegen");
        repository
            .save_file(&StoredFile::new("/a/leer.jpg".to_owned(), photo, 512, 1))
            .expect("Fundstelle");
        let model = ModelName::new("retinaface.onnx").expect("Modell");

        assert_eq!(
            repository
                .photos_without_faces(&model)
                .expect("offen")
                .len(),
            1
        );
        assert_eq!(repository.save_faces(photo, &model, &[]), Ok(0));
        assert_eq!(
            repository.photos_without_faces(&model).expect("offen"),
            Vec::new()
        );
    }
}
