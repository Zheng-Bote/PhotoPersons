//! Fachliche Fehler.
//!
//! Die Fehler sind absichtlich klein und typisiert: Eine Schicht, die einen
//! Adapter aufruft, soll den Fehler einordnen können, ohne die Meldung zu
//! analysieren. Textfehler fremder Bibliotheken werden erst im Adapter zu
//! diesen Varianten verdichtet.

use std::fmt;

/// Verletzung einer fachlichen Regel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    /// Ein Fotopfad war leer.
    EmptyPhotoPath,
    /// Ein Fotopfad war nicht absolut.
    RelativePhotoPath(String),
    /// Ein Gesichtsbereich hatte keine Fläche.
    EmptyFaceBox,
    /// Ein Embedding hatte nicht die vorgeschriebene Länge.
    EmbeddingDimensions {
        /// Erwartete Dimension.
        expected: usize,
        /// Tatsächliche Dimension.
        actual: usize,
    },
    /// Ein Embedding enthielt keinen endlichen Wert.
    NonFiniteEmbedding,
    /// Ein Modellname war leer.
    EmptyModelName,
    /// Ein Prüfsummenwert war kein hexadezimaler SHA-256.
    InvalidDigest(String),
    /// Landmarken enthielten einen Wert, der nicht endlich ist.
    InvalidLandmarks,
    /// Ein Embedding ließ sich nicht auf Länge eins skalieren.
    EmptyEmbedding,
    /// Ein Personenname war leer oder bestand nur aus Leerraum.
    EmptyPersonName,
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPhotoPath => write!(f, "Der Fotopfad ist leer."),
            Self::RelativePhotoPath(path) => {
                write!(f, "Der Fotopfad ist nicht absolut: {path}")
            }
            Self::EmptyFaceBox => write!(f, "Der Gesichtsbereich hat keine Fläche."),
            Self::EmbeddingDimensions { expected, actual } => write!(
                f,
                "Das Embedding hat {actual} Dimensionen, erwartet sind {expected}."
            ),
            Self::NonFiniteEmbedding => {
                write!(
                    f,
                    "Das Embedding enthält einen Wert, der nicht endlich ist."
                )
            }
            Self::EmptyModelName => write!(f, "Der Modellname ist leer."),
            Self::InvalidDigest(value) => {
                write!(f, "Kein hexadezimaler SHA-256-Wert: {value}")
            }
            Self::InvalidLandmarks => {
                write!(
                    f,
                    "Die Landmarken enthalten einen Wert, der nicht endlich ist."
                )
            }
            Self::EmptyEmbedding => write!(
                f,
                "Das Embedding lässt sich nicht auf Länge eins skalieren."
            ),
            Self::EmptyPersonName => write!(f, "Der Personenname ist leer."),
        }
    }
}

impl std::error::Error for DomainError {}

/// Fehler einer Persistenz-Implementierung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageError {
    /// Ein Datensatz mit diesem Schlüssel existiert bereits.
    Conflict,
    /// Ein gesuchter Datensatz existiert nicht.
    NotFound(String),
    /// Der Speicher ist nicht verfügbar; die Meldung nennt den Grund.
    Unavailable(String),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict => write!(f, "Der Datensatz existiert bereits."),
            Self::NotFound(reason) => write!(f, "{reason}"),
            Self::Unavailable(reason) => write!(f, "Der Speicher ist nicht verfügbar: {reason}"),
        }
    }
}

impl std::error::Error for StorageError {}

/// Fehler einer Vision-Implementierung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VisionError {
    /// Das Modell wurde nicht geladen.
    ModelUnavailable(String),
    /// Das Bildformat wird nicht unterstützt.
    UnsupportedFormat(String),
    /// Die Inferenz ist fehlgeschlagen; die Meldung nennt den Grund.
    Inference(String),
}

impl fmt::Display for VisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ModelUnavailable(model) => {
                write!(f, "Das Modell ist nicht geladen: {model}")
            }
            Self::UnsupportedFormat(format) => {
                write!(f, "Das Bildformat wird nicht unterstützt: {format}")
            }
            Self::Inference(reason) => write!(f, "Die Inferenz ist fehlgeschlagen: {reason}"),
        }
    }
}

impl std::error::Error for VisionError {}
