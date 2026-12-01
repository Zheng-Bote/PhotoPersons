//! Prüft das Gerüst, nicht die Uhr.
//!
//! Keine Zusicherung über Millisekunden: Eine Obergrenze wäre auf fremder
//! Hardware rot und auf dieser grün, ohne etwas über den Code zu sagen. Geprüft
//! wird, dass die Stufen laufen, ihre Einheiten zählen und die Ausgabe die
//! Felder trägt, die sie verspricht (`docs/design/bench.md`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use photopersons_bench::corpus;
use photopersons_bench::{
    BenchRequest, Environment, Report, Stage, StageReport, cluster_vectors, median, run, synthetic,
};
use photopersons_infrastructure::config::Config;
use tempfile::TempDir;

/// Ein gültiges 1×1-PNG, rot.
///
/// Erzeugt und nicht geladen: `Examples/` ist **nicht** versioniert (Fotos von
/// Personen, `constitution.md` Security 8). Ein Test, der ohne den lokalen
/// Bestand nicht läuft, prüft in CI nichts — er überspringt sich selbst, und
/// genau das ist die Art grüner Test, die nichts fängt.
const PIXEL_RED: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x38, 0x21, 0x27, 0x07,
    0x00, 0x02, 0xb6, 0x01, 0x05, 0x0a, 0x5b, 0xa6, 0x06, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

/// Ein gültiges 1×1-PNG, blau — ein zweites, anderes Bild.
const PIXEL_BLUE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x90, 0x93, 0x3b, 0x01,
    0x00, 0x01, 0x62, 0x01, 0x05, 0x2f, 0xe6, 0x70, 0x8d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

/// Legt einen Korpus aus den übergebenen Dateinamen an.
fn small_corpus(names: &[&str]) -> (TempDir, PathBuf) {
    let directory = TempDir::new().expect("Temporärverzeichnis");
    let root = directory.path().to_path_buf();
    for (index, name) in names.iter().enumerate() {
        let bytes = if index % 2 == 0 {
            PIXEL_RED
        } else {
            PIXEL_BLUE
        };
        std::fs::write(root.join(name), bytes).expect("Bild schreiben");
    }
    (directory, root)
}

/// Eine Konfiguration, deren Modelle es nicht gibt.
fn without_models() -> Config {
    let mut config = Config::default();
    config.models.detector = String::from("/gibt/es/nicht/retinaface.onnx");
    config.models.embedding = String::from("/gibt/es/nicht/arcface.onnx");
    config
}

// bench AC-1: Der Lauf führt die Stufen scan, decode, detect, embed und cluster
// in dieser Reihenfolge aus und nennt je Stufe eine Zeile mit Anzahl und Dauer.
#[test]
fn stages_run_in_pipeline_order() {
    let (_directory, root) = small_corpus(&["b.png", "a.png"]);
    let request = BenchRequest {
        corpus: root,
        repeats: 1,
        cluster_faces: 60,
        stages: Vec::new(),
    };

    let report = run(&request, &without_models()).expect("Lauf");

    let order: Vec<&str> = report
        .stages
        .iter()
        .map(|stage| stage.stage.as_str())
        .collect();
    assert_eq!(
        order,
        ["scan", "decode", "detect", "embed", "cluster"],
        "Die Stufen laufen in der Reihenfolge der Pipeline"
    );

    for stage in &report.stages {
        match (&stage.skipped, stage.median_ms) {
            // Gerechnet: Es gibt Einheiten und eine Dauer.
            (None, Some(_)) => assert!(
                stage.items > 0,
                "{:?} hat gemessen, aber keine Einheit gezählt",
                stage.stage
            ),
            // Übersprungen: Es gibt einen Grund und keine erfundene Zahl.
            (Some(reason), None) => assert!(
                !reason.is_empty(),
                "{:?} ist ohne Grund übersprungen",
                stage.stage
            ),
            other => panic!("{:?} hat weder Dauer noch Grund: {other:?}", stage.stage),
        }
    }

    // Ohne Modelle laufen die drei Stufen, die keines brauchen.
    for stage in [Stage::Scan, Stage::Decode, Stage::Cluster] {
        let report = report
            .stages
            .iter()
            .find(|entry| entry.stage == stage)
            .expect("Stufe im Bericht");
        assert!(report.ran(), "{stage:?} sollte ohne Modell laufen");
    }
}

