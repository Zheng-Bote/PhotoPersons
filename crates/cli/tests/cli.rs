//! Integrationstests des CLI: Aufruf als echter Prozess.
//!
//! Die Tests prüfen das Verhalten, das ein Benutzer sieht — Exit-Code, stdout
//! und stderr —, nicht die Interna der Argumentverarbeitung.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_photopersons"))
        .args(args)
        .output()
        .expect("photopersons ausführbar")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

// workspace-scaffold AC-1: Der Workspace baut und das CLI-Binary läuft; die
// Version stammt aus dem Workspace-Paket.
#[test]
fn version_is_reported() {
    let output = run(&["--version"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.contains(concat!("photopersons ", env!("CARGO_PKG_VERSION"))),
        "{text}"
    );
}

// workspace-scaffold AC-4: Ein Lauf ohne Datei nutzt die Defaults und meldet
// Backend, Verfahren und EXIF-Zustand.
#[test]
fn defaults_are_reported() {
    let output = run(&[]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("Backend auto"), "{text}");
    assert!(text.contains("Clustering hdbscan"), "{text}");
    assert!(text.contains("EXIF aus"), "{text}");
}

// workspace-scaffold AC-4: Ein unbekannter Befehl endet mit Fehlercode und
// einer Meldung, die den gültigen Aufruf zeigt.
#[test]
fn unknown_command_fails_with_usage() {
    let output = run(&["frobnicate"]);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("Usage"), "{message}");
    assert!(message.contains("photopersons"), "{message}");
}

// workspace-scaffold AC-4: `--config` überschreibt den Standardpfad; eine
// fehlende Datei wird gemeldet, nicht stillschweigend ignoriert.
#[test]
fn missing_config_file_is_reported() {
    let output = run(&["--config", "/gibt/es/nicht/photopersons.toml"]);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message.contains("/gibt/es/nicht/photopersons.toml"),
        "{message}"
    );
}

// workspace-scaffold AC-4: Eine gültige Konfigurationsdatei wird wirksam.
#[test]
fn config_file_overrides_defaults() {
    let path = std::env::temp_dir().join(format!("photopersons-cli-{}.toml", std::process::id()));
    std::fs::write(
        &path,
        "[inference]\nbackend = \"cpu\"\n\n[metadata]\nenable_exif = true\n",
    )
    .expect("Testkonfiguration schreiben");

    let output = run(&["--config", path.to_str().expect("Pfad als Text")]);
    let _ = std::fs::remove_file(&path);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("Backend cpu"), "{text}");
    assert!(text.contains("EXIF an"), "{text}");
}

// workspace-scaffold AC-5: Logs gehen nach stderr; Text ist Standard, JSON ist
// auf Wunsch eine maschinenlesbare Zeile. stdout bleibt für Ergebnisse frei.
#[test]
fn log_format_switches_between_text_and_json() {
    let text_run = run(&[]);
    let text = stderr(&text_run);
    assert!(text.contains("anwendungskontext bereit"), "{text}");
    assert!(!text.trim_start().starts_with('{'), "{text}");

    let json_run = run(&["--log-format", "json"]);
    assert!(json_run.status.success(), "{}", stderr(&json_run));
    let json = stderr(&json_run);
    let line = json
        .lines()
        .find(|line| !line.trim().is_empty())
        .expect("Logzeile");
    assert!(line.starts_with('{') && line.ends_with('}'), "{line}");
    assert!(line.contains("\"level\":\"INFO\""), "{line}");
}

// workspace-scaffold AC-5: Das Log nennt keine Personendaten. Der Lauf über
// einen Pfad mit Personennamen zeigt, dass der Pfad nicht im Log landet.
#[test]
fn log_does_not_leak_person_data() {
    let path = std::env::temp_dir().join("Alice-Mustermann-2024.toml");
    std::fs::write(&path, "[metadata]\nenable_exif = false\n").expect("Testkonfiguration");

    let output = run(&["--config", path.to_str().expect("Pfad als Text")]);
    let _ = std::fs::remove_file(&path);

    let log = stderr(&output);
    assert!(!log.contains("Alice"), "{log}");
    assert!(!log.contains("Mustermann"), "{log}");
}

/// Legt eine Konfiguration auf eine frische Datenbank in einem Temp-Verzeichnis.
fn empty_bestand() -> (tempfile::TempDir, String) {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let database = directory.path().join("bestand.sqlite");
    let config = directory.path().join("photopersons.toml");
    std::fs::write(
        &config,
        format!("[database]\npath = \"{}\"\n", database.display()),
    )
    .expect("Testkonfiguration schreiben");
    (directory, config.display().to_string())
}

