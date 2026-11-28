//! Integrationstests des Scan-Befehls.
//!
//! Die Tests starten das Binary und prüfen, was ein Benutzer sieht — Ausgabe,
//! Exit-Code, und was nach zwei Läufen im Bestand steht. Dateisystem, SQLite und
//! CLI laufen dabei wirklich; nur so ist belegt, dass die Adapter zusammenpassen.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Instant;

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

/// Schreibt eine Konfiguration, die den Bestand im Testverzeichnis ablegt.
fn config_in(dir: &Path) -> PathBuf {
    let path = dir.join("photopersons.toml");
    let database = dir.join("bestand").join("photopersons.db");
    std::fs::write(
        &path,
        format!("[database]\npath = \"{}\"\n", database.display()),
    )
    .expect("Konfiguration schreiben");
    path
}

fn write_image(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("Verzeichnis");
    }
    std::fs::write(&path, content).expect("Bild schreiben");
    path
}

/// Liest eine Zahl aus der Zusammenfassung, etwa `neu: 3`.
fn counter(output: &Output, label: &str) -> u64 {
    stdout(output)
        .lines()
        .find(|line| line.trim_start().starts_with(label))
        .and_then(|line| line.split(':').nth(1))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or_else(|| panic!("Zähler `{label}` fehlt in:\n{}", stdout(output)))
}