// bench AC-2: Fehlt eine Modelldatei, wird die betroffene Stufe mit genanntem
// Grund und Pfad übersprungen; der Lauf endet erfolgreich, und die übrigen
// Stufen laufen weiter.
#[test]
fn missing_model_skips_the_stage_and_names_the_path() {
    let (_directory, root) = small_corpus(&["a.png", "b.png"]);
    let config = without_models();
    let request = BenchRequest {
        corpus: root,
        repeats: 1,
        cluster_faces: 60,
        stages: Vec::new(),
    };

    let report = run(&request, &config).expect("Ein fehlendes Modell ist kein Fehlaufruf");

    let detect = report
        .stages
        .iter()
        .find(|s| s.stage == Stage::Detect)
        .expect("detect");
    let reason = detect
        .skipped
        .as_deref()
        .expect("detect muss übersprungen sein");
    assert!(
        reason.contains(&config.models.detector),
        "Der Grund muss den Pfad nennen, war: {reason}"
    );

    let embed = report
        .stages
        .iter()
        .find(|s| s.stage == Stage::Embed)
        .expect("embed");
    assert!(
        embed.skipped.is_some(),
        "embed ohne Gesichter muss übersprungen sein"
    );

    // Die übrigen Stufen laufen weiter — der Lauf bricht nicht ab.
    for stage in [Stage::Scan, Stage::Decode, Stage::Cluster] {
        let entry = report
            .stages
            .iter()
            .find(|s| s.stage == stage)
            .expect("Stufe");
        assert!(entry.ran(), "{stage:?} muss trotz fehlendem Modell laufen");
    }
}

// bench AC-3: Der Eingabesatz wird deterministisch (sortiert) aus dem
// Verzeichnis gelesen, und ein Lauf verändert keine Datei darin.
#[test]
fn corpus_is_sorted_and_untouched() {
    // Absichtlich in umgekehrter Reihenfolge angelegt: Die Sortierung darf nicht
    // von der Reihenfolge des Dateisystems abhängen.
    let (_directory, root) = small_corpus(&["z.png", "a.png"]);

    let first = corpus::list(&root).expect("Korpus");
    let second = corpus::list(&root).expect("Korpus, zweiter Lauf");
    let names: Vec<&str> = first.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(
        names,
        ["a.png", "z.png"],
        "Der Korpus ist nach Dateinamen sortiert"
    );
    assert_eq!(first, second, "Zwei Aufrufe sehen denselben Korpus");

    let before = snapshot(&root);
    let request = BenchRequest {
        corpus: root.clone(),
        repeats: 1,
        cluster_faces: 60,
        stages: Vec::new(),
    };
    run(&request, &without_models()).expect("Lauf");
    let after = snapshot(&root);

    assert_eq!(before, after, "Der Lauf darf keine Datei im Korpus ändern");
}

/// Größe und Änderungszeit jeder Datei — billig, aber es fängt jeden Schreibgriff.
fn snapshot(root: &Path) -> BTreeSet<(String, u64, u64)> {
    std::fs::read_dir(root)
        .expect("Korpus lesbar")
        .filter_map(Result::ok)
        .map(|entry| {
            let metadata = entry.metadata().expect("Metadaten");
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |elapsed| {
                    u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
                });
            (
                entry.file_name().to_string_lossy().into_owned(),
                metadata.len(),
                modified,
            )
        })
        .collect()
}

