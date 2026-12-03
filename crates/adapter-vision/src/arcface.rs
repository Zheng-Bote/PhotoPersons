//! ArcFace als Embedding-Modell.
//!
//! Drei Schritte, die alle schiefgehen können, ohne dass es auffällt: ausrichten,
//! zuschneiden, normalisieren. Sie stehen hier zusammen, weil sie zusammengehören
//! — ein Vektor aus einem falsch ausgerichteten Ausschnitt ist nicht von einem
//! guten zu unterscheiden.
//!
//! Die Vorverarbeitung folgt der ArcFace-Referenz: 112×112, RGB, `(pixel − 127.5) / 127.5`.
//! Der Ausgabetensor hat 512 Werte; gespeichert wird der auf Länge eins
//! skalierte Vektor, weil Gesichter über den Winkel verglichen werden.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ort::session::Session;
use ort::value::Tensor;
use photopersons_domain::{
    DetectedFace, Embedding, FaceEmbedder, ImageRef, ModelName, VisionError,
};
use tracing::debug;

use crate::align::{Similarity, TEMPLATE_SIZE, crop_aligned};
use crate::backend::{self, Requested, Selected};
use crate::decode::{DecodedImage, decode};
use crate::onnx::{MAX_MODEL_BYTES, bounded_session_threads, load_session};

/// Einstellungen des Embedding-Modells.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbedderSettings {
    /// Kantenlänge des Modells.
    pub size: u32,
    /// Mittelwert je Farbkanal.
    pub mean: [f32; 3],
    /// Streuung je Farbkanal.
    pub std: [f32; 3],
    /// Erwartete Dimension des Vektors.
    pub dimensions: usize,
    /// Gewünschtes Backend.
    pub backend: Requested,
}

impl Default for EmbedderSettings {
    fn default() -> Self {
        Self {
            size: TEMPLATE_SIZE,
            mean: [127.5, 127.5, 127.5],
            std: [127.5, 127.5, 127.5],
            dimensions: photopersons_domain::EMBEDDING_DIMENSIONS,
            backend: Requested::Auto,
        }
    }
}

/// Ein ArcFace-Modell auf ONNX Runtime.
pub struct ArcFaceEmbedder {
    session: Mutex<Session>,
    settings: EmbedderSettings,
    model: ModelName,
    path: PathBuf,
    selected: Selected,
}

impl std::fmt::Debug for ArcFaceEmbedder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArcFaceEmbedder")
            .field("model", &self.model)
            .field("path", &self.path)
            .field("size", &self.settings.size)
            .field("backend", &self.selected)
            .finish_non_exhaustive()
    }
}

impl ArcFaceEmbedder {
    /// Lädt ein Modell aus einer Datei.
    ///
    /// # Errors
    ///
    /// Liefert [`VisionError::ModelUnavailable`] mit dem Pfad, wenn die Datei
    /// fehlt, das Größenlimit überschreitet oder nicht ladbar ist, und wenn das
    /// verlangte Backend fehlt.
    pub fn load(path: impl AsRef<Path>, settings: EmbedderSettings) -> Result<Self, VisionError> {
        Self::load_with_max_bytes(path, settings, MAX_MODEL_BYTES)
    }

    /// Lädt ein Modell aus einer Datei mit expliziter Größenobergrenze.
    ///
    /// # Errors
    ///
    /// Wie [`Self::load`].
    pub fn load_with_max_bytes(
        path: impl AsRef<Path>,
        settings: EmbedderSettings,
        max_bytes: u64,
    ) -> Result<Self, VisionError> {
        let path = path.as_ref();
        let model = ModelName::new(path.to_string_lossy().to_string())
            .map_err(|error| VisionError::ModelUnavailable(error.to_string()))?;

        let selected = backend::resolve(settings.backend)?;
        let session = load_session(path, selected, max_bytes)?;

        debug!(
            model = model.as_str(),
            size = settings.size,
            backend = %selected,
            threads = bounded_session_threads(),
            "embedding-modell geladen"
        );

        Ok(Self {
            session: Mutex::new(session),
            settings,
            model,
            path: path.to_path_buf(),
            selected,
        })
    }

    /// Der Ausführungsort, auf dem dieses Modell läuft.
    #[must_use]
    pub const fn backend(&self) -> Selected {
        self.selected
    }

