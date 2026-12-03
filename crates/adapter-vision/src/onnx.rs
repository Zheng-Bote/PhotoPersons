//! ONNX Runtime als Ausführungsort für RetinaFace.
//!
//! Der Adapter lädt ein Modell aus einer Datei, betreibt es über `ort` und
//! setzt die Kette aus Vor- und Nachverarbeitung davor und dahinter. Weil die
//! Nachverarbeitung als reine Funktion vorliegt ([`crate::retinaface`]), ist
//! hier nur die Verbindung zum Modell zu prüfen — nicht die Mathematik.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ort::environment::{Environment, init as init_environment};
use ort::session::Session;
use ort::value::Tensor;
use photopersons_domain::{DetectedFace, FaceDetector, ImageRef, ModelName, VisionError};
use tracing::debug;

use crate::backend::{self, Requested, Selected};
use crate::decode::{DecodedImage, decode};
use crate::preprocess::{ChannelOrder, ModelBox, prepare};
use crate::retinaface::non_maximum_suppression;
use crate::retinaface::{
    Anchor, AnchorConfig, ConfidenceMode, Detection, anchors, decode as decode_detections,
};

/// Einstellungen des Detektors.
///
/// Alles, was ein anderes Modell braucht, ist hier und in der Konfiguration
/// einstellbar — nicht im Code (`constitution.md`, Architektur 4).
#[derive(Debug, Clone, PartialEq)]
pub struct DetectorSettings {
    /// Kantenlänge, die das Modell erwartet.
    pub size: u32,
    /// Mittelwert je Farbkanal.
    pub mean: [f32; 3],
    /// Streuung je Farbkanal.
    pub std: [f32; 3],
    /// Anker-Layout des Modells.
    pub anchors: AnchorConfig,
    /// Mindestzuversicht, ab der ein Gesicht als gefunden gilt.
    pub score_threshold: f32,
    /// Überlappung, ab der eine Box verworfen wird.
    pub nms_iou: f32,
    /// Obergrenze der zurückgegebenen Gesichter je Bild.
    pub max_faces: usize,
    /// Gewünschtes Backend.
    pub backend: Requested,
    /// Wie die Zuversicht aus der Modellausgabe zu lesen ist.
    pub confidence: ConfidenceMode,
    /// Kanalreihenfolge, die das Modell erwartet.
    pub channel_order: ChannelOrder,
}

impl Default for DetectorSettings {
    fn default() -> Self {
        Self {
            size: 640,
            mean: [0.0, 0.0, 0.0],
            std: [1.0, 1.0, 1.0],
            anchors: AnchorConfig::standard_640(),
            score_threshold: 0.5,
            nms_iou: 0.4,
            max_faces: 750,
            backend: Requested::Auto,
            confidence: ConfidenceMode::Softmax,
            channel_order: ChannelOrder::Bgr,
        }
    }
}

/// Namen der beiden Ausgaben, die RetinaFace-Modelle üblicherweise tragen.
const LOCATION_OUTPUTS: [&str; 2] = ["loc", "bbox"];
const CONFIDENCE_OUTPUTS: [&str; 2] = ["conf", "score"];
const LANDMARK_OUTPUTS: [&str; 2] = ["landms", "landmarks"];

/// Maximale Dateigröße einer ONNX-Modelldatei (2 GiB; `constitution.md`,
/// Security 6 und 7).
pub const MAX_MODEL_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Obergrenze der Intra-Op-Threads je ONNX-Runtime-Sitzung (`constitution.md`,
/// Security 7).
pub const MAX_SESSION_THREADS: usize = 8;

/// Begrenzte Thread-Anzahl für ONNX-Runtime-Sitzungen.
#[must_use]
pub fn bounded_session_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .clamp(1, MAX_SESSION_THREADS)
}

/// Prüft eine Modelldatei und baut eine ONNX-Runtime-Sitzung mit begrenzten
/// Threads.
pub(crate) fn load_session(
    path: &Path,
    selected: Selected,
    max_bytes: u64,
) -> Result<Session, VisionError> {
    let metadata = std::fs::metadata(path)
        .map_err(|_| VisionError::ModelUnavailable(format!("{} (Datei fehlt)", path.display())))?;
    if !metadata.is_file() {
        return Err(VisionError::ModelUnavailable(format!(
            "{} (Datei fehlt)",
            path.display()
        )));
    }
    if metadata.len() > max_bytes {
        return Err(VisionError::ModelUnavailable(format!(
            "{} überschreitet das Größenlimit von {max_bytes} Bytes",
            path.display()
        )));
    }

    let threads = bounded_session_threads();
    let environment = shared_environment()?;
    let mut builder = Session::builder(environment)
        .map_err(|error| VisionError::ModelUnavailable(format!("{}: {error}", path.display())))?
        .with_intra_threads(threads)
        .map_err(|error| VisionError::ModelUnavailable(format!("Threads: {error}")))?
        .with_inter_threads(1)
        .map_err(|error| VisionError::ModelUnavailable(format!("Threads: {error}")))?
        .with_execution_providers(backend::providers(selected))
        .map_err(|error| VisionError::ModelUnavailable(format!("Backend `{selected}`: {error}")))?;
    builder
        .commit_from_file(path)
        .map_err(|error| VisionError::ModelUnavailable(format!("{}: {error}", path.display())))
}

