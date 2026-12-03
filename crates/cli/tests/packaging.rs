//! Tests des Paketbaus.
//!
//! Geprüft wird das, was beim Nutzer ankommt: der Inhalt der Archive, die
//! Rechte des Binaries und die Prüfsummen. Der Test ruft `tools/package.sh`
//! als echten Prozess auf — dasselbe Werkzeug, das der Release-Workflow
//! benutzt, damit hier nichts geprüft wird, was dort nicht läuft.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("Workspace-Wurzel")
        .to_path_buf()
}

fn script() -> PathBuf {
    workspace_root().join("tools").join("package.sh")
}

/// Ein ausführbares Ersatz-Binary; Inhalt ist für den Paketbau unerheblich.
fn fake_binary(directory: &Path) -> PathBuf {
    let path = directory.join("photopersons");
    std::fs::write(&path, b"#!/bin/sh\necho 'photopersons 0.1.0'\n").expect("Ersatz-Binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("Rechte");
    }
    path
}

fn package(binary: &Path, target: &str, out: &Path) -> Output {
    Command::new(script())
        .arg("--binary")
        .arg(binary)
        .arg("--version")
        .arg("0.1.0")
        .arg("--target")
        .arg(target)
        .arg("--out")
        .arg(out)
        .output()
        .expect("package.sh ausführbar")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Pfade und Rechte im äußeren Tarball, eine Zeile je Eintrag.
fn tar_listing(archive: &Path) -> String {
    let output = Command::new("tar")
        .arg("-tzvf")
        .arg(archive)
        .output()
        .expect("tar");
    assert!(output.status.success(), "tar scheiterte");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Liest ein .deb und gibt Mitglieder, control-Feld und Datenpfade aus.
///
/// Python, weil das Paketwerkzeug ohnehin Python benutzt und `dpkg-deb` auf
/// macOS fehlt. Der Test soll auf beiden Zielplattformen dasselbe prüfen.
fn deb_dump(deb: &Path) -> String {
    let script = r#"
import io, sys, tarfile
data = open(sys.argv[1], "rb").read()
assert data[:8] == b"!<arch>\n", "kein ar-Kopf"
pos, members = 8, {}
while pos < len(data):
    header = data[pos:pos+60]
    name = header[0:16].decode().strip()
    size = int(header[48:58].decode().strip())
    members[name] = data[pos+60:pos+60+size]
    pos += 60 + size + (size % 2)
print("MEMBERS", " ".join(members))
with tarfile.open(fileobj=io.BytesIO(members["control.tar.gz"]), mode="r:gz") as t:
    print("CONTROL")
    print(t.extractfile("./control").read().decode())
with tarfile.open(fileobj=io.BytesIO(members["data.tar.gz"]), mode="r:gz") as t:
    print("DATA")
    for m in t.getmembers():
        print(f"{m.name}\t{oct(m.mode)}")
"#;
    let output = Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(deb)
        .output()
        .expect("python3");
    assert!(
        output.status.success(),
        "deb-dump scheiterte: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

// packaging AC-1: Das Tarball trägt Version und Ziel im Namen und enthält das
// Binary sowie README, NOTICE und LICENSE.
#[test]
fn tarball_carries_version_target_and_documents() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let binary = fake_binary(directory.path());
    let out = directory.path().join("dist");

    let output = package(&binary, "aarch64-apple-darwin", &out);
    assert!(output.status.success(), "{}", stderr(&output));

    let archive = out.join("photopersons-0.1.0-aarch64-apple-darwin.tar.gz");
    assert!(archive.is_file(), "Tarball fehlt: {}", stdout(&output));

    let listing = tar_listing(&archive);
    for required in ["photopersons", "README.md", "NOTICE", "LICENSE"] {
        assert!(listing.contains(required), "{required} fehlt:\n{listing}");
    }
}

// packaging AC-2: Ein Verzeichnis als Wurzel, das Binary darin ausführbar, die
// Dokumente daneben — kein Archiv, das ins aktuelle Verzeichnis streut.
#[test]
fn tarball_has_single_root_and_executable_binary() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let binary = fake_binary(directory.path());
    let out = directory.path().join("dist");
    assert!(
        package(&binary, "x86_64-unknown-linux-gnu", &out)
            .status
            .success()
    );

    let archive = out.join("photopersons-0.1.0-x86_64-unknown-linux-gnu.tar.gz");
    let listing = tar_listing(&archive);

    let roots: Vec<&str> = listing
        .lines()
        .filter_map(|line| line.split_whitespace().last())
        .filter_map(|path| path.split('/').next())
        .collect();
    let mut distinct: Vec<&str> = roots.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(
        distinct,
        vec!["photopersons-0.1.0-x86_64-unknown-linux-gnu"],
        "genau eine Wurzel:\n{listing}"
    );

    let binary_line = listing
        .lines()
        .find(|line| line.ends_with("photopersons"))
        .expect("Binary im Tarball");
    assert!(
        binary_line.starts_with("-rwxr-xr-x"),
        "Binary nicht ausführbar: {binary_line}"
    );
}

// packaging AC-3: Das .deb beschreibt sich vollständig und legt das Binary nach
// /usr/bin, die Lizenzdateien nach /usr/share/doc.
#[test]
fn deb_has_control_and_expected_paths() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let binary = fake_binary(directory.path());
    let out = directory.path().join("dist");
    assert!(
        package(&binary, "x86_64-unknown-linux-gnu", &out)
            .status
            .success()
    );

    let deb = out.join("photopersons_0.1.0_amd64.deb");
    assert!(deb.is_file(), ".deb fehlt");
    let dump = deb_dump(&deb);

    assert!(
        dump.contains("MEMBERS debian-binary control.tar.gz data.tar.gz"),
        "Mitglieder in falscher Reihenfolge:\n{dump}"
    );
    for field in [
        "Package: photopersons",
        "Version: 0.1.0",
        "Architecture: amd64",
        "Maintainer: ",
        "Description: ",
    ] {
        assert!(dump.contains(field), "{field} fehlt:\n{dump}");
    }
    assert!(dump.contains("./usr/bin/photopersons"), "{dump}");
    assert!(dump.contains("0o755"), "Binary nicht ausführbar:\n{dump}");
    assert!(
        dump.contains("./usr/share/doc/photopersons/LICENSE"),
        "Lizenzdatei fehlt:\n{dump}"
    );
}

// packaging AC-4: SHA256SUMS nennt genau die Artefakte, die entstanden sind,
// und die Prüfsummen stimmen.
#[test]
fn checksums_cover_exactly_the_artifacts() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let binary = fake_binary(directory.path());
    let out = directory.path().join("dist");
    assert!(
        package(&binary, "x86_64-unknown-linux-gnu", &out)
            .status
            .success()
    );

    let sums = std::fs::read_to_string(out.join("SHA256SUMS")).expect("SHA256SUMS");
    let listed: Vec<&str> = sums
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();
    assert_eq!(
        listed,
        vec![
            "photopersons-0.1.0-x86_64-unknown-linux-gnu.tar.gz",
            "photopersons_0.1.0_amd64.deb"
        ],
        "{sums}"
    );

    // Gegenprobe mit dem Systemwerkzeug: Eine falsche Prüfsumme fällt hier auf.
    let check = Command::new("sh")
        .arg("-c")
        .arg("shasum -a 256 -c SHA256SUMS 2>/dev/null || sha256sum -c SHA256SUMS")
        .current_dir(&out)
        .output()
        .expect("Prüfsummenwerkzeug");
    assert!(
        check.status.success(),
        "Prüfsummen stimmen nicht: {}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
}

// packaging AC-4: Ohne Linux-Ziel entsteht kein .deb — und es steht dann auch
// nicht in den Prüfsummen.
#[test]
fn macos_target_has_no_deb_entry() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let binary = fake_binary(directory.path());
    let out = directory.path().join("dist");
    assert!(
        package(&binary, "aarch64-apple-darwin", &out)
            .status
            .success()
    );

    let sums = std::fs::read_to_string(out.join("SHA256SUMS")).expect("SHA256SUMS");
    assert_eq!(sums.lines().count(), 1, "{sums}");
    assert!(!sums.contains(".deb"), "{sums}");
}