// person-assignment AC-6: Ohne benannte Personen meldet `persons` das ausdrücklich,
// statt eine leere Tabelle mit Kopfzeile zu drucken.
#[test]
fn persons_on_empty_bestand_says_so() {
    let (_directory, config) = empty_bestand();
    let output = run(&["--config", &config, "persons"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("keine personen benannt"));
}

// person-assignment AC-2: Eine unbekannte Gruppenkennung wird mit der Kennung im
// Text abgelehnt — über den ganzen Weg vom Argument bis zur Meldung.
#[test]
fn assign_cluster_unknown_group_names_the_id() {
    let (_directory, config) = empty_bestand();
    let output = run(&["--config", &config, "assign-cluster", "42", "Anna"]);

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message.contains("Die Gruppe 42 gibt es nicht."),
        "{message}"
    );
}

// person-assignment AC-2: Ein leerer Name wird abgelehnt, ohne den Bestand zu
// verändern.
#[test]
fn assign_cluster_rejects_blank_name() {
    let (_directory, config) = empty_bestand();
    let output = run(&["--config", &config, "assign-cluster", "1", "   "]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("Personenname ist leer"));

    let persons = run(&["--config", &config, "persons"]);
    assert!(stdout(&persons).contains("keine personen benannt"));
}

// face-recognition AC-8: Ohne Gesichter meldet `recognize` lauter Nullen, statt
// zu schweigen oder zu scheitern.
#[test]
fn recognize_on_empty_bestand_reports_zeros() {
    let (_directory, config) = empty_bestand();
    let output = run(&["--config", &config, "recognize"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("betrachtet:   0"), "{text}");
    assert!(text.contains("zugeordnet:   0"), "{text}");
    assert!(text.contains("mehrdeutig:   0"), "{text}");
    assert!(text.contains("unbekannt:    0"), "{text}");
    assert!(text.contains("übersprungen: 0"), "{text}");
}

// export AC-1: Ein nicht vorhandenes Elternverzeichnis wird mit dem Pfad
// abgelehnt — und nicht angelegt.
#[test]
fn export_rejects_missing_directory() {
    let (directory, config) = empty_bestand();
    let target = directory.path().join("gibt-es-nicht").join("bestand.json");

    let output = run(&[
        "--config",
        &config,
        "export",
        target.to_str().expect("Pfad"),
    ]);

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("gibt-es-nicht"), "{message}");
    assert!(
        !target.parent().expect("Eltern").exists(),
        "kein Verzeichnis angelegt"
    );
}

