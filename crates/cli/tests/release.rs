//! Tests der Versionsauslieferung.
//!
//! Sie vergleichen gegen die Version aus dem Build (`CARGO_PKG_VERSION`) und
//! gegen `Cargo.toml`, nicht gegen ein Literal. Ein hingeschriebenes "0.1.1"
//! wäre beim nächsten Sprung falsch und würde die Prüfung wertlos machen.
//!
//! Weil kein Test eine Versionsnummer nennt, deckt er jeden Sprung ab. Deshalb
//! tragen die Tests die Kennungen beider Releases (`release-zero-one-one` und
//! `release-zero-one-two`) statt dupliziert zu werden.

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("Workspace-Wurzel")
        .to_path_buf()
}

/// Die Version aus `[workspace.package]` in `Cargo.toml`.
fn workspace_version() -> String {
    let manifest =
        std::fs::read_to_string(workspace_root().join("Cargo.toml")).expect("Cargo.toml");
    let mut in_package = false;
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("[workspace.package]") {
            in_package = true;
            continue;
        }
        if in_package {
            if trimmed.starts_with('[') {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("version") {
                return rest
                    .trim_start_matches([' ', '='])
                    .trim_matches('"')
                    .to_owned();
            }
        }
    }
    panic!("keine Version in [workspace.package]");
}

// release-zero-one-one AC-1: Das gebaute Binary meldet die Version aus dem
// Workspace-Paket.
// release-zero-one-two AC-1: derselbe version-agnostische Test deckt 0.1.2.
// release-zero-one-three AC-1: und 0.1.3 — dieselbe Prüfung, kein zweiter Test.
// release-zero-one-four AC-1: und 0.1.4.
#[test]
fn binary_reports_workspace_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_photopersons"))
        .arg("--version")
        .output()
        .expect("photopersons ausführbar");

    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        text.trim(),
        format!("photopersons {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(
        workspace_version(),
        env!("CARGO_PKG_VERSION"),
        "Cargo.toml und Build sind auseinandergelaufen"
    );
}

// release-zero-one-one AC-2: Der Paketbau übernimmt die Version in die
// Dateinamen, und die Prüfsummendatei passt dazu.
// release-zero-one-two AC-2: derselbe version-agnostische Test deckt 0.1.2.
// release-zero-one-three AC-2: und 0.1.3.
// release-zero-one-four AC-1: und 0.1.4.
#[test]
fn package_names_carry_the_version() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let binary = directory.path().join("photopersons");
    std::fs::write(&binary, b"#!/bin/sh\necho photopersons\n").expect("Ersatz-Binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).expect("Rechte");
    }
    let out = directory.path().join("dist");
    let version = env!("CARGO_PKG_VERSION");

    let output = Command::new(workspace_root().join("tools/package.sh"))
        .args(["--binary", binary.to_str().expect("Pfad")])
        .args(["--version", version])
        .args(["--target", "x86_64-unknown-linux-gnu"])
        .args(["--out", out.to_str().expect("Pfad")])
        .output()
        .expect("package.sh");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let names: Vec<String> = std::fs::read_dir(&out)
        .expect("Ausgabe")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names
            .iter()
            .any(|name| name.contains(version) && name.ends_with(".tar.gz")),
        "kein Tarball mit {version}: {names:?}"
    );
    // Endung über `Path`, nicht über `ends_with`: Der Lint verbietet
    // Groß-/Kleinschreibungsvergleiche auf Endungen, und ein Dateiname ist ein
    // Pfad, kein Text.
    assert!(
        names.iter().any(|name| {
            name.contains(version)
                && Path::new(name)
                    .extension()
                    .is_some_and(|value| value.eq_ignore_ascii_case("deb"))
        }),
        "kein .deb mit {version}: {names:?}"
    );
}

// release-zero-one-one AC-3: Die README nennt Dateinamen, die zur Version aus
// dem Workspace passen — sonst zeigt sie im Release auf 404.
// release-zero-one-two AC-1: dasselbe für 0.1.2 — README und Build müssen
// dieselbe Version nennen.
// release-zero-one-three AC-1: dasselbe für 0.1.3.
// release-zero-one-four AC-4: dasselbe für 0.1.4.
#[test]
fn readme_names_match_the_version() {
    let readme = std::fs::read_to_string(workspace_root().join("README.md")).expect("README");
    let version = workspace_version();

    for expected in [
        format!("photopersons-{version}-aarch64-apple-darwin.tar.gz"),
        format!("photopersons_{version}_amd64.deb"),
    ] {
        assert!(
            readme.contains(&expected),
            "die README nennt {expected} nicht"
        );
    }
}

// release-zero-one-one AC-4: Die Architekturdokumentation nennt den Stand, den
// sie beschreibt.
// release-zero-one-two AC-1: dasselbe für 0.1.2.
// release-zero-one-three AC-1: dasselbe für 0.1.3.
// release-zero-one-four AC-4: dasselbe für 0.1.4.
#[test]
fn architecture_names_the_release() {
    let text = std::fs::read_to_string(workspace_root().join("docs/arc42.md")).expect("arc42");
    let version = workspace_version();

    assert!(
        text.contains(&format!("release: {version}")),
        "arc42 nennt release: {version} nicht"
    );
}

// release-zero-one-three AC-4: Nach einem Release liegt kein abgeschlossenes
// Feature mehr unter den aktiven Artefakten. Ein Feature, das `implemented` ist,
// gehört nach `docs/archive` — sonst liest jemand erledigte Anforderungen als
// gültig (SDD-050).
//
// Der Test zählt die Dateien auf, statt Slugs zu nennen: Dann gilt er auch für
// das nächste Release, ohne nachgeführt zu werden.
//
// release-zero-one-four AC-5: dieselbe Prüfung für 0.1.4 — die sechs
// abgeschlossenen Features liegen nach diesem Release unter docs/archive.
#[test]
fn no_archived_feature_stays_active() {
    let mut checked = 0;
    for directory in ["docs/prd", "docs/design"] {
        let path = workspace_root().join(directory);
        let entries = std::fs::read_dir(&path).unwrap_or_else(|error| {
            panic!("{directory} nicht lesbar: {error}");
        });
        for entry in entries {
            let entry = entry.expect("Eintrag");
            let file = entry.path();
            if file.extension().is_none_or(|extension| extension != "md") {
                continue;
            }
            let text = std::fs::read_to_string(&file).expect("Artefakt lesbar");
            let status = text.lines().find_map(|line| {
                line.strip_prefix("status:")
                    .map(|value| value.trim().to_owned())
            });
            let status = status.unwrap_or_default();
            checked += 1;
            assert!(
                status != "implemented" && status != "archived",
                "{} liegt noch aktiv mit status: {status} — nach docs/archive verschieben",
                file.display()
            );
        }
    }
    // Ein leerer Lauf wäre grün, ohne etwas geprüft zu haben.
    assert!(checked > 0, "keine Artefakte gefunden — Pfade prüfen");
}