// packaging AC-5: Zwei Läufe über dasselbe Binary ergeben bytegleiche Dateien.
#[test]
fn two_runs_are_byte_identical() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let binary = fake_binary(directory.path());
    let first = directory.path().join("eins");
    let second = directory.path().join("zwei");
    assert!(
        package(&binary, "x86_64-unknown-linux-gnu", &first)
            .status
            .success()
    );
    assert!(
        package(&binary, "x86_64-unknown-linux-gnu", &second)
            .status
            .success()
    );

    for name in [
        "photopersons-0.1.0-x86_64-unknown-linux-gnu.tar.gz",
        "photopersons_0.1.0_amd64.deb",
        "SHA256SUMS",
    ] {
        let left = std::fs::read(first.join(name)).expect("erster Lauf");
        let right = std::fs::read(second.join(name)).expect("zweiter Lauf");
        assert_eq!(left, right, "{name} unterscheidet sich");
    }
}

// packaging AC-6: Ein fehlendes Binary, eine leere Version und ein unbekanntes
// Ziel werden abgelehnt — und hinterlassen kein halbes Paket.
#[test]
fn missing_or_invalid_input_is_rejected() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let binary = fake_binary(directory.path());
    let out = directory.path().join("dist");

    let missing_binary = Command::new(script())
        .args([
            "--binary",
            directory.path().join("gibtsnicht").to_str().expect("Pfad"),
            "--version",
            "0.1.0",
            "--target",
            "x86_64-unknown-linux-gnu",
            "--out",
            out.to_str().expect("Pfad"),
        ])
        .output()
        .expect("package.sh");
    assert!(!missing_binary.status.success());
    assert!(stderr(&missing_binary).contains("Binary nicht gefunden"));

    let empty_version = Command::new(script())
        .arg("--binary")
        .arg(&binary)
        .arg("--version")
        .arg("")
        .arg("--target")
        .arg("x86_64-unknown-linux-gnu")
        .arg("--out")
        .arg(&out)
        .output()
        .expect("package.sh");
    assert!(!empty_version.status.success());

    let unknown_target = package(&binary, "sparc-sun-solaris", &out);
    assert!(!unknown_target.status.success());
    assert!(stderr(&unknown_target).contains("unbekanntes Ziel"));

    // Kein halbes Paket: Nach lauter Fehlschlägen liegt nichts im Ziel.
    let leftover: Vec<_> = std::fs::read_dir(&out)
        .map(|entries| entries.filter_map(Result::ok).collect())
        .unwrap_or_default();
    assert!(leftover.is_empty(), "Reste: {leftover:?}");
}

