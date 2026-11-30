//! Tests der Bauwerkzeuge: Makefile, Standard-Konfiguration, README.
//!
//! Sie prüfen nicht, ob ein Rezept „richtig aussieht", sondern ob die drei
//! Stellen zusammenpassen, die zusammenpassen müssen: Das Makefile lädt eine
//! Datei unter einem Namen, `photopersons.toml` verweist auf denselben Namen,
//! und die README nennt dieselbe Prüfsumme. Wer eine davon ändert und die
//! anderen vergisst, bekommt hier einen roten Test statt eines `detect`, das
//! mit „Datei fehlt" abbricht.
//!
//! Was hier **nicht** geprüft wird und warum: dass ein Download mit falscher
//! Prüfsumme scheitert (build-makefile AC-2) und dass ein zweiter Lauf nichts
//! erneut lädt (AC-3). Beides braucht Netz oder einen echten Lauf; ein Test,
//! der nur den Rezepttext nachliest, wäre grün, ohne etwas zu fangen — die
//! Lehre aus #65. Beides ist von Hand belegt und im PR genannt.

use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("Workspace-Wurzel")
        .to_path_buf()
}

fn read(relative: &str) -> String {
    let path = workspace_root().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("{} lässt sich nicht lesen: {error}", path.display());
    })
}

/// Liest `NAME := wert` aus dem Makefile und setzt `$(MODEL_DIR)` ein.
fn makefile_variable(makefile: &str, name: &str) -> String {
    let raw = raw_variable(makefile, name);
    raw.replace("$(MODEL_DIR)", &raw_variable(makefile, "MODEL_DIR"))
}

fn raw_variable(makefile: &str, name: &str) -> String {
    for line in makefile.lines() {
        let Some(rest) = line.trim().strip_prefix(name) else {
            continue;
        };
        if let Some(value) = rest.trim_start().strip_prefix(":=") {
            return value.trim().to_owned();
        }
    }
    panic!("Makefile nennt `{name}` nicht");
}

/// Liest den Wert eines Schlüssels aus dem `[models]`-Abschnitt der TOML.
fn toml_model_path(toml: &str, key: &str) -> String {
    let mut in_models = false;
    for line in toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_models = trimmed == "[models]";
            continue;
        }
        if !in_models {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix(key) {
            if let Some(value) = rest.trim_start().strip_prefix('=') {
                return value.trim().trim_matches('"').to_owned();
            }
        }
    }
    panic!("photopersons.toml nennt `models.{key}` nicht");
}

/// Alle 64-stelligen Hex-Folgen einer Datei.
fn checksums(text: &str) -> Vec<String> {
    text.split(|character: char| !character.is_ascii_hexdigit())
        .filter(|token| token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_lowercase)
        .collect()
}

// build-makefile AC-1: Die Standard-Konfiguration verweist auf dieselben
// Modelldateien, die das Makefile unter `$(MODEL_DIR)` ablegt.
#[test]
fn config_points_at_the_models_the_makefile_fetches() {
    let makefile = read("Makefile");
    let config = read("photopersons.toml");
    let model_dir = makefile_variable(&makefile, "MODEL_DIR");

    for (variable, key) in [("RETINAFACE", "detector"), ("ARCFACE", "embedding")] {
        let from_makefile = makefile_variable(&makefile, variable);
        let from_toml = toml_model_path(&config, key);
        assert_eq!(
            from_makefile, from_toml,
            "Makefile legt {variable} als `{from_makefile}` ab, photopersons.toml sucht `{from_toml}` (models.{key})"
        );
        assert!(
            from_makefile.starts_with(&format!("{model_dir}/")),
            "`{from_makefile}` liegt nicht unter `{model_dir}/`; `make clean` und .gitignore erwarten diesen Ort"
        );
    }
}

// build-makefile AC-1: Das Vorgabeziel baut und lädt die Modelle; ein `make`
// ohne Argument darf nicht nur bauen.
#[test]
fn default_goal_builds_and_fetches_models() {
    let makefile = read("Makefile");
    assert_eq!(makefile_variable(&makefile, ".DEFAULT_GOAL"), "all");
    assert!(
        makefile
            .lines()
            .any(|line| line.trim_start().starts_with("all:")
                && line.contains("build")
                && line.contains("models")),
        "`all` muss `build` und `models` umfassen"
    );
}

// build-makefile AC-2: README und Makefile nennen dieselben Prüfsummen; eine
// geänderte Datei ohne nachgezogene README macht den Test rot.
#[test]
fn readme_names_the_checksums_the_makefile_verifies() {
    let makefile = read("Makefile");
    let readme = read("README.md");

    let mut expected: Vec<String> = ["RETINAFACE_SHA", "ARCFACE_SHA"]
        .into_iter()
        .map(|name| makefile_variable(&makefile, name).to_lowercase())
        .collect();
    expected.sort_unstable();
    assert!(
        expected.iter().all(|sha| sha.len() == 64),
        "Makefile-Prüfsummen sind keine SHA-256-Werte: {expected:?}"
    );

    let documented: Vec<String> = checksums(&readme);
    for sha in &expected {
        assert!(
            documented.contains(sha),
            "README nennt die Prüfsumme {sha} aus dem Makefile nicht"
        );
    }
}

// build-makefile AC-2: Jede Download-Adresse ist HTTPS und zeigt auf eine
// Datei, nicht auf ein Verzeichnis.
#[test]
fn model_urls_are_https_and_named_like_files() {
    let makefile = read("Makefile");
    for variable in ["RETINAFACE_URL", "ARCFACE_URL"] {
        let url = makefile_variable(&makefile, variable);
        assert!(
            url.starts_with("https://"),
            "{variable} ist keine HTTPS-Adresse: {url}"
        );
        let file = url.rsplit('/').next().unwrap_or_default();
        let name = file.split('?').next().unwrap_or(file);
        let extension_ok = Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("onnx"));
        assert!(
            extension_ok,
            "{variable} endet nicht auf eine Modelldatei: {url}"
        );
    }
}
