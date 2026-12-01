//! Prüft, welches Embedding-Verfahren das CLI wählt.
//!
//! Beide Zweige werden ohne Modell geprüft: Der eingebaute Weg scheitert an der
//! fehlenden Datei und nennt sie — das ist der Beweis, dass er genommen wurde.
//! Ein Test, der ein echtes Modell bräuchte, liefe in CI nicht.

use std::path::{Path, PathBuf};

use photopersons_cli::select_embedder;
use photopersons_infrastructure::Config;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../adapter-plugin/fixtures")
        .join(name)
}

// embedding-plugin AC-1: Ist [plugins] embedding gesetzt, bezieht embed seine
// Vektoren von der Komponente; ist es leer, vom eingebauten Verfahren.
#[test]
fn plugin_is_chosen_when_configured_and_builtin_otherwise() {
    // Leer: Der eingebaute Weg wird genommen. Er scheitert hier an der
    // fehlenden Modelldatei — und nennt genau den konfigurierten Pfad.
    let mut config = Config::default();
    config.models.embedding = "/gibt/es/nicht/arcface.onnx".to_owned();
    let Err(error) = select_embedder(&config) else {
        panic!("ohne Modell darf der eingebaute Weg nicht laden");
    };
    assert!(
        error.to_string().contains("/gibt/es/nicht/arcface.onnx"),
        "der eingebaute Weg muss die konfigurierte Datei nennen: {error}"
    );

    // Gesetzt: Die Komponente wird genommen, und die Modelldatei des Kerns
    // spielt keine Rolle mehr.
    config.plugins.embedding = fixture("embed-demo.wasm").to_string_lossy().into_owned();
    let embedder = select_embedder(&config).expect("Plugin muss laden");
    assert!(
        embedder.model_name().as_str().contains("embed-demo"),
        "der Modellname nennt die Komponente nicht: {}",
        embedder.model_name()
    );
}

// embedding-plugin AC-1: Eine konfigurierte, aber kaputte Komponente ist ein
// Fehler — kein stiller Rückfall auf das eingebaute Verfahren.
#[test]
fn broken_plugin_does_not_fall_back_silently() {
    let mut config = Config::default();
    config.plugins.embedding = "/gibt/es/nicht/plugin.wasm".to_owned();
    let Err(error) = select_embedder(&config) else {
        panic!("eine fehlende Komponente ist ein Fehler");
    };
    assert!(
        error.to_string().contains("/gibt/es/nicht/plugin.wasm"),
        "die Meldung muss den Pfad nennen: {error}"
    );
}
