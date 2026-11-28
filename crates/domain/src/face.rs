//! Gesichter im Bestand.
//!
//! Ein gespeichertes Gesicht ist ein Bereich im Bild, keine Bilddatei: Lage,
//! Größe und Zuversicht, dazu die Kennung des Modells, das es gefunden hat.
//! Damit bleibt nachvollziehbar, welche Ergebnisse von welchem Modell stammen,
//! und ein Modellwechsel kann die Gesichter neu berechnen, ohne den Bestand zu
//! verlieren (`constitution.md`, Architektur 6).

use crate::embedding::ModelName;
use crate::geometry::FaceBox;
use crate::ids::PhotoId;

/// Ein erkanntes und gespeichertes Gesicht.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredFace {
    /// Das Foto, in dem das Gesicht liegt.
    pub photo: PhotoId,
    /// Lage und Größe im Pixelraster des Fotos.
    pub area: FaceBox,
    /// Zuversicht des Detektors zwischen 0 und 1.
    pub confidence: f32,
    /// Modell, das dieses Gesicht gefunden hat.
    pub model: ModelName,
}

impl StoredFace {
    /// Legt ein gespeichertes Gesicht an.
    #[must_use]
    pub const fn new(photo: PhotoId, area: FaceBox, confidence: f32, model: ModelName) -> Self {
        Self {
            photo,
            area,
            confidence,
            model,
        }
    }
}

/// Ein Foto, das noch auf Gesichter wartet.
///
/// Der Pfad ist die Fundstelle, die gelesen werden soll. Liegt dasselbe Foto
/// unter mehreren Pfaden, genügt einer — der Inhalt ist derselbe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoToProcess {
    /// Kennung des Fotos.
    pub photo: PhotoId,
    /// Eine Fundstelle des Fotos.
    pub path: String,
}

impl PhotoToProcess {
    /// Legt einen Arbeitsauftrag an.
    #[must_use]
    pub fn new(photo: PhotoId, path: impl Into<String>) -> Self {
        Self {
            photo,
            path: path.into(),
        }
    }
}
