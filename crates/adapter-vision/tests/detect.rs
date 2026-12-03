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
use photopersons_adapter_vision::{
    AnchorConfig, ChannelOrder, ConfidenceMode, DetectorSettings, OnnxDetector, Requested,
};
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
        confidence: ConfidenceMode::Logits,
        channel_order: ChannelOrder::Rgb,
    }
}

fn softmax_settings() -> DetectorSettings {
    DetectorSettings {
        confidence: ConfidenceMode::Softmax,
        ..settings()
    }
}

fn softmax_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("detector-fixture-softmax.onnx")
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

// detector-accuracy AC-1: Ein Modell, das Softmax-Wahrscheinlichkeiten liefert,
// wird als Softmax gelesen — die Zuversicht ist dann nahe 1, nicht 0,73 wie bei
// der Logits-Formel.
#[test]
fn softmax_output_is_read_as_probability() {
    let detector = OnnxDetector::load(softmax_fixture(), softmax_settings()).expect("Modell laden");
    let bytes = png(64, 64);
    let faces = detector
        .detect(ImageRef::new(&bytes, ImageFormat::Png))
        .expect("Erkennung");

    assert_eq!(faces.len(), 1, "{faces:?}");
    assert!(
        faces[0].confidence() > 0.99,
        "Softmax-Ausgabe muss als Wahrscheinlichkeit übernommen werden, war {}",
        faces[0].confidence()
    );
}

// detector-accuracy AC-1: Dasselbe Softmax-Modell mit der Logits-Formel
// gelesen ergibt einen deutlich kleineren Wert — der Fehler, den dieses Feature
// behebt, ist also tatsächlich messbar und nicht nur theoretisch.
#[test]
fn softmax_output_misread_as_logits_is_measurably_wrong() {
    let mut wrong = softmax_settings();
    wrong.confidence = ConfidenceMode::Logits;

    let detector = OnnxDetector::load(softmax_fixture(), wrong).expect("Modell laden");
    let bytes = png(64, 64);
    let faces = detector
        .detect(ImageRef::new(&bytes, ImageFormat::Png))
        .expect("Erkennung");

    assert_eq!(faces.len(), 1, "{faces:?}");
    assert!(
        faces[0].confidence() < 0.75,
        "Mit der falschen Formel muss die Zuversicht deutlich kleiner sein, war {}",
        faces[0].confidence()
    );
}

// detector-accuracy AC-2: Die Kanalreihenfolge wirkt sich auf den Tensor aus.
// Ein Bild mit klar verschiedenen Kanälen wird in beiden Reihenfolgen
// vorverarbeitet; die Werte unterscheiden sich an derselben Stelle.
#[test]
fn channel_order_changes_the_tensor() {
    use photopersons_adapter_vision::preprocess::prepare;

    let pixels: Vec<u8> = (0..16 * 16).flat_map(|_| [10_u8, 20, 30]).collect();
    let image = photopersons_adapter_vision::DecodedImage::new(16, 16, pixels).expect("Bild");

    let rgb = prepare(&image, 16, [0.0; 3], [1.0; 3], ChannelOrder::Rgb).expect("rgb");
    let bgr = prepare(&image, 16, [0.0; 3], [1.0; 3], ChannelOrder::Bgr).expect("bgr");

    let channel = |values: &[f32], index: usize| values[index * 256];
    assert_eq!(channel(&rgb.values, 0), 10.0, "RGB: Kanal 0 ist Rot");
    assert_eq!(channel(&bgr.values, 0), 30.0, "BGR: Kanal 0 ist Blau");
    assert_eq!(channel(&bgr.values, 1), 20.0, "Grün bleibt in der Mitte");
    assert_eq!(channel(&bgr.values, 2), 10.0, "BGR: Kanal 2 ist Rot");
}

// face-embedding AC-1: Ein Modell mit `landms`-Tensor liefert Landmarken, und
// sie liegen im Bild — nicht in Modellkoordinaten.
#[test]
fn landmarks_are_reported_and_inside_the_image() {
    let detector = OnnxDetector::load(fixture_path(), settings()).expect("Modell laden");
    let bytes = png(64, 64);
    let faces = detector
        .detect(ImageRef::new(&bytes, ImageFormat::Png))
        .expect("Erkennung");

    assert_eq!(faces.len(), 1);
    let landmarks = faces[0].landmarks().expect("Landmarken fehlen");
    for point in landmarks.points {
        assert!((0.0..64.0).contains(&point.x), "{point:?}");
        assert!((0.0..64.0).contains(&point.y), "{point:?}");
    }
}

// face-embedding AC-1: Ein Modell ohne `landms`-Tensor liefert keine
// Landmarken — nicht etwa Nullpunkte, die in der Ausrichtung landen würden.
#[test]
fn model_without_landmarks_reports_none() {
    let detector = OnnxDetector::load(softmax_fixture(), softmax_settings()).expect("Modell laden");
    let bytes = png(64, 64);
    let faces = detector
        .detect(ImageRef::new(&bytes, ImageFormat::Png))
        .expect("Erkennung");

    assert_eq!(faces.len(), 1);
    assert_eq!(faces[0].landmarks(), None);
}

// cli-security-hardening AC-7: Modelldateien oberhalb der Größenobergrenze
// werden vor dem Laden abgelehnt, und die ONNX-Sitzung nutzt begrenzte Threads.
#[test]
fn oversized_model_file_is_rejected_and_threads_are_bounded() {
    let error = OnnxDetector::load_with_max_bytes(fixture_path(), settings(), 16)
        .expect_err("Modell über Größenlimit muss abgelehnt werden");
    assert!(
        matches!(error, photopersons_domain::VisionError::ModelUnavailable(_)),
        "{error}"
    );
    assert!(error.to_string().contains("Größenlimit"), "{error}");

    let embed_error = photopersons_adapter_vision::ArcFaceEmbedder::load_with_max_bytes(
        fixture_path(),
        photopersons_adapter_vision::EmbedderSettings::default(),
        16,
    )
    .expect_err("Embedding-Modell über Größenlimit muss abgelehnt werden");
    assert!(
        matches!(
            embed_error,
            photopersons_domain::VisionError::ModelUnavailable(_)
        ),
        "{embed_error}"
    );

    let threads = photopersons_adapter_vision::bounded_session_threads();
    assert!(
        (1..=photopersons_adapter_vision::MAX_SESSION_THREADS).contains(&threads),
        "Threads außerhalb 1..={}: {threads}",
        photopersons_adapter_vision::MAX_SESSION_THREADS
    );
}

// cli-pipeline-correctness AC-6: OnnxDetector berechnet seine Anker einmal beim
// Laden und hält die erwartete Ankerzahl im Speicher vor.
#[test]
fn detector_caches_anchors_on_load() {
    let settings = settings();
    let expected = settings.anchors.count(settings.size, settings.size);
    let detector = OnnxDetector::load(fixture_path(), settings).expect("Modell laden");
    assert_eq!(detector.anchor_count(), expected);
}