/// Ein RetinaFace-Detektor auf ONNX Runtime.
pub struct OnnxDetector {
    session: Mutex<Session>,
    settings: DetectorSettings,
    cached_anchors: Vec<Anchor>,
    model: ModelName,
    path: PathBuf,
    selected: Selected,
}

impl std::fmt::Debug for OnnxDetector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnnxDetector")
            .field("model", &self.model)
            .field("path", &self.path)
            .field("size", &self.settings.size)
            .field("backend", &self.selected)
            .finish_non_exhaustive()
    }
}

impl OnnxDetector {
    /// Lädt ein Modell aus einer Datei.
    ///
    /// # Errors
    ///
    /// Liefert [`VisionError::ModelUnavailable`] mit dem Pfad, wenn die Datei
    /// fehlt, das Größenlimit überschreitet oder nicht ladbar ist.
    pub fn load(path: impl AsRef<Path>, settings: DetectorSettings) -> Result<Self, VisionError> {
        Self::load_with_max_bytes(path, settings, MAX_MODEL_BYTES)
    }

    /// Lädt ein Modell aus einer Datei mit expliziter Größenobergrenze.
    ///
    /// # Errors
    ///
    /// Wie [`Self::load`].
    pub fn load_with_max_bytes(
        path: impl AsRef<Path>,
        settings: DetectorSettings,
        max_bytes: u64,
    ) -> Result<Self, VisionError> {
        let path = path.as_ref();
        let model = ModelName::new(path.to_string_lossy().to_string())
            .map_err(|error| VisionError::ModelUnavailable(error.to_string()))?;

        let selected = backend::resolve(settings.backend)?;
        let session = load_session(path, selected, max_bytes)?;
        let cached_anchors = anchors(settings.size, settings.size, &settings.anchors);

        debug!(
            model = model.as_str(),
            size = settings.size,
            anchors = cached_anchors.len(),
            backend = %selected,
            threads = bounded_session_threads(),
            "detektor geladen"
        );

        Ok(Self {
            session: Mutex::new(session),
            settings,
            cached_anchors,
            model,
            path: path.to_path_buf(),
            selected,
        })
    }

    /// Anzahl der beim Laden vorberechneten Anker.
    #[must_use]
    pub fn anchor_count(&self) -> usize {
        self.cached_anchors.len()
    }

    /// Das geladene Modell.
    #[must_use]
    pub fn model(&self) -> &ModelName {
        &self.model
    }

    /// Die Einstellungen.
    #[must_use]
    pub const fn settings(&self) -> &DetectorSettings {
        &self.settings
    }

    /// Wo das Modell liegt.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Der Ausführungsort, auf dem dieses Modell läuft.
    #[must_use]
    pub const fn backend(&self) -> Selected {
        self.selected
    }