// packaging AC-8: Die README nennt Installation für beide Plattformen und sagt,
// dass Modelle nicht im Paket sind.
#[test]
fn readme_documents_install_and_missing_models() {
    let readme = std::fs::read_to_string(workspace_root().join("README.md")).expect("README");

    assert!(readme.contains("## Installieren"), "kein Installationsteil");
    assert!(readme.contains(".deb"), "kein Linux-Weg");
    assert!(readme.contains("tar.gz"), "kein Tarball-Weg");
    assert!(
        readme.contains("nicht im Paket"),
        "Modelle werden nicht benannt"
    );
    // Die alte Einleitung behauptete, es gebe nur ein Grundgerüst. Sie wird
    // mit ausgeliefert und muss stimmen.
    assert!(
        !readme.contains("Der aktuelle Stand ist das Grundgerüst"),
        "veraltete Einleitung steht noch in der README"
    );
}

// packaging AC-7: Der Release-Workflow läuft bei einem Tag, baut je Ziel,
// paketiert und hängt die Artefakte an das Release.
//
// Geprüft wird die Datei als Text: Ein YAML-Parser wäre eine Abhängigkeit für
// eine Handvoll Zeilen. Was hier fehlt, fällt beim ersten Tag auf — und dann
// ist es teuer genug, dass es vorher dastehen soll.
#[test]
fn release_workflow_runs_on_tag_and_publishes() {
    let path = workspace_root().join(".github/workflows/release.yml");
    let workflow = std::fs::read_to_string(&path).expect("release.yml lesbar");

    assert!(workflow.contains(r#"tags: ["v*"]"#), "kein Tag-Auslöser");
    assert!(
        workflow.contains("cargo build --release"),
        "kein Release-Bau"
    );
    assert!(
        workflow.contains("tools/package.sh"),
        "paketiert nicht mit dem geprüften Werkzeug"
    );
    for target in ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"] {
        assert!(workflow.contains(target), "Ziel fehlt: {target}");
    }
    assert!(
        workflow.contains("dpkg-deb --info"),
        "das .deb wird nirgends nachgeprüft"
    );
    assert!(
        workflow.contains("gh release upload"),
        "Artefakte werden nicht angehängt"
    );
    assert!(
        workflow.contains("permissions:") && workflow.contains("contents: write"),
        "ohne Schreibrecht am Release bricht das Hochladen ab"
    );

    // `gh release` braucht ein Git-Repository. Der publish-Job lädt nur
    // Artefakte; ohne eigenen Checkout bricht er mit "not a git repository"
    // ab. Genau das passierte im ersten Lauf, nachdem beide Paketjobs
    // erfolgreich waren — der Fehler kostete einen Tag.
    let publish = workflow
        .split("publish:")
        .nth(1)
        .expect("publish-Job fehlt");
    assert!(
        publish.contains("actions/checkout"),
        "publish-Job ohne checkout: gh release scheitert an fehlendem .git"
    );
    assert!(
        publish.contains("fetch-depth: 0"),
        "ohne Historie kann --generate-notes keine Notes bauen"
    );
}

// Die Release-Notes stehen im Repo (`docs/notes/release-v<version>.md`) und
// werden beim Tag aus der Datei genommen, nicht aus der Commit-Liste. Ohne
// diesen Test fällt es erst beim nächsten Tag auf — und dann ist der Text
// schon veröffentlicht.
//
// Geprüft wird wieder die Datei als Text, aus demselben Grund wie oben: Ein
// YAML-Parser wäre eine Abhängigkeit für eine Handvoll Zeilen.
//
// **Der Test füllt die Pfadvorlage aus dem Workflow aus**, statt nur zu prüfen,
// dass irgendwo `docs/notes` steht. Genau daran ist die erste Fassung
// gescheitert: Sie suchte `release-${TAG#v}.md` — ohne das `v` im Namen —, fand
// nichts, fiel auf die Commit-Liste zurück, und ein Test, der nur `docs/notes`
// prüfte, blieb grün. Der Fehler wurde erst beim ersten echten Tag sichtbar.
//
// release-zero-one-three AC-3: Derselbe Test prüft, dass zu jedem Release im
// Repo eine Notizdatei existiert, die nicht leer ist und ihre Version nennt —
// genau die Zusage, die der Workflow seit #60 nutzt.
//
// notes-path-fix AC-1: Der Test füllt die Pfadvorlage des Workflows aus und
// gleicht sie mit der Datei im Repo ab. Mit dem falschen Ausdruck
// `release-${TAG#v}.md` wird er rot — das war der Fehler bei v0.1.3.
//
// release-zero-one-four AC-6: dieselbe Prüfung für die Notiz dieses Releases.
#[test]
fn release_workflow_prefers_the_notes_in_the_repository() {
    let path = workspace_root().join(".github/workflows/release.yml");
    let workflow = std::fs::read_to_string(&path).expect("release.yml lesbar");

    assert!(
        workflow.contains("--notes-file"),
        "der Workflow nimmt keine Notizdatei"
    );
    // Der Rückfall bleibt: Fehlt die Datei, entsteht die automatische Liste.
    // Ein Release darf nicht daran scheitern, dass die Notiz noch fehlt.
    assert!(
        workflow.contains("--generate-notes"),
        "ohne Rückfall scheitert ein Tag, dessen Notiz noch fehlt"
    );

    // Die Vorlage aus dem Workflow nehmen und wie die Shell ausfüllen. Weicht
    // sie von den Dateinamen im Repo ab, findet der Workflow nichts — und der
    // Rückfall tritt ein, ohne dass etwas rot wird. Deshalb hier der Abgleich.
    let template = workflow
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("notes_file=")
                .map(|value| value.trim().trim_matches('"').to_owned())
        })
        .expect("der Workflow setzt keinen Notizpfad");

    let version = workspace_version_from_manifest();
    let expected = expand_notes_path(&template, &version);
    assert!(
        workspace_root().join(&expected).is_file(),
        "der Workflow erwartet {expected} — diese Datei gibt es nicht.\n\
         Vorlage: {template}"
    );

    // Zu jedem Release im Repo gehoert eine nicht-leere Notizdatei mit
    // Versionsnummer im Namen. Die Pruefung zählt die Dateien auf, statt
    // Versionen aufzuzählen: Dann gilt sie auch für die nächste.
    let directory = workspace_root().join("docs/notes");
    let mut found = 0;
    for entry in std::fs::read_dir(&directory).expect("docs/notes lesbar") {
        let entry = entry.expect("Eintrag");
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(version) = name
            .strip_prefix("release-v")
            .and_then(|rest| rest.strip_suffix(".md"))
        else {
            continue;
        };
        let body = std::fs::read_to_string(entry.path()).expect("Notiz lesbar");
        assert!(!body.trim().is_empty(), "Notiz für {version} ist leer");
        assert!(
            body.contains(version),
            "Notiz für {version} nennt ihre Version nicht"
        );
        found += 1;
    }
    assert!(found >= 3, "zu wenige Notizdateien im Repo: {found}");
}