// export AC-1: Ein gültiger Pfad wird geschrieben; die Datei ist lesbar und
// enthält das Dokument.
#[test]
fn export_writes_the_file() {
    let (directory, config) = empty_bestand();
    let target = directory.path().join("bestand.json");

    let output = run(&[
        "--config",
        &config,
        "export",
        target.to_str().expect("Pfad"),
    ]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = std::fs::read_to_string(&target).expect("Datei lesbar");
    assert!(text.starts_with('{'), "{text}");
    assert!(text.contains("\"version\": 1"), "{text}");
    assert!(text.ends_with('\n'), "abschließender Zeilenumbruch");
}

// export AC-7: Ein zweiter Export ersetzt die Datei vollständig.
#[test]
fn second_export_replaces_the_file() {
    let (directory, config) = empty_bestand();
    let target = directory.path().join("bestand.json");
    // Reste eines vorigen Laufs, die nicht überleben dürfen.
    std::fs::write(&target, "{\"alt\": \"inhalt\", \"version\": 1}").expect("Vorbesetzung");

    let output = run(&[
        "--config",
        &config,
        "export",
        target.to_str().expect("Pfad"),
    ]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = std::fs::read_to_string(&target).expect("Datei lesbar");
    assert!(!text.contains("alt"), "kein Rest: {text}");
    assert!(text.contains("\"persons\": []"), "{text}");
}

// export AC-3: Zwei Aufrufe auf denselben Bestand ergeben dieselbe Datei.
#[test]
fn exports_are_reproducible() {
    let (directory, config) = empty_bestand();
    let first = directory.path().join("eins.json");
    let second = directory.path().join("zwei.json");

    for target in [&first, &second] {
        let output = run(&[
            "--config",
            &config,
            "export",
            target.to_str().expect("Pfad"),
        ]);
        assert!(output.status.success(), "{}", stderr(&output));
    }

    assert_eq!(
        std::fs::read(&first).expect("eins"),
        std::fs::read(&second).expect("zwei"),
        "bytegleich"
    );
}

/// Pfad zu einer Plugin-Fixture, unabhängig vom Arbeitsverzeichnis.
fn fixture(name: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("adapter-plugin")
        .join("fixtures")
        .join(name)
        .display()
        .to_string()
}

/// Konfiguration mit einem Ausgabe-Plugin auf eine frische Datenbank.
fn bestand_mit_plugin(directory: &tempfile::TempDir, plugin: &str) -> String {
    let database = directory.path().join("bestand.sqlite");
    let config = directory.path().join("photopersons.toml");
    std::fs::write(
        &config,
        format!(
            "[database]\npath = \"{}\"\n\n[plugins]\nexport = \"{plugin}\"\n",
            database.display()
        ),
    )
    .expect("Testkonfiguration schreiben");
    config.display().to_string()
}

// plugin-system AC-1: Ein gültiges Plugin aus der Konfiguration liefert die
// Ausgabe; ohne Eintrag entsteht weiter JSON.
#[test]
fn export_with_plugin_writes_csv() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let config = bestand_mit_plugin(&directory, &fixture("export-csv.wasm"));
    let target = directory.path().join("bestand.csv");

    let output = run(&[
        "--config",
        &config,
        "export",
        target.to_str().expect("Pfad"),
    ]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = std::fs::read_to_string(&target).expect("Datei lesbar");
    assert_eq!(text.trim(), "keine personen benannt");

    // Ohne Plugin-Eintrag bleibt es beim eingebauten JSON.
    let (_directory, plain) = empty_bestand();
    let json_target = std::path::Path::new(&plain).with_file_name("plain.json");
    let output = run(&[
        "--config",
        &plain,
        "export",
        json_target.to_str().expect("Pfad"),
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    let json = std::fs::read_to_string(&json_target).expect("JSON lesbar");
    assert!(json.contains("\"version\": 1"), "{json}");
}

// plugin-system AC-4: Meldet das Plugin einen Fehler, endet der Befehl mit
// dieser Meldung — und die Zieldatei entsteht nicht.
#[test]
fn export_with_failing_plugin_writes_nothing() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let config = bestand_mit_plugin(&directory, &fixture("export-fs.wasm"));
    let target = directory.path().join("bestand.txt");

    let output = run(&[
        "--config",
        &config,
        "export",
        target.to_str().expect("Pfad"),
    ]);

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message.contains("Dateizugriff verweigert"),
        "die Meldung des Plugins fehlt: {message}"
    );
    assert!(!target.exists(), "die Zieldatei entstand trotz Fehler");
}

// plugin-system AC-2: Ein fehlendes Plugin wird mit dem Pfad abgelehnt, bevor
// der Export beginnt.
#[test]
fn missing_plugin_names_the_path() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let config = bestand_mit_plugin(&directory, "/gibt/es/nicht/plugin.wasm");
    let target = directory.path().join("bestand.json");

    let output = run(&[
        "--config",
        &config,
        "export",
        target.to_str().expect("Pfad"),
    ]);

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("/gibt/es/nicht/plugin.wasm"), "{message}");
    assert!(!target.exists());
}

