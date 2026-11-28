//! Integrationstests des Embedding-Befehls.
//!
//! Die ganze Kette läuft wirklich: `scan` legt den Bestand an, `detect` findet
//! Gesichter samt Landmarken, `embed` richtet aus, schneidet zu und speichert
//! den Vektor. Detektor und Embedder sind Fixture-Modelle ohne Gewichte; geprüft
//! wird die Verbindung, nicht die Erkennungsleistung.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use image::{ImageBuffer, ImageEncoder, Rgb};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_photopersons"))
        .args(args)
        .env_remove("RUST_LOG")
        .output()
        .expect("photopersons ausführbar")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn counter(output: &Output, label: &str) -> u64 {
    stdout(output)
        .lines()
        .find(|line| line.trim_start().starts_with(label))
        .and_then(|line| line.split(':').nth(1))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or_else(|| panic!("Zähler `{label}` fehlt in:\n{}", stdout(output)))
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("adapter-vision")
        .join("fixtures")
        .join(name)
}

/// Konfiguration mit Detektor-Fixture und Embedding-Fixture.
///
/// `detector` ist der Dateiname des Detektor-Fixtures; die Anker passen zu
/// beiden Varianten (32×32, 42 Anker).
fn config_in(dir: &Path, detector: &str) -> PathBuf {
    let path = dir.join("photopersons.toml");
    let database = dir.join("bestand").join("photopersons.db");
    std::fs::write(
        &path,
        format!(
            "[database]\npath = \"{}\"\n\n\
             [models]\ndetector = \"{}\"\nembedding = \"{}\"\n\n\
             [inference]\nbackend = \"cpu\"\n\n\
             [detector]\nsize = 32\nmean = [0.0, 0.0, 0.0]\nstd = [1.0, 1.0, 1.0]\n\
             score_threshold = 0.5\nnms_iou = 0.4\nmax_faces = 100\n\
             confidence = \"{confidence}\"\nchannel_order = \"rgb\"\n\
             strides = [8, 16, 32]\nmin_sizes = [[2.0, 4.0], [4.0, 8.0], [8.0, 16.0]]\n\
             aspect_ratios = [1.0]\nvariance = [0.1, 0.2]\n",
            database.display(),
            fixture(detector).display(),
            fixture("embedding-fixture.onnx").display(),
            confidence = if detector.contains("softmax") {
                "softmax"
            } else {
                "logits"
            },
        ),
    )
    .expect("Konfiguration schreiben");
    path
}

/// Schreibt ein PNG mit einem hellen Feld an verschobener Stelle, damit sich
/// zwei Bilder im Inhalt unterscheiden.
fn write_png(dir: &Path, name: &str, shift: u32) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("Verzeichnis");
    }
    let buffer: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(64, 64, |x, y| {
        if (8 + shift..28 + shift).contains(&x) && (8..28).contains(&y) {
            Rgb([240, 200, 190])
        } else {
            Rgb([20, 24, 28])
        }
    });
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(buffer.as_raw(), 64, 64, image::ExtendedColorType::Rgb8)
        .expect("PNG kodieren");
    std::fs::write(&path, bytes).expect("Bild schreiben");
    path
}

/// Legt Bestand und Bilder an, führt `scan` und `detect` aus.
fn prepared(detector: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    let config = config_in(dir.path(), detector);
    write_png(dir.path(), "bilder/eins.png", 0);
    write_png(dir.path(), "bilder/zwei.png", 6);
    let root = dir.path().join("bilder").to_string_lossy().into_owned();
    let config_path = config.to_str().expect("Pfad");

    let scan = run(&["--config", config_path, "scan", &root]);
    assert!(scan.status.success(), "{}", stderr(&scan));

    let detect = run(&["--config", config_path, "detect"]);
    assert!(detect.status.success(), "{}", stderr(&detect));
    assert_eq!(counter(&detect, "gesichter"), 2);

    (dir, config)
}

// face-embedding AC-6: Ein zweiter Lauf berechnet nichts erneut.
#[test]
fn second_run_skips_computed_faces() {
    let (_dir, config) = prepared("detector-fixture.onnx");
    let config_path = config.to_str().expect("Pfad");

    let first = run(&["--config", config_path, "embed"]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(counter(&first, "berechnet"), 2);
    assert_eq!(counter(&first, "übersprungen"), 0);
    assert_eq!(counter(&first, "ohne landmarken"), 0);

    let second = run(&["--config", config_path, "embed"]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(counter(&second, "berechnet"), 0);
    assert_eq!(counter(&second, "übersprungen"), 2);
}

// face-embedding AC-7: Ein Detektor ohne Landmarken führt nicht zu falschen
// Vektoren, sondern zu Gesichtern ohne Vektor — gezählt, nicht verschwiegen.
#[test]
fn faces_without_landmarks_are_counted_not_embedded() {
    let (_dir, config) = prepared("detector-fixture-softmax.onnx");
    let config_path = config.to_str().expect("Pfad");

    let output = run(&["--config", config_path, "embed"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(counter(&output, "berechnet"), 0);
    assert_eq!(counter(&output, "ohne landmarken"), 2);
    assert_eq!(counter(&output, "fehlgeschlagen"), 0);
}

// face-embedding AC-8: Die Zusammenfassung nennt alle vier Zahlen; Pfade
// erscheinen nur mit `--verbose`.
#[test]
fn summary_is_printed_and_quiet() {
    let (_dir, config) = prepared("detector-fixture.onnx");
    let config_path = config.to_str().expect("Pfad");

    let quiet = run(&["--config", config_path, "embed"]);
    assert!(quiet.status.success(), "{}", stderr(&quiet));
    let log = stderr(&quiet);
    assert!(!log.contains(".png"), "Pfad im Standardlog: {log}");
    assert_eq!(counter(&quiet, "fehlgeschlagen"), 0);
}

// face-embedding AC-5: Fehlt das Embedding-Modell, endet der Befehl mit einer
// Meldung, die den Pfad nennt.
#[test]
fn missing_embedding_model_names_the_path() {
    let (dir, config) = prepared("detector-fixture.onnx");
    let broken = dir.path().join("ohne-embedding.toml");
    let original = std::fs::read_to_string(&config).expect("Konfiguration");
    std::fs::write(
        &broken,
        original.replace(
            &fixture("embedding-fixture.onnx").display().to_string(),
            "/kein/pfad/arcface.onnx",
        ),
    )
    .expect("Konfiguration schreiben");

    let output = run(&["--config", broken.to_str().expect("Pfad"), "embed"]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("/kein/pfad/arcface.onnx"),
        "{}",
        stderr(&output)
    );
}
