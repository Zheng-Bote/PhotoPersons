//! Tests des Plugin-Hosts gegen echte Komponenten.
//!
//! Die Fixtures sind gebaute Gäste, kein Ersatz: Der Host wird gegen dasselbe
//! Wasmtime und dieselben Grenzen geprüft, die im Betrieb laufen. Wie sie
//! entstehen, steht in `plugins/*/`; der Rebuild-Befehl in `plugins/README.md`.

use std::path::{Path, PathBuf};

use photopersons_adapter_plugin::WasmFormatter;
use photopersons_domain::{
    ExportDocument, ExportFormatter, ExportPerson, ExportPhoto, FormatError, PersonId, PersonName,
    PhotoId,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

fn document() -> ExportDocument {
    ExportDocument::from_persons(vec![
        ExportPerson {
            id: PersonId::new(1),
            name: PersonName::parse("Anna").expect("Name"),
            faces: 2,
            photos: vec![ExportPhoto {
                id: PhotoId::new(7),
                paths: vec!["/a.jpg".to_owned(), "/b.jpg".to_owned()],
            }],
        },
        ExportPerson {
            id: PersonId::new(2),
            name: PersonName::parse("Bernd").expect("Name"),
            faces: 1,
            photos: Vec::new(),
        },
    ])
}

// plugin-system AC-1: Eine gültige Komponente wird geladen und liefert Ausgabe.
#[test]
fn valid_component_is_used() {
    let formatter = WasmFormatter::load(fixture("export-csv.wasm")).expect("geladen");
    assert!(formatter.path().ends_with("export-csv.wasm"));
}

// plugin-system AC-3: Das Dokument kommt vollständig beim Plugin an — Namen,
// Gesichterzahl, Fotos mit beiden Pfaden.
#[test]
fn document_reaches_the_plugin() {
    let formatter = WasmFormatter::load(fixture("export-csv.wasm")).expect("geladen");
    let text = formatter.format(&document()).expect("Ausgabe");

    assert!(
        text.starts_with("id,name,gesichter,fotos,pfade\n"),
        "{text}"
    );
    assert!(text.contains("1,\"Anna\",2,1,\"/a.jpg;/b.jpg\""), "{text}");
    assert!(text.contains("2,\"Bernd\",1,0,"), "{text}");
}

// plugin-system AC-8: Das Beispiel-Plugin erzeugt CSV mit Kopfzeile und einer
// Zeile je Person.
#[test]
fn example_plugin_writes_csv() {
    let formatter = WasmFormatter::load(fixture("export-csv.wasm")).expect("geladen");
    let text = formatter.format(&document()).expect("Ausgabe");

    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "Kopfzeile und zwei Personen: {text}");
    assert!(lines[0].starts_with("id,name"), "{text}");
}

// plugin-system AC-8: Ein leerer Bestand ergibt einen verständlichen Satz, keine
// Kopfzeile ohne Zeilen.
#[test]
fn empty_document_is_explained() {
    let formatter = WasmFormatter::load(fixture("export-csv.wasm")).expect("geladen");
    let text = formatter
        .format(&ExportDocument::from_persons(Vec::new()))
        .expect("Ausgabe");
    assert_eq!(text.trim(), "keine personen benannt");
}

// plugin-system AC-2: Ein fehlender Pfad wird mit dem Pfad in der Meldung
// abgelehnt.
#[test]
fn missing_file_names_the_path() {
    let path = fixture("gibt-es-nicht.wasm");
    let error = WasmFormatter::load(&path).expect_err("fehlt");
    let message = error.to_string();
    assert!(message.contains("gibt-es-nicht.wasm"), "{message}");
    assert!(message.contains("nicht lesen"), "{message}");
}

// plugin-system AC-2: Eine Datei, die keine Komponente ist, wird als solche
// gemeldet — nicht als Leseproblem.
#[test]
fn not_a_component_names_the_path() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let path = directory.path().join("kein-plugin.wasm");
    std::fs::write(&path, b"das ist kein wasm").expect("Datei");

    let error = WasmFormatter::load(&path).expect_err("keine Komponente");
    let message = error.to_string();
    assert!(message.contains("kein-plugin.wasm"), "{message}");
    assert!(
        message.contains("keine WebAssembly-Komponente"),
        "{message}"
    );
}

