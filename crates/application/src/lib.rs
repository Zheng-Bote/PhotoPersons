//! Anwendungsschicht von PhotoPersons.
//!
//! Diese Schicht kennt die Ports des Fachkerns und stellt sie zu einem
//! Anwendungskontext zusammen. Fachlogik der Pipeline (Scannen, Clustern,
//! Zuordnen) entsteht mit ihren jeweiligen Features; hier steht nur der
//! Aufbau der Abhängigkeiten (siehe PRD `workspace-scaffold`, Nicht-Ziele).

use std::sync::Arc;

use photopersons_domain::{FaceDetector, FaceEmbedder, PhotoRepository, StorageError};

/// Der zusammengesetzte Anwendungskontext.
///
/// Die Ports sind als `Arc<dyn …>` gehalten: Adapter werden beim Start gewählt
/// und bleiben danach unverändert. `None` bedeutet, dass der jeweilige Port in
/// diesem Lauf nicht bereitsteht — das CLI entscheidet, ob das ein Fehler ist.
#[derive(Clone)]
pub struct Application {
    photos: Arc<dyn PhotoRepository>,
    detector: Option<Arc<dyn FaceDetector>>,
    embedder: Option<Arc<dyn FaceEmbedder>>,
}

impl std::fmt::Debug for Application {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Application")
            .field("detector", &self.detector.is_some())
            .field("embedder", &self.embedder.is_some())
            .finish_non_exhaustive()
    }
}

impl Application {
    /// Baut den Kontext mit dem Pflicht-Port für den Fotobestand.
    #[must_use]
    pub fn new(photos: Arc<dyn PhotoRepository>) -> Self {
        Self {
            photos,
            detector: None,
            embedder: None,
        }
    }

    /// Ergänzt den Detektor-Port.
    #[must_use]
    pub fn with_detector(mut self, detector: Arc<dyn FaceDetector>) -> Self {
        self.detector = Some(detector);
        self
    }

    /// Ergänzt den Embedding-Port.
    #[must_use]
    pub fn with_embedder(mut self, embedder: Arc<dyn FaceEmbedder>) -> Self {
        self.embedder = Some(embedder);
        self
    }

    /// Der Port für den Fotobestand.
    #[must_use]
    pub fn photos(&self) -> &dyn PhotoRepository {
        Arc::as_ref(&self.photos)
    }

    /// Der Detektor-Port, falls einer verdrahtet ist.
    #[must_use]
    pub fn detector(&self) -> Option<&dyn FaceDetector> {
        self.detector.as_deref()
    }

    /// Der Embedding-Port, falls einer verdrahtet ist.
    #[must_use]
    pub fn embedder(&self) -> Option<&dyn FaceEmbedder> {
        self.embedder.as_deref()
    }

    /// Anzahl der Fotos im Bestand.
    ///
    /// # Errors
    ///
    /// Liefert weiter, was der Persistenz-Port meldet.
    pub fn photo_count(&self) -> Result<u64, StorageError> {
        self.photos().count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photopersons_domain::{PhotoId, PhotoRecord, Sha256Digest};

    #[derive(Debug, Default)]
    struct RecordingRepository {
        photos: std::sync::Mutex<Vec<PhotoRecord>>,
    }

    impl PhotoRepository for RecordingRepository {
        fn insert(&self, photo: &PhotoRecord) -> Result<PhotoId, StorageError> {
            let mut photos = self.photos.lock().expect("Sperre");
            photos.push(photo.clone());
            Ok(PhotoId::new(photos.len() as u64))
        }

        fn find_by_digest(&self, digest: &Sha256Digest) -> Result<Option<PhotoId>, StorageError> {
            let photos = self.photos.lock().expect("Sperre");
            Ok(photos
                .iter()
                .position(|photo| photo.digest() == *digest)
                .map(|index| PhotoId::new(index as u64 + 1)))
        }

        fn count(&self) -> Result<u64, StorageError> {
            Ok(self.photos.lock().expect("Sperre").len() as u64)
        }
    }

    // workspace-scaffold AC-2: Die Anwendungsschicht spricht nur über Ports mit
    // der Außenwelt; sie kennt keinen Adapter.
    #[test]
    fn application_counts_through_port() {
        let repository = Arc::new(RecordingRepository::default());
        let application = Application::new(repository.clone());
        assert_eq!(application.photo_count(), Ok(0));
        assert!(application.detector().is_none());
        assert!(application.embedder().is_none());
    }
}
