//! Ports zwischen Fachkern und Adaptern.
//!
//! Ein Port ist die einzige Stelle, an der eine Schicht von außen abhängt. Die
//! Traits beschreiben, was der Kern braucht, nicht wie es entsteht: Ob die
//! Fotos am Ende in SQLite liegen und die Embeddings aus ONNX Runtime, Candle
//! oder Tract kommen, entscheidet die Konfiguration im Adapter
//! (`constitution.md`, Architektur 3 und 4).

use crate::embedding::{Embedding, ModelName};
use crate::error::{StorageError, VisionError};
use crate::geometry::FaceBox;
use crate::ids::PhotoId;
use crate::photo::{PhotoRecord, Sha256Digest};

/// Zugriff auf den Fotobestand.
///
/// Der Vertrag ist absichtlich inhaltsorientiert: Ein Foto wird über seine
/// Prüfsumme wiedergefunden, nicht über seinen Pfad.
pub trait PhotoRepository: Send + Sync {
    /// Legt ein Foto an und gibt seine Kennung zurück.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Conflict`], wenn die Prüfsumme bereits existiert,
    /// und [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn insert(&self, photo: &PhotoRecord) -> Result<PhotoId, StorageError>;

    /// Sucht ein Foto über seine Prüfsumme.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn find_by_digest(&self, digest: &Sha256Digest) -> Result<Option<PhotoId>, StorageError>;

    /// Anzahl der gespeicherten Fotos.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn count(&self) -> Result<u64, StorageError>;

    /// Ob der Bestand leer ist.
    ///
    /// # Errors
    ///
    /// Liefert weiter, was [`PhotoRepository::count`] liefert.
    fn is_empty(&self) -> Result<bool, StorageError> {
        self.count().map(|count| count == 0)
    }
}

/// Ein Bildformat, das die Pipeline verarbeiten kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    /// JPEG.
    Jpeg,
    /// PNG.
    Png,
    /// WebP.
    WebP,
    /// HEIF oder HEIC (gleicher Container, gleiche Dekodierung).
    Heif,
    /// TIFF.
    Tiff,
    /// AVIF.
    Avif,
}

impl ImageFormat {
    /// Die übliche Dateiendung ohne Punkt.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::WebP => "webp",
            Self::Heif => "heif",
            Self::Tiff => "tiff",
            Self::Avif => "avif",
        }
    }
}

impl std::fmt::Display for ImageFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.extension())
    }
}

/// Ein kodiertes Bild als Eingabe für die Vision-Ports.
#[derive(Debug, Clone, Copy)]
pub struct ImageRef<'a> {
    bytes: &'a [u8],
    format: ImageFormat,
}

impl<'a> ImageRef<'a> {
    /// Verweist auf die Rohbytes eines Bildes.
    #[must_use]
    pub const fn new(bytes: &'a [u8], format: ImageFormat) -> Self {
        Self { bytes, format }
    }

    /// Die kodierten Bytes.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Das Format der Bytes.
    #[must_use]
    pub const fn format(&self) -> ImageFormat {
        self.format
    }
}

/// Ein vom Detektor gefundenes Gesicht.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetectedFace {
    area: FaceBox,
    confidence: f32,
}

impl DetectedFace {
    /// Legt ein Detektionsergebnis an.
    #[must_use]
    pub const fn new(area: FaceBox, confidence: f32) -> Self {
        Self { area, confidence }
    }

    /// Lage und Größe im Bild.
    #[must_use]
    pub const fn area(&self) -> FaceBox {
        self.area
    }

    /// Zuversicht des Detektors zwischen 0 und 1.
    #[must_use]
    pub const fn confidence(&self) -> f32 {
        self.confidence
    }
}

/// Findet Gesichter in einem Bild.
pub trait FaceDetector: Send + Sync {
    /// Erkennt Gesichter im Bild.
    ///
    /// # Errors
    ///
    /// Liefert [`VisionError::ModelUnavailable`], wenn das Modell nicht geladen
    /// ist, [`VisionError::UnsupportedFormat`] bei fremden Formaten und
    /// [`VisionError::Inference`], wenn die Ausführung fehlschlägt.
    fn detect(&self, image: ImageRef<'_>) -> Result<Vec<DetectedFace>, VisionError>;

    /// Das geladene Detektormodell.
    fn model_name(&self) -> &ModelName;
}

/// Erzeugt aus einem Gesichtsausschnitt ein Embedding.
pub trait FaceEmbedder: Send + Sync {
    /// Berechnet das Embedding für einen Bildausschnitt.
    ///
    /// # Errors
    ///
    /// Liefert dieselben Varianten wie [`FaceDetector::detect`]; zusätzlich
    /// [`VisionError::Inference`], wenn der Ausschnitt außerhalb des Bildes liegt.
    fn embed(&self, image: ImageRef<'_>, face: &DetectedFace) -> Result<Embedding, VisionError>;

    /// Das geladene Embedding-Modell.
    fn model_name(&self) -> &ModelName;
}
