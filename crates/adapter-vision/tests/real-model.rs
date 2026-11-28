//! Test gegen echte Modellgewichte.
//!
//! Die übrigen Tests arbeiten mit einem konstanten Fixture-Modell: Sie belegen
//! die Kette, nicht die Erkennungsleistung. Ohne echte Gewichte bleibt offen,
//! ob die Vorverarbeitung und die Auslegung der Zuversicht zu einem trainierten
//! Modell passen — und genau dort lagen die beiden Abweichungen, die
//! `detector-accuracy` behoben hat.
//!
//! Der Test läuft nur, wenn ein Modell benannt wird:
//!
//! ```bash
//! PHOTOPERSONS_TEST_MODEL=/pfad/retinaface_r50.onnx \
//! PHOTOPERSONS_TEST_IMAGE=/pfad/foto.jpg \
//!   cargo test -p photopersons-adapter-vision --test real-model -- --ignored --nocapture
//! ```
//!
//! Beide Pfade gehören nicht ins Repository; Gewichte sind groß und
//! lizenzabhängig (siehe NOTICE).

use std::path::PathBuf;

use photopersons_adapter_vision::{
    AnchorConfig, ChannelOrder, ConfidenceMode, DetectorSettings, OnnxDetector, Requested,
};
use photopersons_domain::{FaceDetector, ImageFormat, ImageRef};

fn from_env(name: &str) -> Option<PathBuf> {
    std::env::var(name).ok().map(PathBuf::from)
}

/// Einstellungen der Referenzfamilie (biubug6, ResNet50).
fn reference_settings() -> DetectorSettings {
    DetectorSettings {
        size: 640,
        mean: [104.0, 117.0, 123.0],
        std: [1.0, 1.0, 1.0],
        anchors: AnchorConfig::standard_640(),
        score_threshold: 0.5,
        nms_iou: 0.4,
        max_faces: 750,
        backend: Requested::Cpu,
        confidence: ConfidenceMode::Softmax,
        channel_order: ChannelOrder::Bgr,
    }
}

// detector-accuracy AC-5: Mit echten Gewichten liefert die Kette Zuversichten
// über 0,9 auf einem Bild mit klarem Gesicht. Läuft nur mit gesetzter
// Umgebungsvariable; ohne sie ist der Test übersprungen statt falsch.
#[test]
#[ignore = "braucht PHOTOPERSONS_TEST_MODEL und PHOTOPERSONS_TEST_IMAGE"]
fn real_model_reports_high_confidence() {
    let Some(model) = from_env("PHOTOPERSONS_TEST_MODEL") else {
        println!("PHOTOPERSONS_TEST_MODEL nicht gesetzt — übersprungen");
        return;
    };
    let Some(image) = from_env("PHOTOPERSONS_TEST_IMAGE") else {
        println!("PHOTOPERSONS_TEST_IMAGE nicht gesetzt — übersprungen");
        return;
    };

    let bytes = std::fs::read(&image).expect("Testbild lesbar");
    let format = image
        .extension()
        .and_then(|extension| extension.to_str())
        .and_then(ImageFormat::from_extension)
        .expect("bekannte Bildendung");

    let detector = OnnxDetector::load(&model, reference_settings()).expect("Modell laden");
    let faces = detector
        .detect(ImageRef::new(&bytes, format))
        .expect("Erkennung");

    let best = faces
        .iter()
        .map(photopersons_domain::DetectedFace::confidence)
        .fold(0.0_f32, f32::max);

    println!(
        "{} Gesichter, höchste Zuversicht {best:.4}, Modell {}",
        faces.len(),
        model.display()
    );

    assert!(!faces.is_empty(), "kein Gesicht gefunden");
    assert!(
        best > 0.9,
        "Die höchste Zuversicht war {best:.4}. Liegt sie um 0,7, wird eine \
         Softmax-Ausgabe als Logits gelesen — dann stimmt `detector.confidence` nicht."
    );

    for face in &faces {
        let area = face.area();
        println!(
            "  {}x{} bei ({}, {}) — {:.4}",
            area.width(),
            area.height(),
            area.x(),
            area.y(),
            face.confidence()
        );
    }
}