// photo-scan AC-1: Der Scan findet die Pflichtformate rekursiv und unabhängig
// von der Schreibweise der Endung; fremde Dateien bleiben außen vor.
#[test]
fn scan_finds_images_recursively() {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    write_image(dir.path(), "eins.jpg", b"inhalt-eins");
    write_image(dir.path(), "zwei.PNG", b"inhalt-zwei");
    write_image(dir.path(), "unter/tief/drei.JPEG", b"inhalt-drei");
    write_image(dir.path(), "notiz.txt", b"kein bild");
    let config = config_in(dir.path());

    let output = run(&[
        "--config",
        config.to_str().expect("Pfad"),
        "scan",
        dir.path().to_str().expect("Pfad"),
    ]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(counter(&output, "gefunden"), 3);
    assert_eq!(counter(&output, "neu"), 3);
}

// photo-scan AC-2: Ein zweiter Lauf über unveränderte Dateien legt nichts
// doppelt an.
#[test]
fn second_scan_is_idempotent() {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    write_image(dir.path(), "eins.jpg", b"inhalt-eins");
    write_image(dir.path(), "zwei.jpg", b"inhalt-zwei");
    let config = config_in(dir.path());
    let args = [
        "--config",
        config.to_str().expect("Pfad"),
        "scan",
        dir.path().to_str().expect("Pfad"),
    ];

    let first = run(&args);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(counter(&first, "neu"), 2);

    let second = run(&args);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(counter(&second, "neu"), 0);
    assert_eq!(counter(&second, "unverändert"), 2);
}

// photo-scan AC-3: Zwei Dateien mit identischem Inhalt an verschiedenen Pfaden
// ergeben einen Fotoeintrag; der zweite Pfad wird als Duplikat gezählt.
#[test]
fn duplicate_content_is_counted_once() {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    write_image(dir.path(), "original.jpg", b"gleicher inhalt");
    write_image(dir.path(), "sicherung/kopie.jpg", b"gleicher inhalt");
    write_image(dir.path(), "anders.jpg", b"anderer inhalt");
    let config = config_in(dir.path());

    let output = run(&[
        "--config",
        config.to_str().expect("Pfad"),
        "scan",
        dir.path().to_str().expect("Pfad"),
    ]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(counter(&output, "gefunden"), 3);
    assert_eq!(counter(&output, "neu"), 2);
    assert_eq!(counter(&output, "duplikate"), 1);
}

// photo-scan AC-4: Eine geänderte Datei wird beim nächsten Lauf als geändert
// erkannt.
#[test]
fn changed_file_is_reported() {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    let photo = write_image(dir.path(), "eins.jpg", b"erste fassung");
    let config = config_in(dir.path());
    let args = [
        "--config",
        config.to_str().expect("Pfad"),
        "scan",
        dir.path().to_str().expect("Pfad"),
    ];

    let first = run(&args);
    assert!(first.status.success(), "{}", stderr(&first));

    std::fs::write(&photo, b"zweite fassung mit anderer laenge").expect("ändern");

    let second = run(&args);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(counter(&second, "geändert"), 1);
    assert_eq!(counter(&second, "unverändert"), 0);
}

// photo-scan AC-5: Nach einem Abbruch ergänzt der nächste Lauf nur, was fehlt,
// und erzeugt keine Doppelungen.
#[test]
fn resumed_scan_adds_only_missing_files() {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    write_image(dir.path(), "eins.jpg", b"inhalt-eins");
    let config = config_in(dir.path());
    let args = [
        "--config",
        config.to_str().expect("Pfad"),
        "scan",
        dir.path().to_str().expect("Pfad"),
    ];

    // Erster Lauf sieht nur eine Datei — wie ein Lauf, der abgebrochen wurde.
    let first = run(&args);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(counter(&first, "neu"), 1);

    write_image(dir.path(), "zwei.jpg", b"inhalt-zwei");
    write_image(dir.path(), "drei.jpg", b"inhalt-drei");

    let second = run(&args);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(counter(&second, "neu"), 2);
    assert_eq!(counter(&second, "unverändert"), 1);
    assert_eq!(counter(&second, "duplikate"), 0);
}

// photo-scan AC-6: Der Bestand liegt in SQLite und übersteht einen Neustart.
// Jeder Aufruf ist ein eigener Prozess, also ist das Überleben des Bestands
// genau das, was hier gemessen wird.
#[test]
fn bestand_survives_process_restart() {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    write_image(dir.path(), "eins.jpg", b"inhalt-eins");
    let config = config_in(dir.path());
    let args = [
        "--config",
        config.to_str().expect("Pfad"),
        "scan",
        dir.path().to_str().expect("Pfad"),
    ];

    let first = run(&args);
    assert!(first.status.success(), "{}", stderr(&first));

    let database = dir.path().join("bestand").join("photopersons.db");
    assert!(database.exists(), "Datenbank wurde nicht angelegt");

    let second = run(&args);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(counter(&second, "unverändert"), 1);
    assert_eq!(counter(&second, "neu"), 0);
}

// photo-scan AC-7: Das Standard-Log nennt Zahlen, keine Pfade; mit
// `--verbose` erscheinen die Pfade.
#[test]
fn paths_appear_only_in_verbose_log() {
    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    let photo = write_image(dir.path(), "Alice-Mustermann.jpg", b"inhalt");
    let config = config_in(dir.path());
    let path = dir.path().to_str().expect("Pfad");
    let config_path = config.to_str().expect("Pfad");

    let quiet = run(&["--config", config_path, "scan", path]);
    assert!(quiet.status.success(), "{}", stderr(&quiet));
    let quiet_log = stderr(&quiet);
    assert!(!quiet_log.contains("Alice"), "{quiet_log}");

    let verbose = run(&["--verbose", "--config", config_path, "scan", path]);
    assert!(verbose.status.success(), "{}", stderr(&verbose));
    let verbose_log = stderr(&verbose);
    assert!(
        verbose_log.contains(photo.to_str().expect("Pfad")),
        "{verbose_log}"
    );
}

// photo-scan AC-8: Durchsatz über 5.000 Dateien. Der Test ist als Benchmark
// markiert und läuft nicht im Standardlauf mit:
//
//     cargo test --release -p photopersons-cli --test scan -- --ignored bench_scan
//
// Gemessen wird der reine Scan; die erzeugten Dateien sind klein, damit der
// Test nicht vom Aufbau des Bestands dominiert wird.
#[test]
#[ignore = "Benchmark: mit --ignored ausführen"]
fn bench_scan() {
    const FILES: usize = 5_000;
    const BUDGET_SECONDS: u32 = 120;

    let dir = tempfile::tempdir().expect("Tempverzeichnis");
    let images = dir.path().join("bilder");
    std::fs::create_dir_all(&images).expect("Verzeichnis");

    for index in 0..FILES {
        let folder = images.join(format!("ordner-{}", index % 50));
        std::fs::create_dir_all(&folder).expect("Verzeichnis");
        let content = format!("bild-nummer-{index:06}");
        std::fs::write(folder.join(format!("foto-{index:06}.jpg")), content).expect("schreiben");
    }

    let config = config_in(dir.path());
    let started = Instant::now();
    let output = run(&[
        "--config",
        config.to_str().expect("Pfad"),
        "scan",
        images.to_str().expect("Pfad"),
    ]);
    let elapsed = started.elapsed();

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        counter(&output, "gefunden"),
        u64::try_from(FILES).expect("Anzahl")
    );

    let seconds = elapsed.as_secs_f64();
    let count = u32::try_from(FILES).expect("Anzahl passt in u32");
    let per_second = f64::from(count) / seconds;
    println!(
        "{FILES} Dateien in {seconds:.2} s — {per_second:.0} Dateien/s (Budget {BUDGET_SECONDS} s)"
    );

    assert!(
        seconds < f64::from(BUDGET_SECONDS),
        "Scan über {FILES} Dateien dauerte {seconds:.1} s, Budget {BUDGET_SECONDS} s"
    );
}