    /// Erkennt Gesichter in bereits dekodierten Pixeln.
    ///
    /// # Errors
    ///
    /// Liefert [`VisionError::Inference`], wenn die Ausführung scheitert oder
    /// das Modell andere Tensorformen liefert als die Anker erwarten.
    pub fn detect_decoded(&self, image: &DecodedImage) -> Result<Vec<DetectedFace>, VisionError> {
        let input = prepare(
            image,
            self.settings.size,
            self.settings.mean,
            self.settings.std,
            self.settings.channel_order,
        )?;
        let tensor = Tensor::from_array((
            vec![
                1_i64,
                3,
                i64::from(self.settings.size),
                i64::from(self.settings.size),
            ],
            input.values,
        ))
        .map_err(|error| VisionError::Inference(format!("Eingabe: {error}")))?;

        // ONNX Runtime verlangt für `run` eine veränderliche Sitzung; hinter
        // dem Port ist `detect` aber `&self`. Die Sperre macht daraus wieder
        // eine exklusive Ausführung — dasselbe Modell darf nicht gleichzeitig
        // rechnen, und genau das ist der Zweck.
        let mut session = self
            .session
            .lock()
            .map_err(|_| VisionError::Inference("Sitzungssperre vergiftet".to_owned()))?;
        let outputs = session
            .run(ort::inputs![tensor])
            .map_err(|error| VisionError::Inference(format!("Ausführung: {error}")))?;

        let (locations, location_shape) = extract(&outputs, &LOCATION_OUTPUTS)?;
        let (confidences, confidence_shape) = extract(&outputs, &CONFIDENCE_OUTPUTS)?;
        // Landmarken sind optional: Ein Modell ohne sie ist weiter nutzbar,
        // dann entstehen allerdings keine Embeddings (face-embedding, AC-7).
        let landmarks = extract(&outputs, &LANDMARK_OUTPUTS)
            .ok()
            .map(|(values, _)| values);
        drop(outputs);
        drop(session);

        debug!(
            locations = location_shape,
            confidences = confidence_shape,
            "modellausgabe gelesen"
        );

        let detections = decode_detections(
            &locations,
            &confidences,
            &self.cached_anchors,
            self.settings.anchors.variance,
            self.settings.score_threshold,
            self.settings.confidence,
            landmarks.as_deref(),
        )
        .map_err(VisionError::Inference)?;

        let kept =
            non_maximum_suppression(detections, self.settings.nms_iou, self.settings.max_faces);
        Ok(to_faces(kept, image, &input.letterbox))
    }
}

impl FaceDetector for OnnxDetector {
    fn detect(&self, image: ImageRef<'_>) -> Result<Vec<DetectedFace>, VisionError> {
        let decoded = decode(image.bytes(), image.format())?;
        self.detect_decoded(&decoded)
    }

    fn model_name(&self) -> &ModelName {
        &self.model
    }
}

/// Rechnet die gefundenen Boxen ins Bild und verwirft, was keinen Bereich hat.
///
/// Die Landmarken werden mit derselben Umrechnung wie die Box ins Bild
/// zurückgerechnet. Ohne sie bleibt das Gesicht ohne Landmarken; es wird dann
/// gespeichert, aber nicht eingebettet.
fn to_faces(
    detections: Vec<Detection>,
    image: &DecodedImage,
    letterbox: &crate::preprocess::Letterbox,
) -> Vec<DetectedFace> {
    let mut faces = Vec::with_capacity(detections.len());
    for detection in detections {
        let area: ModelBox = detection.area;
        match letterbox.to_image(area, image.width(), image.height()) {
            Ok(area) => {
                let mut face = DetectedFace::new(area, detection.confidence);
                if let Some(points) = detection.landmarks {
                    let mapped = points.map(|point| {
                        letterbox.point_to_image(point, image.width(), image.height())
                    });
                    face = face.with_landmarks(photopersons_domain::Landmarks::new(mapped));
                }
                faces.push(face);
            }
            Err(reason) => debug!(reason = %reason, "box verworfen"),
        }
    }
    faces
}

/// Liest einen Tensor als flache `f32`-Folge.
fn extract(
    outputs: &ort::session::SessionOutputs<'_>,
    names: &[&str],
) -> Result<(Vec<f32>, String), VisionError> {
    let mut last_error = String::from("keine passende Ausgabe gefunden");
    for name in names {
        if let Some(value) = outputs.get(name) {
            let (shape, data) = value.try_extract_tensor::<f32>().map_err(|error| {
                VisionError::Inference(format!("Ausgabe `{name}` ist kein f32-Tensor: {error}"))
            })?;
            return Ok((data.to_vec(), format!("{shape:?}")));
        }
        last_error = format!("Ausgabe `{name}` fehlt");
    }
    Err(VisionError::Inference(last_error))
}

/// Die Umgebung wird einmal je Prozess aufgebaut; ONNX Runtime erlaubt nicht
/// mehrere.
pub(crate) fn shared_environment() -> Result<&'static Environment, VisionError> {
    use std::sync::OnceLock;
    static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();

    if let Some(environment) = ENVIRONMENT.get() {
        return Ok(environment);
    }
    let environment = init_environment()
        .build()
        .map_err(|error| VisionError::ModelUnavailable(format!("Umgebung: {error}")))?;
    match ENVIRONMENT.set(environment) {
        Ok(()) => ENVIRONMENT
            .get()
            .ok_or_else(|| VisionError::ModelUnavailable("Umgebung verloren".to_owned())),
        Err(_) => ENVIRONMENT
            .get()
            .ok_or_else(|| VisionError::ModelUnavailable("Umgebung verloren".to_owned())),
    }
}
