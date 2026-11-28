//! Integrationstest der Erkennungskette mit einem echten ONNX-Modell.
//!
//! Das Fixture-Modell (`fixtures/detector-fixture.onnx`, erzeugt von
//! `tools/model-fixture.py`) gibt konstante Tensoren aus: Anker 0 trägt ein
//! Gesicht mit hoher Zuversicht, alle anderen Anker sind Hintergrund. Damit ist
//! jede Stufe echt — Sitzung laden, Eingabe binden, Ausgabe lesen, Anker
//! zuordnen, dekodieren, NMS, Koordinaten zurückrechnen — und das Ergebnis
//! dennoch exakt vorhersagbar.

use std::path::PathBuf;

use image::{ImageBuffer, ImageEncoder, Rgb};
use photopersons_adapter_vision::{AnchorConfig, DetectorSettings, OnnxDetector, Requested};
use photopersons_domain::{FaceDetector, ImageFormat, ImageRef};

/// Die Anker-Konfiguration, zu der das Fixture-Modell passt.
fn fixture_anchors() -> AnchorConfig {
    AnchorConfig {
        strides: [8, 16, 32],
        min_sizes: [[2.0, 4.0], [4.0, 8.0], [8.0, 16.0]],
        aspect_ratios: vec![1.0],
        variance: [0.1, 0.2],
    }
}

fn settings() -> DetectorSettings {
    DetectorSettings {
        size: 32,
        mean: [0.0, 0.0, 0.0],
        std: [1.0, 1.0, 1.0],
        anchors: fixture_anchors(),
        score_threshold: 0.5,
        nms_iou: 0.4,
        max_faces: 100,
        backend: Requested::Auto,
    }
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("detector-fixture.onnx")
}

/// Ein einfarbiges PNG mit einem hellen Feld, das wie ein Gesicht aussieht.
fn png(width: u32, height: u32) -> Vec<u8> {
    let buffer: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(width, height, |x, y| {
        if (20..40).contains(&x) && (20..40).contains(&y) {
            Rgb([240, 200, 190])
        } else {
            Rgb([20, 24, 28])
        }
    });
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            buffer.as_raw(),
            width,
            height,
            image::ExtendedColorType::Rgb8,
        )
        .expect("PNG kodieren");
    bytes
}

// face-detection AC-6: Das Modell wird geladen und ausgeführt; die gefundene
// Box stammt aus der Modellausgabe und ist gegen den Anker nachgerechnet.
#[test]
fn model_runs_and_reports_the_anchor_box() {
    let detector = OnnxDetector::load(fixture_path(), settings()).expect("Modell laden");
    assert_eq!(detector.backend().to_string(), "cpu");

    let bytes = png(64, 64);
    let faces = detector
        .detect(ImageRef::new(&bytes, ImageFormat::Png))
        .expect("Erkennung");

    assert_eq!(faces.len(), 1, "{faces:?}");
    let face = faces[0];
    // Anker 0 liegt bei (4,4) mit 2x2 Pixeln im Modellraster; das Bild ist
    // doppelt so groß, also bei (6,6) mit 4x4 Pixeln.
    assert_eq!(face.area().x(), 6);
    assert_eq!(face.area().y(), 6);
    assert_eq!(face.area().width(), 4);
    assert_eq!(face.area().height(), 4);
    assert!(face.confidence() > 0.99, "{}", face.confidence());
}

// face-detection AC-6: Ein fehlendes Modell nennt den Pfad, statt zu raten.
#[test]
fn missing_model_names_the_path() {
    let missing = PathBuf::from("/kein/pfad/zum/modell.onnx");
    let error = OnnxDetector::load(&missing, settings()).expect_err("Modell fehlt");
    let message = error.to_string();
    assert!(message.contains("/kein/pfad/zum/modell.onnx"), "{message}");
    assert!(message.contains("fehlt"), "{message}");
}

// face-detection AC-7: Ein ausdrücklich verlangtes, nicht gebautes Backend wird
// abgelehnt, statt stillschweigend auf CPU zu laufen.
#[test]
fn unavailable_backend_is_rejected() {
    if cfg!(all(feature = "cuda", target_os = "linux")) {
        return;
    }
    let mut settings = settings();
    settings.backend = Requested::Cuda;
    let error = OnnxDetector::load(fixture_path(), settings).expect_err("CUDA");
    assert!(error.to_string().contains("cuda"), "{error}");
}

// face-detection AC-1: HEIF wird nicht dekodiert und als solches gemeldet; der
// Detektor liefert keinen leeren Treffer vor.
#[test]
fn heif_is_reported_not_silently_skipped() {
    let detector = OnnxDetector::load(fixture_path(), settings()).expect("Modell laden");
    let error = detector
        .detect(ImageRef::new(b"nicht wirklich heif", ImageFormat::Heif))
        .expect_err("HEIF");
    assert!(error.to_string().contains("HEIF"), "{error}");
}

// face-detection AC-6: Der Modellname im Port ist der Pfad des Modells; damit
// trägt jedes gespeicherte Gesicht die Herkunft.
#[test]
fn model_name_is_the_path() {
    let detector = OnnxDetector::load(fixture_path(), settings()).expect("Modell laden");
    assert!(
        detector
            .model_name()
            .as_str()
            .ends_with("detector-fixture.onnx")
    );
}
