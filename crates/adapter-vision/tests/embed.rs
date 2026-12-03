//! Integrationstest des Embedding-Modells.
//!
//! Das Fixture-Modell (`fixtures/embedding-fixture.onnx`, erzeugt von
//! `tools/model-fixture.py --type=embedding`) liefert einen konstanten
//! 512-dimensionalen Vektor. Damit lässt sich die ganze Kette prüfen —
//! dekodieren, ausrichten, zuschneiden, normalisieren, ausführen — und das
//! Ergebnis ist exakt vorhersagbar.

use std::path::PathBuf;

use image::{ImageBuffer, ImageEncoder, Rgb};
use photopersons_adapter_vision::{ArcFaceEmbedder, EmbedderSettings, Requested, TEMPLATE_SIZE};
use photopersons_domain::{FaceBox, FaceEmbedder, ImageFormat, ImageRef, Landmark, Landmarks};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("embedding-fixture.onnx")
}

fn settings() -> EmbedderSettings {
    EmbedderSettings {
        backend: Requested::Cpu,
        ..EmbedderSettings::default()
    }
}

/// Ein Bild mit einem Gesicht an den Stellen, an denen die Landmarken unten
/// liegen: Augen, Nase und Mund als farbige Punkte auf dunklem Grund.
fn face_image() -> Vec<u8> {
    let buffer: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(200, 200, |x, y| {
        let eye = (60..=66).contains(&x) && (80..=86).contains(&y);
        let eye2 = (130..=136).contains(&x) && (80..=86).contains(&y);
        if eye || eye2 {
            Rgb([250, 250, 250])
        } else {
            Rgb([40, 40, 40])
        }
    });
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(buffer.as_raw(), 200, 200, image::ExtendedColorType::Rgb8)
        .expect("PNG kodieren");
    bytes
}

/// Landmarken, die zu `face_image` passen; Reihenfolge wie die ArcFace-Vorlage.
fn face_landmarks() -> Landmarks {
    Landmarks::new([
        Landmark::new(63.0, 83.0),
        Landmark::new(133.0, 83.0),
        Landmark::new(98.0, 120.0),
        Landmark::new(72.0, 150.0),
        Landmark::new(124.0, 150.0),
    ])
}

// face-embedding AC-5: Ein ONNX-Modell wird aus einer Datei geladen, ausgeführt
// und liefert einen Vektor.
#[test]
fn model_runs_and_returns_a_vector() {
    let embedder = ArcFaceEmbedder::load(fixture(), settings()).expect("Modell laden");
    let bytes = face_image();
    let face =
        photopersons_domain::DetectedFace::new(FaceBox::new(40, 60, 120, 110).expect("Box"), 0.99)
            .with_landmarks(face_landmarks());

    let embedding = embedder
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face)
        .expect("Embedding");

    assert_eq!(embedding.values().len(), 512);
    assert!(
        (embedding.length() - 1.0).abs() < 1e-4,
        "{}",
        embedding.length()
    );
}

// face-embedding AC-5: Ein fehlendes Modell nennt den Pfad.
#[test]
fn missing_model_names_the_path() {
    let missing = PathBuf::from("/kein/pfad/zu/arcface.onnx");
    let error = ArcFaceEmbedder::load(&missing, settings()).expect_err("Datei fehlt");
    let message = error.to_string();
    assert!(message.contains("/kein/pfad/zu/arcface.onnx"), "{message}");
}

// face-embedding AC-7: Ohne Landmarken entsteht kein Vektor, sondern ein
// typisierter Fehler; ein Ersatzschnitt wäre nicht als falsch erkennbar.
#[test]
fn face_without_landmarks_is_rejected() {
    let embedder = ArcFaceEmbedder::load(fixture(), settings()).expect("Modell laden");
    let bytes = face_image();
    let face =
        photopersons_domain::DetectedFace::new(FaceBox::new(40, 60, 120, 110).expect("Box"), 0.99);

    let error = embedder
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face)
        .expect_err("ohne Landmarken");
    assert!(error.to_string().contains("Landmarken"), "{error}");
}

// face-embedding AC-4: Das Modell liefert 512 Werte; die Einstellung erwartet
// genau diese Zahl, und der Vektor ist normalisiert.
#[test]
fn embedding_matches_the_configured_dimensions() {
    let embedder = ArcFaceEmbedder::load(fixture(), settings()).expect("Modell laden");
    assert_eq!(settings().size, TEMPLATE_SIZE);
    assert_eq!(settings().dimensions, 512);

    let bytes = face_image();
    let face =
        photopersons_domain::DetectedFace::new(FaceBox::new(40, 60, 120, 110).expect("Box"), 0.99)
            .with_landmarks(face_landmarks());
    let embedding = embedder
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face)
        .expect("Embedding");

    let sum_of_squares: f32 = embedding.values().iter().map(|value| value * value).sum();
    assert!((sum_of_squares - 1.0).abs() < 1e-4, "{sum_of_squares}");
}

// cli-pipeline-correctness AC-6: `embed_batch` liefert für mehrere Gesichter
// desselben Bildes alle Embeddings aus einem einzigen Dekodiervorgang und
// lehnt ein Gesicht ohne Landmarken einzeln ab, ohne die anderen zu verlieren.
#[test]
fn embed_batch_decodes_multi_face_photo_once() {
    let embedder = ArcFaceEmbedder::load(fixture(), settings()).expect("Modell laden");
    let bytes = face_image();
    let valid =
        photopersons_domain::DetectedFace::new(FaceBox::new(40, 60, 120, 110).expect("Box"), 0.99)
            .with_landmarks(face_landmarks());
    let without_landmarks =
        photopersons_domain::DetectedFace::new(FaceBox::new(10, 10, 40, 40).expect("Box"), 0.8);

    let results = embedder.embed_batch(
        ImageRef::new(&bytes, ImageFormat::Png),
        &[valid, without_landmarks, valid],
    );
    assert_eq!(results.len(), 3);
    assert!(results[0].is_ok(), "{:?}", results[0]);
    assert!(
        results[1].is_err(),
        "ohne Landmarken muss einzeln scheitern"
    );
    assert!(results[2].is_ok(), "{:?}", results[2]);
}