/// Die Version aus `[workspace.package]` in `Cargo.toml`.
fn workspace_version_from_manifest() -> String {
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

/// Füllt die Pfadvorlage des Workflows aus, wie die Shell es täte.
///
/// `TAG` ist der Tag-Name (`v0.1.3`); `${TAG#v}` ist derselbe ohne führendes
/// `v`. Mehr Ersetzungen kennt die Vorlage nicht.
fn expand_notes_path(template: &str, version: &str) -> String {
    template
        .replace("${TAG#v}", version)
        .replace("${TAG}", &format!("v{version}"))
}

// cli-clean-code-ci AC-5: `tools/package.sh` läuft mit `set -euo pipefail` und
// meldet fehlende Optionswerte klar über `die` statt stillem Abbruch.
#[cfg(unix)]
#[test]
fn package_script_uses_pipefail_and_rejects_dangling_flag() {
    let script_path = workspace_root().join("tools/package.sh");
    let script = std::fs::read_to_string(&script_path).expect("package.sh lesbar");
    assert!(
        script.contains("set -euo pipefail"),
        "tools/package.sh muss `set -euo pipefail` setzen"
    );

    let output = Command::new(&script_path)
        .arg("--binary")
        .output()
        .expect("package.sh ausführbar");
    assert_eq!(output.status.code(), Some(2), "Exit-Code 2 erwartet");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--binary verlangt einen Wert"),
        "klare Fehlermeldung erwartet, war: {stderr}"
    );
}

