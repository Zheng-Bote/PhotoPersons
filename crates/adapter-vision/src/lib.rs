//! Vision-Adapter: Bilddekodierung und Gesichtserkennung.
//!
//! Die Kette besteht aus vier Teilen, die einzeln prüfbar sind:
//!
//! - [`decode`] — Bytes zu Pixeln (JPEG, PNG, WebP, TIFF, AVIF).
//! - [`preprocess`] — Pixel zu einem NCHW-Tensor samt Umrechnung zurück.
//! - [`retinaface`] — Modellausgabe zu Boxen: Anker, Dekodierung, NMS.
//! - [`onnx`] — das Modell selbst, über ONNX Runtime.
//!
//! Dazu [`backend`]: welcher Ausführungsort benutzt wird und warum.
//!
//! Der Kern kennt keine dieser Bibliotheken. Er kennt [`photopersons_domain::FaceDetector`],
//! und [`OnnxDetector`] erfüllt ihn (`constitution.md`, Architektur 1 und 3).

pub mod align;
pub mod arcface;
pub mod backend;
pub mod decode;
pub mod onnx;
pub mod preprocess;
pub mod retinaface;

pub use align::{ARCFACE_TEMPLATE, Similarity, TEMPLATE_SIZE, crop_aligned};
pub use arcface::{ArcFaceEmbedder, EmbedderSettings};
pub use backend::{Requested, Selected};
pub use decode::{DecodedImage, decode};
pub use onnx::{DetectorSettings, OnnxDetector};
pub use preprocess::{ChannelOrder, Letterbox, ModelBox, ModelInput, prepare};
pub use retinaface::{
    Anchor, AnchorConfig, ConfidenceMode, Detection, anchors, non_maximum_suppression,
};
