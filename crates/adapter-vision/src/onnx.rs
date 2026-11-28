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
    AnchorConfig, ConfidenceMode, Detection, anchors, decode as decode_detections,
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

/// Ein RetinaFace-Detektor auf ONNX Runtime.
pub struct OnnxDetector {
    session: Mutex<Session>,
    settings: DetectorSettings,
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
    /// fehlt oder nicht ladbar ist.
    pub fn load(path: impl AsRef<Path>, settings: DetectorSettings) -> Result<Self, VisionError> {
        let path = path.as_ref();
        if !path.is_file() {
            return Err(VisionError::ModelUnavailable(format!(
                "{} (Datei fehlt)",
                path.display()
            )));
        }

        let model = ModelName::new(path.to_string_lossy().to_string())
            .map_err(|error| VisionError::ModelUnavailable(error.to_string()))?;

        let selected = backend::resolve(settings.backend)?;
        let environment = shared_environment()?;
        let mut builder = Session::builder(environment)
            .map_err(|error| VisionError::ModelUnavailable(format!("{}: {error}", path.display())))?
            .with_execution_providers(providers(selected))
            .map_err(|error| {
                VisionError::ModelUnavailable(format!("Backend `{selected}`: {error}"))
            })?;
        let session = builder.commit_from_file(path).map_err(|error| {
            VisionError::ModelUnavailable(format!("{}: {error}", path.display()))
        })?;

        debug!(
            model = model.as_str(),
            size = settings.size,
            backend = %selected,
            "detektor geladen"
        );

        Ok(Self {
            session: Mutex::new(session),
            settings,
            model,
            path: path.to_path_buf(),
            selected,
        })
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
        drop(outputs);
        drop(session);

        debug!(
            locations = location_shape,
            confidences = confidence_shape,
            "modellausgabe gelesen"
        );

        let expected = anchors(
            self.settings.size,
            self.settings.size,
            &self.settings.anchors,
        );
        let detections = decode_detections(
            &locations,
            &confidences,
            &expected,
            self.settings.anchors.variance,
            self.settings.score_threshold,
            self.settings.confidence,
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
fn to_faces(
    detections: Vec<Detection>,
    image: &DecodedImage,
    letterbox: &crate::preprocess::Letterbox,
) -> Vec<DetectedFace> {
    let mut faces = Vec::with_capacity(detections.len());
    for detection in detections {
        let area: ModelBox = detection.area;
        match letterbox.to_image(area, image.width(), image.height()) {
            Ok(area) => faces.push(DetectedFace::new(area, detection.confidence)),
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

/// Die Ausführungsorte, die für dieses Backend angemeldet werden.
///
/// Der genannte Ort steht vorn; CPU folgt als Rückfall, damit ein Modell mit
/// nicht unterstützten Operatoren nicht komplett scheitert.
fn providers(selected: Selected) -> Vec<ort::ep::ExecutionProviderDispatch> {
    let mut providers: Vec<ort::ep::ExecutionProviderDispatch> = Vec::new();
    match selected {
        Selected::Cpu => {}
        Selected::CoreMl => {
            #[cfg(feature = "coreml")]
            providers.push(ort::ep::CoreML::default().build());
        }
        Selected::Cuda => {
            #[cfg(feature = "cuda")]
            providers.push(ort::ep::CUDA::default().build());
        }
        Selected::Rocm => {
            #[cfg(feature = "rocm")]
            providers.push(ort::ep::ROCm::default().build());
        }
        Selected::OpenVino => {
            #[cfg(feature = "openvino")]
            providers.push(ort::ep::OpenVINO::default().build());
        }
    }
    providers.push(ort::ep::CPU::default().build());
    providers
}

/// Die Umgebung wird einmal je Prozess aufgebaut; ONNX Runtime erlaubt nicht
/// mehrere.
fn shared_environment() -> Result<&'static Environment, VisionError> {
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