// cli-clean-code-ci AC-6: `.github/workflows/release.yml` gewährt auf
// Workflow-Ebene nur `contents: read`, vergibt `contents: write` nur im
// `publish`-Job, nutzt `env:` statt Shell-Interpolation und prüft/extrahiert
// `SHA256SUMS` ohne Fehlermaskierung.
#[test]
fn release_workflow_scopes_permissions_and_avoids_shell_interpolation() {
    let workflow = std::fs::read_to_string(workspace_root().join(".github/workflows/release.yml"))
        .expect("release.yml lesbar");

    let (header, rest) = workflow.split_once("\njobs:").expect("jobs:-Abschnitt");
    assert!(
        header.contains("contents: read"),
        "Workflow-Ebene muss `contents: read` setzen"
    );
    assert!(
        !header.contains("contents: write"),
        "Workflow-Ebene darf kein globales `contents: write` vergeben"
    );

    let (_, publish) = rest.split_once("\n  publish:").expect("publish-Job");
    assert!(
        publish.contains("contents: write"),
        "publish-Job braucht `contents: write`"
    );

    assert!(
        !workflow.contains("--version \"${{") && !workflow.contains("--target \"${{"),
        "Paketieren darf keine `${{ ... }}`-Ausdrücke direkt in der Shell interpolieren"
    );
    assert!(
        !workflow.contains("version=\"${{") && !workflow.contains("-${{ matrix.target }}.tar.gz"),
        "Homebrew-Schritt darf keine `${{ ... }}`-Ausdrücke direkt in der Shell interpolieren"
    );
    assert!(
        !workflow.contains("2>/dev/null || sha256sum"),
        "Prüfsummenprüfung darf Fehler nicht über `2>/dev/null ||` verdecken"
    );
    assert!(
        workflow.contains("awk -v target=\"$archive\""),
        "Homebrew-SHA muss gezielt für das jeweilige Archiv aus SHA256SUMS gelesen werden"
    );
}