// release-zero-one-two AC-3: Die Hilfe zu `export` behauptet nicht mehr, die
// Ausgabe sei immer JSON — und das ausgelieferte Binary trägt diesen Text.
//
// Vorher stand hier `plugin-system AC-1`. Das war falsch: AC-1 des
// Plugin-Systems verlangt, dass eine gültige Komponente geladen wird und ohne
// Konfiguration JSON entsteht. Dafür stehen die Tests in `adapter-plugin`
// (`host.rs`) und weiter oben in dieser Datei. Ein Hilfetext-Test belegt das
// nicht; die Kennung war der Versuch, einen Test ohne Kriterium unterzubringen.
#[test]
fn export_help_does_not_promise_json_only() {
    let output = run(&["export", "--help"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let help = stdout(&output);

    assert!(
        !help.contains("Schreibt den Bestand als JSON"),
        "die Hilfe behauptet weiter nur JSON: {help}"
    );
    assert!(
        help.contains("Plugin"),
        "die Hilfe nennt die konfigurierbare Ausgabe nicht: {help}"
    );
}

/// Konfiguration mit Datenbank und optionalem Clustering-Plugin.
fn bestand_mit_clustering(directory: &tempfile::TempDir, plugin: Option<&str>) -> String {
    let database = directory.path().join("bestand.sqlite");
    let config = directory.path().join("photopersons.toml");
    let plugins = plugin.map_or_else(String::new, |path| {
        format!("\n[plugins]\nclustering = \"{path}\"\n")
    });
    std::fs::write(
        &config,
        format!("[database]\npath = \"{}\"\n{plugins}", database.display()),
    )
    .expect("Testkonfiguration schreiben");
    config.display().to_string()
}

// clustering-plugin AC-5: Ohne `[plugins] clustering` läuft der eingebaute Weg —
// der Befehl gelingt und nennt das Verfahren wie bisher.
#[test]
fn cluster_without_plugin_reports_method() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let config = bestand_mit_clustering(&directory, None);

    let output = run(&["--config", &config, "cluster"]);
    assert!(output.status.success(), "{}", stderr(&output));

    let text = stdout(&output);
    assert!(text.contains("gesichter:"), "{text}");
    assert!(text.contains("verfahren:"), "{text}");
}

// clustering-plugin AC-5: Ein konfiguriertes, aber fehlendes Plugin wird beim
// Gruppieren gemeldet — mit Pfad, nicht mit einer leeren Zusammenfassung.
#[test]
fn missing_clustering_plugin_names_the_path() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let config = bestand_mit_clustering(&directory, Some("/gibt/es/nicht/cluster.wasm"));

    let output = run(&["--config", &config, "cluster"]);
    assert!(!output.status.success(), "{}", stdout(&output));

    let message = stderr(&output);
    assert!(message.contains("/gibt/es/nicht/cluster.wasm"), "{message}");
}

// recognize-dry-run AC-2: Der Probelauf wird in der Ausgabe angekündigt — und der
// echte Lauf trägt die Zeile nicht. Beide Richtungen, sonst wäre nur die halbe
// Zusage geprüft: Ein Wort, das immer erscheint, kennzeichnet nichts.
#[test]
fn dry_run_is_announced() {
    let (_directory, config) = empty_bestand();

    let dry = run(&["--config", &config, "recognize", "--dry-run"]);
    assert!(dry.status.success(), "{}", stderr(&dry));
    let text = stdout(&dry);
    assert!(
        text.contains("probelauf:"),
        "Probelauf nicht angekündigt: {text}"
    );
    assert!(text.contains("nichts geschrieben"), "{text}");
    // Auch ohne einen einzigen Treffer steht die Zeile da.
    assert!(text.contains("zugeordnet:   0"), "{text}");

    let real = run(&["--config", &config, "recognize"]);
    assert!(real.status.success(), "{}", stderr(&real));
    let text = stdout(&real);
    assert!(
        !text.contains("probelauf:"),
        "der echte Lauf behauptet einen Probelauf: {text}"
    );
}

// cli-security-hardening AC-6: Export schreibt atomar ohne zurückbleibende
// Tempdateien und lehnt einen Symlink als Ziel ab, ohne das Ziel zu verändern.
#[cfg(unix)]
#[test]
fn export_writes_atomically_and_rejects_symlinks() {
    use std::os::unix::fs::symlink;

    let (directory, config) = empty_bestand();
    let victim = directory.path().join("geschuetzt.txt");
    std::fs::write(&victim, "unberührt").expect("Zieldatei");
    let link = directory.path().join("export-link.json");
    symlink(&victim, &link).expect("Symlink");

    let rejected = run(&["--config", &config, "export", link.to_str().expect("Pfad")]);
    assert!(
        !rejected.status.success(),
        "Symlink-Export muss abgelehnt werden"
    );
    assert_eq!(
        std::fs::read_to_string(&victim).expect("lesen"),
        "unberührt",
        "Symlink-Ziel darf nicht verändert werden"
    );

    let real_target = directory.path().join("atomar.json");
    let ok = run(&[
        "--config",
        &config,
        "export",
        real_target.to_str().expect("Pfad"),
    ]);
    assert!(ok.status.success(), "{}", stderr(&ok));
    assert!(real_target.is_file());

    let leftover_temps: Vec<_> = std::fs::read_dir(directory.path())
        .expect("dir")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
        .collect();
    assert!(
        leftover_temps.is_empty(),
        "temporäre Dateien blieben liegen: {leftover_temps:?}"
    );
}