// bench AC-4: --json liefert je Stufe die Felder stage, items, failed, repeats,
// median_ms und per_item_ms, bei einer übersprungenen Stufe zusätzlich skipped;
// die Feldmenge ist für jeden Lauf dieselbe.
#[test]
fn json_field_set_is_stable() {
    let measured = StageReport::measured(Stage::Scan, 10, 1, 3, &[1.0, 2.0, 3.0]);
    let skipped = StageReport::skipped(Stage::Detect, "Modelldatei fehlt: /x.onnx");
    let report = Report {
        environment: environment(),
        stages: vec![measured, skipped],
    };

    let parsed: serde_json::Value = serde_json::from_str(&report.to_json()).expect("JSON");
    let stages = parsed["stages"].as_array().expect("stages ist eine Liste");
    assert_eq!(stages.len(), 2);

    let expected: BTreeSet<&str> = [
        "stage",
        "items",
        "failed",
        "repeats",
        "median_ms",
        "per_item_ms",
        "best_ms",
    ]
    .into_iter()
    .collect();

    for entry in stages {
        let object = entry.as_object().expect("Objekt je Stufe");
        let keys: BTreeSet<&str> = object.keys().map(String::as_str).collect();
        let extra: BTreeSet<&str> = keys.difference(&expected).copied().collect();
        assert!(
            extra.is_subset(&BTreeSet::from(["skipped"])),
            "Unerwartete Felder: {extra:?}"
        );
        assert!(
            expected.is_subset(&keys),
            "Fehlende Felder in {keys:?}: es fehlt ein Feld der festen Menge"
        );
    }

    // Die übersprungene Stufe nennt den Grund, die gemessene nicht.
    assert_eq!(stages[0].get("skipped"), None);
    assert_eq!(
        stages[1]["skipped"].as_str(),
        Some("Modelldatei fehlt: /x.onnx")
    );
}

// bench AC-5: Die Stufe cluster läuft ohne Modelle und ohne Bestand und liefert
// bei gleicher Eingabe dieselben Gruppen.
#[test]
fn cluster_is_reproducible_without_models() {
    let first = synthetic::vectors(300);
    let second = synthetic::vectors(300);
    assert_eq!(
        first, second,
        "Derselbe Startwert ergibt dieselben Vektoren"
    );

    let config = without_models();
    let left = cluster_vectors(&first, &config).expect("erste Gruppierung");
    let right = cluster_vectors(&second, &config).expect("zweite Gruppierung");
    assert_eq!(left, right, "Derselbe Eingang ergibt dieselben Gruppen");

    // Und die Gruppierung läuft wirklich: 300 Vektoren aus 50 Personen dürfen
    // nicht alle Rauschen sein.
    let clustered = left
        .assignments()
        .iter()
        .filter(|group| group.is_some())
        .count();
    assert!(
        clustered > 0,
        "Die synthetischen Vektoren ergeben keine einzige Gruppe"
    );
}

// bench AC-6: Der Kopf der Ausgabe nennt Version, Plattform, Backend und die
// Zahl der Wiederholungen.
#[test]
fn environment_header_names_version_platform_backend_repeats() {
    let report = Report {
        environment: environment(),
        stages: Vec::new(),
    };
    let table = report.to_table();

    assert!(table.contains(env!("CARGO_PKG_VERSION")), "Version fehlt");
    assert!(table.contains("plattform"), "Plattform fehlt");
    assert!(table.contains("test-backend"), "Backend fehlt");
    assert!(
        table.contains("wiederholungen 7"),
        "Wiederholungszahl fehlt"
    );
}

fn environment() -> Environment {
    Environment {
        version: env!("CARGO_PKG_VERSION"),
        platform: "test os test arch".to_owned(),
        cores: 1,
        backend: "auto → test-backend".to_owned(),
        repeats: 7,
        corpus: "Examples".to_owned(),
        files: 0,
        models: "keine".to_owned(),
        model_load_ms: None,
    }
}

// bench AC-7: Der berichtete Wert je Stufe ist der Median der Wiederholungen;
// ein einzelner Ausreißer verändert ihn nicht.
#[test]
fn median_ignores_a_single_outlier() {
    assert_eq!(
        median(&[10.0, 1.0, 1_000.0]),
        Some(10.0),
        "Median aus drei Werten"
    );
    assert_eq!(
        median(&[4.0, 1.0, 3.0, 2.0]),
        Some(2.5),
        "Mittel der mittleren zwei"
    );
    assert_eq!(median(&[]), None, "Ohne Werte kein Median");

    // Über die Stufe: Ein Ausreißer unter drei Wiederholungen ändert den
    // berichteten Wert nicht, der beste Lauf bleibt der schnellste.
    let report = StageReport::measured(Stage::Scan, 2, 0, 3, &[10.0, 1.0, 1_000.0]);
    assert_eq!(report.median_ms, Some(10.0));
    assert_eq!(report.best_ms, Some(1.0));
    assert_eq!(report.per_item_ms, Some(5.0));
}