// plugin-system AC-2: Eine gültige Komponente mit fremder Schnittstelle wird
// abgelehnt, und die Meldung nennt die erwartete ABI.
#[test]
fn foreign_package_names_the_path() {
    let error = WasmFormatter::load(fixture("foreign-abi.wasm")).expect_err("fremde ABI");
    let message = error.to_string();
    assert!(message.contains("foreign-abi.wasm"), "{message}");
    assert!(
        message.contains("photopersons:formatter@0.1.0"),
        "{message}"
    );
}

// plugin-system AC-4: Ein Plugin, das einen Fehler meldet, gibt seine Meldung
// weiter — nicht eine allgemeine.
#[test]
fn plugin_error_is_passed_through() {
    let formatter = WasmFormatter::load(fixture("export-fs.wasm")).expect("geladen");
    let error = formatter.format(&document()).expect_err("Plugin scheitert");

    match error {
        FormatError::Failed(message) => {
            assert!(
                message.contains("Dateizugriff verweigert"),
                "die Meldung des Plugins fehlt: {message}"
            );
        }
    }
}

// plugin-system AC-7: Ein Plugin kann nicht auf das Dateisystem zugreifen. Der
// Gast versucht zu schreiben; es darf nicht gelingen, und der Host darf das
// nicht als Erfolg mit leerem Inhalt melden.
#[test]
fn filesystem_access_fails() {
    let probe = Path::new("/tmp/photopersons-plugin-probe.txt");
    let _ = std::fs::remove_file(probe);

    let formatter = WasmFormatter::load(fixture("export-fs.wasm")).expect("geladen");
    let result = formatter.format(&document());

    assert!(
        result.is_err(),
        "der Gast hätte schreiben können — die Sandbox ist offen"
    );
    assert!(
        !probe.exists(),
        "die Datei wurde geschrieben; der Gast hatte Dateizugriff"
    );
}

// plugin-system AC-5: Ein Fuel-Limit bricht den Lauf ab, und die Meldung nennt
// das Limit.
#[test]
fn fuel_limit_stops_the_plugin() {
    // Ein Fuel, das für das Laden reicht, aber nicht für den Aufruf.
    let formatter =
        WasmFormatter::with_limits(fixture("export-csv.wasm"), 1_000, 64).expect("geladen");
    let error = formatter.format(&document()).expect_err("Limit greift");
    let message = error.to_string();
    assert!(message.contains("Fuel-Limit"), "{message}");
    assert!(
        message.contains("1000"),
        "das Limit fehlt in der Meldung: {message}"
    );
}

// plugin-system AC-6: Ein Speicherlimit bricht den Lauf ab, und die Meldung
// nennt das Limit.
#[test]
fn memory_limit_stops_the_plugin() {
    // 1 MiB reicht nicht für eine Instanz mit std.
    let formatter =
        WasmFormatter::with_limits(fixture("export-csv.wasm"), 100_000_000, 1).expect("geladen");
    let error = formatter.format(&document()).expect_err("Limit greift");
    let message = error.to_string();
    assert!(
        message.to_lowercase().contains("speicherlimit"),
        "das Limit fehlt in der Meldung: {message}"
    );
}

// plugin-system AC-8: Der Weg zur Fixture ist dokumentiert — Ziel, Bau, Kopieren.
// Ohne das wäre die eingecheckte Komponente ein Binary ohne Herkunft.
#[test]
fn rebuild_is_documented() {
    let readme = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/README.md"),
    )
    .expect("plugins/README.md");

    for required in [
        "wasm32-wasip2",
        "cargo build --target wasm32-wasip2 --release",
        "crates/adapter-plugin/fixtures/export-csv.wasm",
        "wit/formatter.wit",
    ] {
        assert!(readme.contains(required), "im README fehlt: {required}");
    }
}
