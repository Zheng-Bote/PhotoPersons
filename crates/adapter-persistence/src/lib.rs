//! Persistenz-Adapter von PhotoPersons ohne Datenträger.
//!
//! Der Bestand lebt im Arbeitsspeicher. Er dient Tests und Werkzeugen, die
//! keinen Bestand auf der Platte hinterlassen wollen; für den Betrieb ist
//! `photopersons-adapter-sqlite` zuständig. Beide erfüllen denselben Port, und
//! der Kern kennt keinen von beiden.

use std::collections::HashMap;
use std::sync::Mutex;

use photopersons_domain::{
    ModelName, PhotoId, PhotoRepository, Sha256Digest, StorageError, StoredFace, StoredFile,
};

/// Fotobestand im Arbeitsspeicher.
#[derive(Debug, Default)]
pub struct InMemoryPhotoRepository {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    next_id: u64,
    by_digest: HashMap<Sha256Digest, PhotoId>,
    sizes: HashMap<PhotoId, u64>,
    files: HashMap<String, StoredFile>,
    /// Gesichter je Foto und Modell; ein zweiter Lauf ersetzt den Eintrag.
    faces: Vec<(PhotoId, ModelName, Vec<StoredFace>)>,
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
        state.next_id += 1;
        let id = PhotoId::new(state.next_id);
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

impl photopersons_domain::FaceStore for InMemoryPhotoRepository {
    fn photos_without_faces(
        &self,
        model: &photopersons_domain::ModelName,
    ) -> Result<Vec<photopersons_domain::PhotoToProcess>, photopersons_domain::StorageError> {
        let state = self.lock()?;
        let mut pending: Vec<photopersons_domain::PhotoToProcess> = state
            .by_digest
            .values()
            .filter(|photo| {
                !state
                    .faces
                    .iter()
                    .any(|(id, name, _)| id == *photo && name == model)
            })
            .filter_map(|photo| {
                state
                    .files
                    .values()
                    .filter(|file| file.photo == *photo)
                    .map(|file| file.path.clone())
                    .min()
                    .map(|path| photopersons_domain::PhotoToProcess::new(*photo, path))
            })
            .collect();
        pending.sort_by_key(|job| job.photo);
        Ok(pending)
    }

    fn save_faces(
        &self,
        photo: photopersons_domain::PhotoId,
        model: &photopersons_domain::ModelName,
        faces: &[photopersons_domain::DetectedFace],
    ) -> Result<usize, photopersons_domain::StorageError> {
        let mut state = self.lock()?;
        state
            .faces
            .retain(|(id, name, _)| !(*id == photo && name == model));
        state.faces.push((
            photo,
            model.clone(),
            faces
                .iter()
                .map(|face| {
                    photopersons_domain::StoredFace::new(
                        photo,
                        face.area(),
                        face.confidence(),
                        model.clone(),
                    )
                })
                .collect(),
        ));
        Ok(faces.len())
    }

    fn faces_of(
        &self,
        photo: photopersons_domain::PhotoId,
        model: &photopersons_domain::ModelName,
    ) -> Result<Vec<photopersons_domain::StoredFace>, photopersons_domain::StorageError> {
        let state = self.lock()?;
        Ok(state
            .faces
            .iter()
            .filter(|(id, name, _)| *id == photo && name == model)
            .flat_map(|(_, _, faces)| faces.clone())
            .collect())
    }

    fn count_photos(&self) -> Result<u64, photopersons_domain::StorageError> {
        let state = self.lock()?;
        Ok(state.by_digest.len() as u64)
    }

    fn count_faces(&self) -> Result<u64, photopersons_domain::StorageError> {
        let state = self.lock()?;
        Ok(state
            .faces
            .iter()
            .map(|(_, _, faces)| faces.len() as u64)
            .sum())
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
}
