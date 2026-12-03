//! Architekturwächter: prüft die Schichtung, die `constitution.md` bindend
//! vorschreibt. Solange diese Tests grün sind, hängt der Fachkern an keiner
//! Infrastruktur und die sdd-Schwelle kennt die Crates.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Crates im Workspace, die Infrastruktur sind. Der Kern darf an keine davon
/// hängen, auch nicht mittelbar.
const INFRASTRUCTURE_CRATES: &[&str] = &[
    "photopersons-adapter-persistence",
    "photopersons-adapter-plugin",
    "photopersons-adapter-sqlite",
    "photopersons-adapter-scan",
    "photopersons-adapter-vision",
    "photopersons-infrastructure",
    "photopersons-cli",
];

/// Fremdbibliotheken, die Infrastruktur bedeuten: Datenbank, Inferenz,
/// Netzwerk. Wer eine davon in den Kern zieht, verschiebt die Grenze.
const INFRASTRUCTURE_LIBRARIES: &[&str] = &[
    "rusqlite",
    "libsqlite3-sys",
    "sqlx",
    "diesel",
    "ort",
    "onnxruntime",
    "tract-onnx",
    "candle-core",
    "tch",
    "wasmtime",
    "reqwest",
    "hyper",
    "axum",
    "tokio",
    "image",
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("Workspace-Wurzel")
        .to_path_buf()
}

/// Liest alle transitiven normalen Abhängigkeitsnamen des Domain-Crates aus `cargo tree`.
fn domain_dependencies() -> Vec<String> {
    let output = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--package",
            "photopersons-domain",
            "--edges",
            "normal",
            "--prefix",
            "none",
            "--no-dedupe",
        ])
        .current_dir(workspace_root())
        .output()
        .expect("cargo tree ausführbar");

    assert!(
        output.status.success(),
        "cargo tree scheiterte: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| *name != "photopersons-domain")
        .map(str::to_owned)
        .collect()
}

// workspace-scaffold AC-2: Der Domain-Kern hängt an keiner Infrastruktur-Crate
// und an keiner Infrastruktur-Bibliothek; die Abhängigkeitsrichtung zeigt nach
// innen. Der Test scheitert, sobald jemand hier SQLite, Inferenz oder eine
// Adapter-Crate einträgt.
#[test]
fn domain_stays_free_of_infrastructure() {
    let dependencies = domain_dependencies();
    let mut violations = Vec::new();

    for dependency in &dependencies {
        if INFRASTRUCTURE_CRATES.contains(&dependency.as_str())
            || INFRASTRUCTURE_LIBRARIES.contains(&dependency.as_str())
        {
            violations.push(dependency.clone());
        }
    }

    assert!(
        violations.is_empty(),
        "Der Domain-Kern darf nicht von Infrastruktur abhängen, gefunden: {violations:?}"
    );
}

// workspace-scaffold AC-2: Die Anwendungsschicht kennt Adapter nicht; sie
// spricht ausschließlich über Ports. Ein Adapter in ihrer Abhängigkeitsliste
// (auch transitiv) wäre ein Schichtverstoß.
// cli-clean-code-ci AC-3: Transitive normale Abhängigkeiten ohne `--depth 1` prüfen.
#[test]
fn application_does_not_depend_on_adapters() {
    let output = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--package",
            "photopersons-application",
            "--edges",
            "normal",
            "--prefix",
            "none",
            "--no-dedupe",
        ])
        .current_dir(workspace_root())
        .output()
        .expect("cargo tree ausführbar");
    assert!(output.status.success());

    let dependencies: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| *name != "photopersons-application")
        .map(str::to_owned)
        .collect();

    assert!(
        !dependencies
            .iter()
            .any(|name| name.starts_with("photopersons-adapter")),
        "Die Anwendungsschicht darf keinen Adapter kennen: {dependencies:?}"
    );
}

// workspace-scaffold AC-7: `thresholds.layers` bildet die Crates ab, sodass
// SDD-020/030 eine Änderung über mehrere Schichten erkennen. Ohne diese Liste
// bleibt die Größenschwelle blind.
// cli-clean-code-ci AC-3: Deckt auch `crates/adapter-plugin/**` in `sdd.config.yaml` ab.
#[test]
fn sdd_layer_threshold_covers_the_crates() {
    let config = std::fs::read_to_string(workspace_root().join("sdd.config.yaml"))
        .expect("sdd.config.yaml lesbar");

    assert!(
        config.contains("layers:"),
        "thresholds.layers fehlt in sdd.config.yaml"
    );
    for layer in [
        "crates/domain/**",
        "crates/application/**",
        "crates/infrastructure/**",
        "crates/adapter-persistence/**",
        "crates/adapter-plugin/**",
        "crates/adapter-sqlite/**",
        "crates/adapter-scan/**",
        "crates/adapter-vision/**",
        "crates/cli/**",
    ] {
        assert!(
            config.contains(layer),
            "thresholds.layers nennt {layer} nicht"
        );
    }
    assert!(
        config.contains("min_layers_touched"),
        "Die Schwelle braucht min_layers_touched"
    );
}
