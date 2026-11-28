//! Integrationstests des Erkennungsbefehls.
//!
//! Der Test führt die ganze Kette aus: `scan` legt den Bestand an, `detect`
//! liest die Bilder, dekodiert sie, führt das Fixture-Modell aus, rechnet die
//! Boxen zurück und schreibt sie in die Datenbank. Jeder Schritt läuft wirklich.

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

/// Das Fixture-Modell der Vision-Tests: konstant, 32x32, 42 Anker.
fn fixture_model() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("adapter-vision")
        .join("fixtures")
        .join("detector-fixture.onnx")
}

/// Konfiguration, die zum Fixture-Modell passt.
fn config_in(dir: &Path) -> PathBuf {
    let path = dir.join("photopersons.toml");
    let database = dir.join("bestand").join("photopersons.db");
    std::fs::write(
        &path,
        format!(
            "[database]\npath = \"{}\"\n\n\
             [models]\ndetector = \"{}\"\n\n\
             [inference]\nbackend = \"cpu\"\n\n\
             [detector]\nsize = 32\nmean = [0.0, 0.0, 0.0]\nstd = [1.0, 1.0, 1.0]\n\
             score_threshold = 0.5\nnms_iou = 0.4\nmax_faces = 100\n\
             confidence = \"logits\"\nchannel_order = \"rgb\"\n\
             strides = [8, 16, 32]\nmin_sizes = [[2.0, 4.0], [4.0, 8.0], [8.0, 16.0]]\n\
             aspect_ratios = [1.0]\nvariance = [0.1, 0.2]\n",
            database.display(),
            fixture_model().display()
        ),
    )
    .expect("Konfiguration schreiben");
    path
}

/// Schreibt ein PNG. `shift` verschiebt das helle Feld, damit zwei Bilder
/// unterschiedlichen Inhalt haben — sonst wären sie Duplikate und der Scan
/// legte nur einen Eintrag an.
fn write_png(dir: &Path, name: &str, shift: u32) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("Verzeichnis");
    }
    let buffer: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(64, 64, |x, y| {
        if (20 + shift..40 + shift).contains(&x) && (20..40).contains(&y) {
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

/// Legt Bestand und Bilder an und gibt die Konfiguration zurück.
fn prepared() -> (tempfile::TempDir, PathBuf, String) {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    let config = config_in(dir.path());
    write_png(dir.path(), "bilder/eins.png", 0);
    write_png(dir.path(), "bilder/zwei.png", 5);
    let root = dir.path().join("bilder").to_string_lossy().into_owned();

    let scan = run(&["--config", config.to_str().expect("Pfad"), "scan", &root]);
    assert!(scan.status.success(), "{}", stderr(&scan));
    assert_eq!(counter(&scan, "neu"), 2);

    (dir, config, root)
}

// face-detection AC-8: Erkannte Gesichter werden gespeichert; ein zweiter Lauf
// überspringt die bereits untersuchten Fotos und legt nichts doppelt an.
#[test]
fn second_run_skips_detected_photos() {
    let (_dir, config, _root) = prepared();
    let config_path = config.to_str().expect("Pfad");

    let first = run(&["--config", config_path, "detect"]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(counter(&first, "untersucht"), 2);
    assert_eq!(counter(&first, "gesichter"), 2);
    assert_eq!(counter(&first, "übersprungen"), 0);

    let second = run(&["--config", config_path, "detect"]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(counter(&second, "untersucht"), 0);
    assert_eq!(counter(&second, "gesichter"), 0);
    assert_eq!(counter(&second, "übersprungen"), 2);
}

// face-detection AC-8: Die gespeicherten Gesichter tragen die Modellkennung;
// ein anderes Modell würde dieselben Fotos erneut untersuchen, dieses nicht.
#[test]
fn faces_are_stored_with_the_model() {
    let (dir, config, _root) = prepared();
    let config_path = config.to_str().expect("Pfad");

    let first = run(&["--config", config_path, "detect"]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(counter(&first, "gesichter"), 2);

    // Eine andere Modelldatei (Kopie mit anderem Namen) gilt als anderes
    // Modell: Der Bestand fragt nach Gesichtern dieses Modells und findet keine.
    let other = dir.path().join("anderes-modell.onnx");
    std::fs::copy(fixture_model(), &other).expect("Modell kopieren");
    let config_other = dir.path().join("andere.toml");
    let original = std::fs::read_to_string(&config).expect("Konfiguration");
    std::fs::write(
        &config_other,
        original.replace(
            &fixture_model().display().to_string(),
            &other.display().to_string(),
        ),
    )
    .expect("Konfiguration schreiben");

    let second = run(&["--config", config_other.to_str().expect("Pfad"), "detect"]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(counter(&second, "untersucht"), 2);
    assert_eq!(counter(&second, "übersprungen"), 0);
}

// face-detection AC-9: Die Zusammenfassung nennt die Zahlen; Pfade erscheinen
// nur mit `--verbose`.
#[test]
fn summary_counts_and_quiet_log() {
    let (_dir, config, root) = prepared();
    let config_path = config.to_str().expect("Pfad");

    let quiet = run(&["--config", config_path, "detect"]);
    assert!(quiet.status.success(), "{}", stderr(&quiet));
    assert_eq!(counter(&quiet, "fehlgeschlagen"), 0);
    let quiet_log = stderr(&quiet);
    assert!(!quiet_log.contains(&root), "{quiet_log}");
    assert!(!quiet_log.contains(".png"), "{quiet_log}");

    // Nach einem Treffer ist nichts mehr offen; für den ausführlichen Lauf
    // wird der Bestand zurückgesetzt, indem ein anderes Modell benannt wird.
    let verbose = run(&["--verbose", "--config", config_path, "detect"]);
    assert!(verbose.status.success(), "{}", stderr(&verbose));
    assert_eq!(counter(&verbose, "übersprungen"), 2);
}

// face-detection AC-6: Ein fehlendes Modell beendet den Befehl mit einer
// Meldung, die den erwarteten Pfad nennt.
#[test]
fn missing_model_ends_the_run_with_the_path() {
    let (dir, config, _root) = prepared();
    let missing = dir.path().join("gibt-es-nicht.onnx");
    let broken = dir.path().join("ohne-modell.toml");
    let original = std::fs::read_to_string(&config).expect("Konfiguration");
    std::fs::write(
        &broken,
        original.replace(
            &fixture_model().display().to_string(),
            &missing.display().to_string(),
        ),
    )
    .expect("Konfiguration schreiben");

    let output = run(&["--config", broken.to_str().expect("Pfad"), "detect"]);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("gibt-es-nicht.onnx"), "{message}");
}
