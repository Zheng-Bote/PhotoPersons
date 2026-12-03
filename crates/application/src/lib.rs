//! Anwendungsschicht von PhotoPersons.
//!
//! Diese Schicht kennt die Ports des Fachkerns und stellt sie zu einem
//! Anwendungskontext zusammen. Fachlogik liegt in den Anwendungsfällen — etwa
//! [`scan::ScanService`] — und spricht ausschließlich über Ports mit der
//! Außenwelt.

pub mod cluster;
pub mod detect;
pub mod embed;
pub mod export;
pub mod person;
pub mod recognize;
pub mod scan;

use std::sync::Arc;

pub use cluster::{ClusterError, ClusterService, ClusterSummary};
pub use detect::{DetectError, DetectService, DetectSummary};
pub use embed::{EmbedError, EmbedService, EmbedSummary};
pub use export::{ExportError, ExportService};
pub use person::{AssignSummary, PersonError, PersonService};
use photopersons_domain::{FaceDetector, FaceEmbedder, PhotoRepository, StorageError};
pub use recognize::{RecognizeError, RecognizeService, RecognizeSummary};
pub use scan::{ScanService, ScanSummary};

/// Die Dateiendung eines Pfades nach dem letzten Punkt (leer, wenn keine vorhanden ist).
pub(crate) fn file_extension(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(_, extension)| extension)
}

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
    use photopersons_domain::{PhotoId, Sha256Digest, StoredFile};

    /// Testdoppel: merkt sich Aufrufe, ohne einen Bestand zu führen.
    #[derive(Debug, Default)]
    struct CountingRepository {
        photos: std::sync::Mutex<Vec<Sha256Digest>>,
        files: std::sync::Mutex<Vec<StoredFile>>,
    }

    impl PhotoRepository for CountingRepository {
        fn upsert_photo(
            &self,
            digest: &Sha256Digest,
            _size_bytes: u64,
        ) -> Result<PhotoId, StorageError> {
            let mut photos = self.photos.lock().expect("Sperre");
            if let Some(index) = photos.iter().position(|known| known == digest) {
                return Ok(PhotoId::new(index as u64 + 1));
            }
            photos.push(*digest);
            Ok(PhotoId::new(photos.len() as u64))
        }

        fn find_by_digest(&self, digest: &Sha256Digest) -> Result<Option<PhotoId>, StorageError> {
            let photos = self.photos.lock().expect("Sperre");
            Ok(photos
                .iter()
                .position(|known| known == digest)
                .map(|index| PhotoId::new(index as u64 + 1)))
        }

        fn count(&self) -> Result<u64, StorageError> {
            Ok(self.photos.lock().expect("Sperre").len() as u64)
        }

        fn find_file(&self, path: &str) -> Result<Option<StoredFile>, StorageError> {
            let files = self.files.lock().expect("Sperre");
            Ok(files.iter().find(|file| file.path == path).cloned())
        }

        fn save_file(&self, file: &StoredFile) -> Result<(), StorageError> {
            let mut files = self.files.lock().expect("Sperre");
            files.retain(|known| known.path != file.path);
            files.push(file.clone());
            Ok(())
        }

        fn count_files(&self) -> Result<u64, StorageError> {
            Ok(self.files.lock().expect("Sperre").len() as u64)
        }
    }

    // workspace-scaffold AC-2: Die Anwendungsschicht spricht nur über Ports mit
    // der Außenwelt; sie kennt keinen Adapter.
    #[test]
    fn application_counts_through_port() {
        let repository = Arc::new(CountingRepository::default());
        let application = Application::new(repository);
        assert_eq!(application.photo_count(), Ok(0));
        assert!(application.detector().is_none());
        assert!(application.embedder().is_none());
    }
}
