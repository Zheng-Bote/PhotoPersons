//! Übersetzt die Konfiguration in die Einstellungen der Adapter.
//!
//! Dieselbe Abbildung steht privat in `crates/cli/src/lib.rs`
//! (`detector_settings`, `embed`). Sie hier zu wiederholen ist eine bewusste
//! Entscheidung: Ein gemeinsamer Ort wäre `crates/infrastructure`, das dann an
//! `photopersons-adapter-vision` hinge — eine neue Kante in der Schichtung für
//! rund 35 Zeilen (`docs/design/bench.md`, Offene Punkte).

use photopersons_adapter_vision::{
    AnchorConfig, ChannelOrder, ConfidenceMode, DetectorSettings, EmbedderSettings, Requested,
};
use photopersons_infrastructure::config::{Channel, Confidence, Config};

/// Die Einstellungen des Detektors.
///
/// # Errors
///
/// Liefert einen Text, wenn das verlangte Backend unbekannt ist.
pub fn detector(config: &Config) -> Result<DetectorSettings, String> {
    Ok(DetectorSettings {
        size: config.detector.size,
        mean: config.detector.mean,
        std: config.detector.std,
        score_threshold: config.detector.score_threshold,
        nms_iou: config.detector.nms_iou,
        max_faces: config.detector.max_faces,
        backend: backend(config)?,
        confidence: match config.detector.confidence {
            Confidence::Softmax => ConfidenceMode::Softmax,
            Confidence::Logits => ConfidenceMode::Logits,
        },
        channel_order: match config.detector.channel_order {
            Channel::Rgb => ChannelOrder::Rgb,
            Channel::Bgr => ChannelOrder::Bgr,
        },
        anchors: AnchorConfig {
            strides: config.detector.strides,
            min_sizes: config.detector.min_sizes,
            aspect_ratios: config.detector.aspect_ratios.clone(),
            variance: config.detector.variance,
        },
    })
}

/// Die Einstellungen des Embedding-Modells.
///
/// # Errors
///
/// Liefert einen Text, wenn das verlangte Backend unbekannt ist.
pub fn embedder(config: &Config) -> Result<EmbedderSettings, String> {
    Ok(EmbedderSettings {
        size: config.embedding.size,
        mean: config.embedding.mean,
        std: config.embedding.std,
        dimensions: config.embedding.dimensions,
        backend: backend(config)?,
    })
}

/// Das verlangte Backend aus der Konfiguration.
fn backend(config: &Config) -> Result<Requested, String> {
    Requested::parse(&config.inference.backend.to_string()).map_err(|error| error.to_string())
}
