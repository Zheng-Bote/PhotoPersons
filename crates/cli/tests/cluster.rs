//! Integrationstests des Gruppierungsbefehls.
//!
//! Die Kette läuft wirklich: `scan` legt den Bestand an, `detect` findet
//! Gesichter, `embed` berechnet Vektoren, `cluster` gruppiert sie. Das
//! Embedding-Fixture liefert für jedes Gesicht denselben Vektor — die Gesichter
//! landen deshalb in **einer** Gruppe. Geprüft wird damit die Verbindung zum
//! Bestand, nicht die Trennschärfe des Verfahrens; die prüfen die Tests im Kern
//! gegen synthetische Daten.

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

/// Konfiguration mit Detektor- und Embedding-Fixture und wählbarem Verfahren.
fn config_in(dir: &Path, method: &str) -> PathBuf {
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
             confidence = \"logits\"\nchannel_order = \"rgb\"\n\
             strides = [8, 16, 32]\nmin_sizes = [[2.0, 4.0], [4.0, 8.0], [8.0, 16.0]]\n\
             aspect_ratios = [1.0]\nvariance = [0.1, 0.2]\n\n\
             [clustering]\nmethod = \"{method}\"\nthreshold = 0.45\n\
             min_points = 2\nmin_cluster_size = 2\n",
            database.display(),
            fixture("detector-fixture.onnx").display(),
            fixture("embedding-fixture.onnx").display(),
        ),
    )
    .expect("Konfiguration schreiben");
    path
}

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

/// Legt Bestand an und führt `scan`, `detect` und `embed` aus.
fn prepared(method: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    let config = config_in(dir.path(), method);
    write_png(dir.path(), "bilder/eins.png", 0);
    write_png(dir.path(), "bilder/zwei.png", 6);
    let root = dir.path().join("bilder").to_string_lossy().into_owned();
    let config_path = config.to_str().expect("Pfad");

    for step in ["scan", "detect", "embed"] {
        let output = if step == "scan" {
            run(&["--config", config_path, "scan", &root])
        } else {
            run(&["--config", config_path, step])
        };
        assert!(output.status.success(), "{step}: {}", stderr(&output));
    }

    (dir, config)
}

// face-clustering AC-7: Der Lauf speichert Gruppen; ein zweiter Lauf ersetzt
// sie, statt sie zu verdoppeln.
#[test]
fn cluster_run_is_repeatable() {
    let (_dir, config) = prepared("dbscan");
    let config_path = config.to_str().expect("Pfad");

    let first = run(&["--config", config_path, "cluster"]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(counter(&first, "gesichter"), 2);
    assert_eq!(counter(&first, "gruppen"), 1);

    let second = run(&["--config", config_path, "cluster"]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(
        counter(&second, "gruppen"),
        1,
        "ein zweiter Lauf darf keine zweite Gruppe anlegen"
    );
}

// face-clustering AC-8: Die Zusammenfassung nennt Gesichter, Gruppen, größte
// Gruppe und Rauschen — und keine Pfade.
#[test]
fn summary_counts_and_quiet_log() {
    let (_dir, config) = prepared("hdbscan");
    let config_path = config.to_str().expect("Pfad");

    let output = run(&["--config", config_path, "cluster"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(counter(&output, "gesichter"), 2);
    assert_eq!(counter(&output, "gruppen"), 1);
    assert_eq!(counter(&output, "größte"), 2);
    assert_eq!(counter(&output, "rauschen"), 0);

    let log = stderr(&output);
    assert!(!log.contains(".png"), "Pfad im Standardlog: {log}");
}

// face-clustering AC-6: Ein unbekanntes Verfahren wird beim Laden der
// Konfiguration abgelehnt, mit Datei und Feld — kein stiller Rückfall.
#[test]
fn unknown_method_is_rejected() {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    let config = dir.path().join("agglomerativ.toml");
    std::fs::write(&config, "[clustering]\nmethod = \"agglomerative\"\n")
        .expect("Konfiguration schreiben");

    let output = run(&["--config", config.to_str().expect("Pfad"), "cluster"]);
    assert!(
        !output.status.success(),
        "unbekanntes Verfahren muss scheitern"
    );
    let message = stderr(&output);
    assert!(message.contains("method"), "{message}");
    assert!(message.contains("agglomerative"), "{message}");
}

// face-clustering AC-6: Ein Radius außerhalb des Wertebereichs wird abgelehnt.
#[test]
fn invalid_threshold_is_rejected() {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    let config = dir.path().join("schwelle.toml");
    std::fs::write(&config, "[clustering]\nthreshold = 2.5\n").expect("Konfiguration");

    let output = run(&["--config", config.to_str().expect("Pfad"), "cluster"]);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("clustering.threshold"), "{message}");
}

// clustering-fallback AC-3: Die Ausgabe nennt das Verfahren; greift der
// Rückfall, steht der Grund dabei. Zwei Gesichter liegen unter der Vorgabe
// von 200, also läuft DBSCAN.
#[test]
fn output_names_the_effective_method() {
    let (_dir, config) = prepared("hdbscan");
    let config_path = config.to_str().expect("Pfad");

    let output = run(&["--config", config_path, "cluster"]);
    assert!(output.status.success(), "{}", stderr(&output));

    let text = stdout(&output);
    assert!(text.contains("verfahren:"), "{text}");
    assert!(
        text.contains("dbscan"),
        "Rückfall muss sichtbar sein: {text}"
    );
    assert!(
        text.contains("hdbscan"),
        "das angeforderte Verfahren muss genannt sein: {text}"
    );
    assert!(text.contains("gesichter"), "{text}");
}

// clustering-fallback AC-2: Mit hdbscan_min_faces = 0 läuft HDBSCAN auch bei
// zwei Gesichtern; die Ausgabe nennt nur das Verfahren, keinen Rückfall.
#[test]
fn zero_minimum_reports_plain_hdbscan() {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    let config = config_in(dir.path(), "hdbscan");
    let original = std::fs::read_to_string(&config).expect("Konfiguration");
    std::fs::write(&config, format!("{original}hdbscan_min_faces = 0\n")).expect("Konfiguration");

    write_png(dir.path(), "bilder/eins.png", 0);
    write_png(dir.path(), "bilder/zwei.png", 6);
    let root = dir.path().join("bilder").to_string_lossy().into_owned();
    let config_path = config.to_str().expect("Pfad");

    for step in ["scan", "detect", "embed"] {
        let output = if step == "scan" {
            run(&["--config", config_path, "scan", &root])
        } else {
            run(&["--config", config_path, step])
        };
        assert!(output.status.success(), "{step}: {}", stderr(&output));
    }

    let output = run(&["--config", config_path, "cluster"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("verfahren:   hdbscan"), "{text}");
    assert!(
        !text.contains("angefordert"),
        "kein Rückfall erwartet: {text}"
    );
}
