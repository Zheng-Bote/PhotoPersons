//! Tests des Gruppierungs-Plugins gegen eine echte Komponente.
//!
//! Wie bei `host.rs` sind die Fixtures gebaute Gäste, kein Ersatz: Der Host wird
//! gegen dasselbe Wasmtime und dieselben Grenzen geprüft, die im Betrieb laufen.
//! Der Quelltext der Fixture liegt unter `plugins/cluster-demo/`.

use std::path::{Path, PathBuf};

use photopersons_adapter_plugin::WasmClusterer;
use photopersons_domain::{
    ClusterSettings, Clusterer, ClusteringRequest, EMBEDDING_DIMENSIONS, Embedding, FaceId, Method,
    ModelName,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

fn model() -> ModelName {
    ModelName::new("test.onnx").expect("Modellname")
}

/// Ein Vektor auf dem Einheitskreis: `[cos φ, sin φ, 0, …]`.
///
/// Nullen ändern das Skalarprodukt nicht; der Test bleibt lesbar, ohne 512
/// Werte zu schreiben.
fn at(angle: f32) -> Embedding {
    let mut values = vec![0.0_f32; EMBEDDING_DIMENSIONS];
    values[0] = angle.cos();
    values[1] = angle.sin();
    Embedding::normalized(values, model()).expect("Vektor")
}

fn settings() -> ClusterSettings {
    ClusterSettings {
        min_points: 1,
        min_cluster_size: 1,
    }
}

/// Vier Gesichter, zwei Paare: (1, 2) liegen dicht beieinander, (3, 4) auch,
/// die Paare weit auseinander.
fn points() -> Vec<(FaceId, Embedding)> {
    vec![
        (FaceId::new(1), at(0.0)),
        (FaceId::new(2), at(0.2)),
        (FaceId::new(3), at(1.3)),
        (FaceId::new(4), at(1.4)),
    ]
}

// clustering-plugin AC-2: Verfahren, Einstellungen und alle Vektoren kommen beim
// Plugin an; die Antwort wird über die Gesichtskennungen zurückgeführt.
#[test]
fn groups_reach_the_host() {
    let clusterer = WasmClusterer::load(fixture("cluster-demo.wasm")).expect("geladen");
    let points = points();

    let labels = clusterer
        .cluster(ClusteringRequest {
            method: Method::Dbscan,
            threshold: 0.3,
            settings: settings(),
            points: &points,
        })
        .expect("gruppiert");

    assert_eq!(labels.group_count(), 2, "zwei Paare erwartet");
    assert_eq!(
        labels.group_of(0),
        labels.group_of(1),
        "1 und 2 gehören zusammen"
    );
    assert_eq!(
        labels.group_of(2),
        labels.group_of(3),
        "3 und 4 gehören zusammen"
    );
    assert_ne!(
        labels.group_of(0),
        labels.group_of(2),
        "die Paare sind getrennt"
    );
    assert_eq!(labels.noise_count(), 0);
}

// clustering-plugin AC-2: Der Name des Verfahrens kommt aus der Datei und landet
// mit den Gruppen im Bestand — so bleibt nachvollziehbar, womit sie entstanden.
#[test]
fn method_name_comes_from_the_file() {
    let clusterer = WasmClusterer::load(fixture("cluster-demo.wasm")).expect("geladen");
    assert_eq!(clusterer.method_name(), "cluster-demo");
}

// clustering-plugin AC-4: Ein Bestand, der die Speichergrenze überschreitet,
// wird vor dem Aufruf abgelehnt; die Meldung nennt Bestand, Bedarf und Grenze.
// Ohne diese Prüfung käme ein Abbruch mitten im Gast, dessen Ursache man am
// Fehlertext raten müsste.
#[test]
fn too_large_store_is_refused_before_the_call() {
    let clusterer =
        WasmClusterer::with_limits(fixture("cluster-demo.wasm"), 100_000_000, 1).expect("geladen");

    // 1000 Gesichter zu je 512 Vektoren sind gut 2 MB — mehr als das eine
    // Megabyte, das hier erlaubt ist.
    let points: Vec<(FaceId, Embedding)> = (0..1000)
        .map(|index| (FaceId::new(index), at(0.0)))
        .collect();

    let error = clusterer
        .cluster(ClusteringRequest {
            method: Method::Dbscan,
            threshold: 0.3,
            settings: settings(),
            points: &points,
        })
        .expect_err("zu großer Bestand");

    let message = error.to_string();
    assert!(message.contains("1000"), "Bestand fehlt: {message}");
    assert!(message.contains("memory_mb"), "Hinweis fehlt: {message}");
}

// Die Kategorien sind getrennt: Ein Ausgabe-Plugin ist kein Gruppierungs-Plugin,
// auch wenn beide dieselbe Laufzeit benutzen. Der Host soll das beim Laden
// sagen, nicht beim ersten Aufruf.
#[test]
fn foreign_category_is_rejected_at_load() {
    let error = WasmClusterer::load(fixture("export-csv.wasm")).expect_err("fremde Kategorie");
    let message = error.to_string();
    assert!(message.contains("clusterer"), "{message}");
}
