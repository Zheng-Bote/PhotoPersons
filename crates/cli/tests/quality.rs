//! Qualitätstor: prüft maschinell, was die Verfassung von jedem Merge verlangt.
//!
//! Der Test ruft dieselben Kommandos auf, die auch die CI ausführt. Er ist
//! absichtlich kein Ersatz für die CI, sondern der Nachweis, dass das Gate
//! lokal erreichbar ist — wer `cargo test` ausführt, sieht einen Verstoß sofort.

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("Workspace-Wurzel")
        .to_path_buf()
}

// workspace-scaffold AC-6: Clippy über alle Targets ohne Warnung. Dieselbe
// Prüfung läuft in der CI (Job `rust`); zusammen mit dem grünen Lauf dieser
// Suite deckt sie das Qualitätstor ab.
#[test]
fn clippy_denies_warnings() {
    let output = Command::new(env!("CARGO"))
        .args([
            "clippy",
            "--workspace",
            "--all-targets",
            "--quiet",
            "--",
            "-D",
            "warnings",
        ])
        .current_dir(workspace_root())
        .output()
        .expect("cargo clippy ausführbar");

    assert!(
        output.status.success(),
        "Clippy meldet Befunde:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

// workspace-scaffold AC-6: Der Code ist formatiert; rustfmt ist Teil des
// Qualitätstors, damit Diffs nicht aus Einrückung bestehen.
#[test]
fn sources_are_formatted() {
    let output = Command::new(env!("CARGO"))
        .args(["fmt", "--all", "--", "--check"])
        .current_dir(workspace_root())
        .output()
        .expect("cargo fmt ausführbar");

    assert!(
        output.status.success(),
        "rustfmt meldet Abweichungen:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// release-build-fix AC-1: Der Release-Bau läuft durch. Der Test ist teuer und
// deshalb ignoriert; die CI führt denselben Befehl in beiden Matrixläufen aus.
#[test]
#[ignore = "Bau in Release: mit --ignored ausführen"]
fn release_build_succeeds() {
    let output = Command::new(env!("CARGO"))
        .args(["build", "--release", "--workspace"])
        .current_dir(workspace_root())
        .output()
        .expect("cargo build ausführbar");

    assert!(
        output.status.success(),
        "Release-Bau scheitert:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// release-build-fix AC-2: Die CI prüft den Release-Bau; ohne den Schritt wäre
// ein Profilfehler erst bei der Paketierung aufgefallen.
#[test]
fn ci_checks_the_release_build() {
    let workflow = std::fs::read_to_string(workspace_root().join(".github/workflows/sdd.yml"))
        .expect("Workflow lesbar");
    assert!(
        workflow.contains("cargo build --release --workspace"),
        "Der CI-Workflow baut das Release nicht"
    );
}

// release-build-fix AC-3: Die README nennt die Mindestversion und den Grund.
#[test]
fn readme_names_the_minimum_macos() {
    let readme = std::fs::read_to_string(workspace_root().join("README.md")).expect("README");
    assert!(
        readme.contains("13.4"),
        "README nennt die Mindestversion nicht"
    );
    assert!(
        readme.contains("ONNX Runtime"),
        "README nennt den Grund nicht"
    );
}

/// Alle Lizenzangaben aus `cargo metadata`, ohne JSON-Abhängigkeit.
///
/// Die Suche nach `"license":"` ist bewusst grob: Lizenzangaben enthalten keine
/// Anführungszeichen, und eine neue Abhängigkeit mit exotischer Schreibweise
/// fiele höchstens aus der Prüfung heraus — sie führte nicht zu einem falschen
/// Befund.
fn declared_licenses() -> Vec<String> {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1"])
        .current_dir(workspace_root())
        .output()
        .expect("cargo metadata ausführbar");
    assert!(output.status.success(), "cargo metadata scheitert");

    let text = String::from_utf8_lossy(&output.stdout);
    let mut licenses = Vec::new();
    let mut rest = text.as_ref();
    while let Some(start) = rest.find("\"license\":\"") {
        let tail = &rest[start + "\"license\":\"".len()..];
        if let Some(end) = tail.find('"') {
            licenses.push(tail[..end].to_owned());
            rest = &tail[end..];
        } else {
            break;
        }
    }
    licenses
}

// release-build-fix AC-3 / constitution.md Strikte Regeln 9: Keine
// Abhängigkeit steht ausschließlich unter einer GPL. Eine Lizenz, die GPL nur
// als eine von mehreren Optionen nennt, ist zulässig — gewählt wird dann die
// permissive Variante.
#[test]
fn no_dependency_is_gpl_only() {
    let mut offenders = Vec::new();
    for license in declared_licenses() {
        let upper = license.to_uppercase();
        if !upper.contains("GPL") {
            continue;
        }
        let has_permissive_alternative = upper.contains("MIT")
            || upper.contains("APACHE")
            || upper.contains("BSD")
            || upper.contains("MOZILLA");
        if !has_permissive_alternative {
            offenders.push(license);
        }
    }
    offenders.sort();
    offenders.dedup();
    assert!(
        offenders.is_empty(),
        "Abhängigkeiten ohne permissive Lizenzoption: {offenders:?}"
    );
}

// constitution.md Strikte Regeln 9 / Lizenzhinweise: Die NOTICE-Datei nennt die
// ausgelieferten Laufzeitbestandteile und die Herkunft der Modelle.
#[test]
fn notice_covers_third_party_components() {
    let notice = std::fs::read_to_string(workspace_root().join("NOTICE")).expect("NOTICE lesbar");

    for required in [
        "ONNX Runtime",
        "SQLite",
        "Apache License 2.0",
        "Modellgewichte",
        "insightface",
        "biubug6",
        "third-party:begin",
    ] {
        assert!(notice.contains(required), "NOTICE nennt `{required}` nicht");
    }

    let appendix = notice
        .split("third-party:begin")
        .nth(1)
        .expect("Anhang vorhanden");
    let listed = appendix
        .lines()
        .filter(|line| line.starts_with("- `"))
        .count();
    assert!(
        listed > 150,
        "Der Anhang der NOTICE listet nur {listed} Pakete; `tools/third-party-list.py --write` ausführen"
    );
}