    /// Berechnet das Embedding aus einem bereits ausgerichteten Ausschnitt.
    ///
    /// # Errors
    ///
    /// Liefert [`VisionError::Inference`], wenn die Ausführung scheitert oder
    /// die Ausgabe nicht die erwartete Dimension hat.
    pub fn embed_aligned(&self, crop: &DecodedImage) -> Result<Embedding, VisionError> {
        let size = self.settings.size;
        if crop.width() != size || crop.height() != size {
            return Err(VisionError::Inference(format!(
                "Der Ausschnitt hat {}×{}, erwartet sind {size}×{size}.",
                crop.width(),
                crop.height()
            )));
        }

        let mut values = vec![0.0_f32; (size as usize) * (size as usize) * 3];
        let plane = (size as usize) * (size as usize);
        for row in 0..size {
            for column in 0..size {
                let pixel = crop.pixel(column, row);
                for channel in 0..3 {
                    let raw = f32::from(pixel[channel]);
                    values[channel * plane + (row as usize) * (size as usize) + column as usize] =
                        (raw - self.settings.mean[channel]) / self.settings.std[channel];
                }
            }
        }

        let tensor = Tensor::from_array((vec![1_i64, 3, i64::from(size), i64::from(size)], values))
            .map_err(|error| VisionError::Inference(format!("Eingabe: {error}")))?;

        let mut session = self
            .session
            .lock()
            .map_err(|_| VisionError::Inference("Sitzungssperre vergiftet".to_owned()))?;
        let outputs = session
            .run(ort::inputs![tensor])
            .map_err(|error| VisionError::Inference(format!("Ausführung: {error}")))?;

        let (_, value) = outputs.iter().next().ok_or_else(|| {
            VisionError::Inference("Das Modell liefert keinen Tensor.".to_owned())
        })?;
        let (shape, data) = value
            .try_extract_tensor::<f32>()
            .map_err(|error| VisionError::Inference(format!("Ausgabe: {error}")))?;
        let values = data.to_vec();
        let shape = format!("{shape:?}");
        drop(outputs);
        drop(session);

        if values.len() != self.settings.dimensions {
            return Err(VisionError::Inference(format!(
                "Das Modell liefert {} Werte in {shape}, erwartet sind {}.",
                values.len(),
                self.settings.dimensions
            )));
        }

        Embedding::normalized_with_dimensions(values, self.settings.dimensions, self.model.clone())
            .map_err(|error| VisionError::Inference(error.to_string()))
    }

    /// Richtet ein Gesicht in einem bereits dekodierten Bild aus und berechnet
    /// sein Embedding.
    fn embed_in_decoded(
        &self,
        decoded: &DecodedImage,
        face: &DetectedFace,
    ) -> Result<Embedding, VisionError> {
        let Some(landmarks) = face.landmarks() else {
            return Err(VisionError::Inference(
                "Dem Gesicht fehlen die Landmarken; ohne sie lässt es sich nicht ausrichten."
                    .to_owned(),
            ));
        };
        let transform = Similarity::to_template(landmarks)?;
        let crop = crop_aligned(decoded, transform, self.settings.size)?;
        self.embed_aligned(&crop)
    }
}

impl FaceEmbedder for ArcFaceEmbedder {
    fn embed(&self, image: ImageRef<'_>, face: &DetectedFace) -> Result<Embedding, VisionError> {
        if face.landmarks().is_none() {
            return Err(VisionError::Inference(
                "Dem Gesicht fehlen die Landmarken; ohne sie lässt es sich nicht ausrichten."
                    .to_owned(),
            ));
        }
        let decoded = decode(image.bytes(), image.format())?;
        self.embed_in_decoded(&decoded, face)
    }

    fn embed_batch(
        &self,
        image: ImageRef<'_>,
        faces: &[DetectedFace],
    ) -> Vec<Result<Embedding, VisionError>> {
        if faces.is_empty() {
            return Vec::new();
        }
        // Ein Bild wird genau einmal dekodiert, unabhängig davon, wie viele
        // Gesichter darauf liegen (`cli-pipeline-correctness`, AC-6).
        let decoded = match decode(image.bytes(), image.format()) {
            Ok(decoded) => decoded,
            Err(error) => return (0..faces.len()).map(|_| Err(error.clone())).collect(),
        };
        faces
            .iter()
            .map(|face| self.embed_in_decoded(&decoded, face))
            .collect()
    }

    fn model_name(&self) -> &ModelName {
        &self.model
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    // face-embedding AC-4: Ein Ausschnitt in falscher Größe wird abgelehnt,
    // statt stillschweigend verzerrt zu werden.
    // cli-clean-code-ci AC-3: Der Test prüft `ArcFaceEmbedder::embed_aligned`
    // real gegen das Fixture-Modell statt nur Defaults abzulesen.
    #[test]
    fn wrong_crop_size_is_rejected() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("embedding-fixture.onnx");
        let settings = EmbedderSettings {
            backend: Requested::Cpu,
            ..EmbedderSettings::default()
        };
        let embedder = ArcFaceEmbedder::load(fixture, settings).expect("Fixture laden");
        let wrong_crop =
            DecodedImage::new(64, 64, vec![0_u8; 64 * 64 * 3]).expect("Testbild 64x64");

        let error = embedder
            .embed_aligned(&wrong_crop)
            .expect_err("Ausschnitt in falscher Größe muss abgelehnt werden");
        assert!(
            matches!(error, VisionError::Inference(ref reason) if reason.contains("64×64") && reason.contains("112×112")),
            "erwartet Größenfehler, war: {error}"
        );
    }
}
