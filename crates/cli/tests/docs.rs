//! Prüft, dass die Dokumente den ausgelieferten Stand beschreiben.
//!
//! Diese Tests vergleichen Dokumente gegen die Wirklichkeit — `Cargo.toml`,
//! `Cargo.lock`, das Verzeichnis `crates/` und die Release-Notizen. Ein Test,
//! der eine Zeichenkette in einer Datei sucht, wäre grün, sobald jemand sie
//! irgendwo hinschreibt; hier soll auffallen, wenn eine Zahl oder ein Crate
//! fehlt.

use std::collections::BTreeSet;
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

/// Zahl der Drittanbieter-Pakete aus dem aufgelösten Abhängigkeitsgraph.
///
/// Dieselbe Quelle wie `tools/third-party-list.py`: `cargo metadata`, ohne die
/// eigenen Crates. `workspace_members` statt einer Liste im Quelltext — sonst
/// prüft der Test eine Liste gegen sich selbst.
fn third_party_count() -> usize {
    let output = std::process::Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1"])
        .current_dir(workspace_root())
        .output()
        .expect("cargo metadata ausführbar");
    assert!(
        output.status.success(),
        "cargo metadata scheiterte: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("metadata ist JSON");
    let own: BTreeSet<&str> = metadata["workspace_members"]
        .as_array()
        .expect("workspace_members ist eine Liste")
        .iter()
        .filter_map(|id| id.as_str())
        .collect();

    metadata["packages"]
        .as_array()
        .expect("packages ist eine Liste")
        .iter()
        .filter(|package| package["id"].as_str().is_some_and(|id| !own.contains(id)))
        .count()
}

// release-zero-one-four AC-2: Die Drittliste in NOTICE entspricht dem
// aufgelösten Abhängigkeitsgraph; ihre Paketanzahl stimmt mit cargo metadata
// überein.
#[test]
fn notice_matches_the_dependency_graph() {
    let notice = read("NOTICE");
    let declared: usize = notice
        .lines()
        .find_map(|line| {
            line.strip_prefix("Stand: ")
                .and_then(|rest| rest.split_whitespace().next())
                .and_then(|number| number.parse().ok())
        })
        .unwrap_or_else(|| panic!("NOTICE nennt keine Paketanzahl"));

    let actual = third_party_count();
    assert_eq!(
        declared, actual,
        "NOTICE nennt {declared} Pakete, der Graph hat {actual} — \
         `python3 tools/third-party-list.py --write` ausführen"
    );

    // Die eigenen Crates gehören nicht in eine Liste der Drittanbieter. Sie
    // waren einmal drin, weil das Werkzeug eine handgepflegte Namensliste
    // benutzte, die mit dem Workspace nicht mitwuchs.
    for crate_dir in crate_names() {
        let entry = format!("- `photopersons-{crate_dir} ");
        assert!(
            !notice.contains(&entry),
            "die eigene Crate {entry}… steht in der Drittliste"
        );
    }
}

// release-zero-one-four AC-3: CHANGELOG.md nennt jede veröffentlichte Version
// mit ihren Kernpunkten und verweist auf ihre Release-Notiz.
#[test]
fn changelog_names_every_release() {
    let changelog = read("CHANGELOG.md");

    let notes: BTreeSet<String> = std::fs::read_dir(workspace_root().join("docs/notes"))
        .expect("docs/notes lesbar")
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.strip_prefix("release-v")
                .and_then(|rest| rest.strip_suffix(".md"))
                .map(str::to_owned)
        })
        .collect();

    assert!(!notes.is_empty(), "es gibt keine Release-Notizen");

    for version in &notes {
        let heading = format!("## [{version}]");
        assert!(
            changelog.contains(&heading),
            "CHANGELOG.md hat keinen Abschnitt `{heading}`"
        );
        // Mindestens ein Abschnitt „Hinzugefügt“, „Behoben“ oder „Geändert“ —
        // eine Versionsnummer allein sagt nichts über den Inhalt.
        let section_start = changelog.find(&heading).expect("gefunden");
        let section = &changelog[section_start..];
        let section = &section[..section.find("\n## ").unwrap_or(section.len())];
        assert!(
            ["### Hinzugefügt", "### Behoben", "### Geändert"]
                .iter()
                .any(|marker| section.contains(marker)),
            "der Abschnitt zu {version} nennt keine Änderungen"
        );
        assert!(
            section.contains(&format!("release-v{version}.md")),
            "der Abschnitt zu {version} verweist nicht auf seine Release-Notiz"
        );
    }
}

// release-zero-one-four AC-4: Die README führt jedes Crate im Aufbau.
#[test]
fn readme_lists_every_crate() {
    let readme = read("README.md");
    let start = readme
        .find("## Aufbau")
        .expect("README hat keinen Abschnitt „Aufbau“");
    let rest = &readme[start..];
    let block_end = rest
        .find("```")
        .and_then(|open| rest[open + 3..].find("```").map(|close| open + 3 + close));
    let block = &rest[..block_end.unwrap_or(rest.len())];

    for crate_dir in crate_names() {
        assert!(
            block.contains(&format!("  {crate_dir}/")),
            "der Aufbau nennt `crates/{crate_dir}` nicht"
        );
    }
}

/// Die Verzeichnisse unter `crates/`.
fn crate_names() -> BTreeSet<String> {
    std::fs::read_dir(workspace_root().join("crates"))
        .expect("crates lesbar")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}
