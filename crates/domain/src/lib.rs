//! Fachkern von PhotoPersons.
//!
//! Dieses Crate enthält Kennungen, Wertobjekte und die Ports, über die
//! Application und Adapter miteinander sprechen. Es hängt absichtlich an
//! keiner Infrastruktur-Bibliothek: keine Datenbank, kein Dateisystem, keine
//! Inferenz-Laufzeit. Wer hier eine solche Abhängigkeit hinzufügt, bricht die
//! Schichtung aus `constitution.md` (Architektur 1 und 2).

pub mod cluster;
pub mod embedding;
pub mod error;
pub mod export;
pub mod face;
pub mod geometry;
pub mod ids;
pub mod person;
pub mod photo;
pub mod ports;
pub mod recognition;
pub mod scan;

pub use cluster::{
    ClusterSettings, ClusteringError, Labels, Method, cosine_distance, dbscan, effective_method,
    hdbscan,
};
pub use embedding::{EMBEDDING_DIMENSIONS, Embedding, ModelName};
pub use error::{DomainError, StorageError, VisionError};
pub use export::{ExportDocument, ExportPerson, ExportPhoto, FormatError};
pub use face::{FaceToEmbed, PhotoToProcess, StoredFace};
pub use geometry::{FaceBox, Landmark, Landmarks};
pub use ids::{ClusterId, FaceId, PersonId, PhotoId};
pub use person::{PersonName, StoredPerson};
pub use photo::{PhotoPath, Sha256Digest};
pub use ports::{
    ClusterStore, Clusterer, ClusteringRequest, DetectedFace, EmbeddingScope, EmbeddingStore,
    ExportFormatter, ExportStore, FaceDetector, FaceEmbedder, FaceStore, HashOutcome, ImageFormat,
    ImageLoader, ImageRef, PersonStore, PhotoRepository, PhotoSource, RecognitionStore,
    ScanBatchEntry, ScanBatchOutcome, StoredCluster, UnassignedFaces,
};
pub use recognition::{Outcome, RecognitionSettings, Reference, ReferenceScope, recognize};
pub use scan::{ScanError, SourceFile, StoredFile};
