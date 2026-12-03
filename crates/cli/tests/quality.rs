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

/// Alle Pakete und ihre Lizenzangaben aus `cargo metadata` (über `serde_json`).
fn package_licenses() -> Vec<(String, Option<String>)> {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1"])
        .current_dir(workspace_root())
        .output()
        .expect("cargo metadata ausführbar");
    assert!(output.status.success(), "cargo metadata scheitert");

    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata liefert gültiges JSON");
    let packages = metadata["packages"]
        .as_array()
        .expect("`packages`-Array in cargo metadata");

    packages
        .iter()
        .map(|package| {
            let name = package["name"].as_str().unwrap_or("<unbekannt>").to_owned();
            let version = package["version"].as_str().unwrap_or("?");
            let license = package["license"].as_str().map(str::to_owned);
            (format!("{name} {version}"), license)
        })
        .collect()
}

// release-build-fix AC-3 / constitution.md Strikte Regeln 9: Keine
// Abhängigkeit steht ausschließlich unter einer GPL. Eine Lizenz, die GPL nur
// als eine von mehreren Optionen nennt, ist zulässig — gewählt wird dann die
// permissive Variante.
// cli-clean-code-ci AC-4: Lizenzprüfung basiert auf `serde_json` über `cargo metadata`.
#[test]
fn no_dependency_is_gpl_only() {
    let mut offenders = Vec::new();
    for (package, license) in package_licenses() {
        let Some(license) = license else {
            continue;
        };
        let upper = license.to_uppercase();
        if !upper.contains("GPL") {
            continue;
        }
        let has_permissive_alternative = upper.contains("MIT")
            || upper.contains("APACHE")
            || upper.contains("BSD")
            || upper.contains("MOZILLA");
        if !has_permissive_alternative {
            offenders.push(format!("{package} ({license})"));
        }
    }
    offenders.sort();
    offenders.dedup();
    assert!(
        offenders.is_empty(),
        "Abhängigkeiten ohne permissive Lizenzoption: {offenders:?}"
    );
}

// cli-clean-code-ci AC-4: Jedes Paket im Abhängigkeitsbaum trägt eine
// nicht-leere Lizenzangabe (`license: null` oder leer wird abgelehnt).
#[test]
fn every_dependency_declares_a_license() {
    let missing: Vec<String> = package_licenses()
        .into_iter()
        .filter(|(_, license)| {
            license
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
        })
        .map(|(package, _)| package)
        .collect();
    assert!(
        missing.is_empty(),
        "Pakete ohne Lizenzangabe in cargo metadata: {missing:?}"
    );
}

// cli-clean-code-ci AC-2: Das CLI zieht den reinen In-Memory-Testadapter
// (`photopersons-adapter-persistence`) nicht mehr als Laufzeitabhängigkeit ein.
#[test]
fn cli_does_not_depend_on_in_memory_adapter() {
    let manifest = std::fs::read_to_string(workspace_root().join("crates/cli/Cargo.toml"))
        .expect("crates/cli/Cargo.toml lesbar");
    assert!(
        !manifest.contains("photopersons-adapter-persistence"),
        "crates/cli/Cargo.toml darf nicht von photopersons-adapter-persistence abhängen"
    );
}

// cli-clean-code-ci AC-7: Die CI prüft Abhängigkeiten mit `cargo audit` und
// misst die Testabdeckung mit `cargo llvm-cov`.
#[test]
fn ci_runs_audit_and_coverage() {
    let workflow = std::fs::read_to_string(workspace_root().join(".github/workflows/sdd.yml"))
        .expect("Workflow lesbar");
    assert!(
        workflow.contains("cargo audit"),
        "Der CI-Workflow führt `cargo audit` nicht aus"
    );
    assert!(
        workflow.contains("cargo llvm-cov"),
        "Der CI-Workflow führt `cargo llvm-cov` nicht aus"
    );
}

// wasm-sandbox-hardening AC-7: `wasmtime` läuft ohne `cache`- und `profiling`-
// Features, sodass `option-ext` (MPL-2.0) und `ittapi` (GPL-2.0-only/BSD-3-Clause)
// nicht mehr im Abhängigkeitsgraphen stehen.
#[test]
fn wasmtime_avoids_cache_and_profiling_crates() {
    let packages: Vec<String> = package_licenses().into_iter().map(|(pkg, _)| pkg).collect();
    for forbidden in [
        "option-ext ",
        "wasmtime-internal-cache ",
        "ittapi ",
        "ittapi-sys ",
    ] {
        assert!(
            !packages.iter().any(|pkg| pkg.starts_with(forbidden)),
            "unnötige Wasmtime-Abhängigkeit `{forbidden}` noch im Graphen"
        );
    }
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
