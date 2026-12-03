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

// wasm-sandbox-hardening AC-1: `WasmFormatter` und `WasmClusterer` prüfen die
// Schnittstelle beim Laden statisch über `InstancePre` ohne Gast-Speicher mit
// `usize::MAX` oder `PROBE_FUEL` freizugeben.
#[test]
fn load_validates_interface_statically_without_unbounded_probe() {
    let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"))
        .expect("adapter-plugin/src/lib.rs lesbar");
    assert!(
        !source.contains("PROBE_FUEL"),
        "unbegrenztes PROBE_FUEL darf nicht mehr im Host stehen"
    );
    assert!(
        !source.contains("build_store(&self.engine, PROBE_FUEL"),
        "keine unbegrenzte Probe-Instanziierung"
    );

    // Ein kleines Speicherlimit (1 MiB) lässt die statische Schnittstellenprüfung
    // bestehen und greift erst beim Ausführen.
    let formatter =
        WasmFormatter::with_limits(fixture("export-csv.wasm"), 100_000_000, 1).expect("geladen");
    assert!(formatter.format(&document()).is_err());

    // Eine fremde ABI wird weiterhin sofort beim Laden statisch abgelehnt.
    assert!(WasmFormatter::load(fixture("foreign-abi.wasm")).is_err());
}

// wasm-sandbox-hardening AC-4: Übergroße `.wasm`-Dateien (über `MAX_PLUGIN_BYTES`)
// sowie Verzeichnisse werden vor dem Einlesen abgelehnt.
#[test]
fn oversized_plugin_file_is_rejected_before_reading() {
    let directory = tempfile::tempdir().expect("Verzeichnis");
    let huge = directory.path().join("huge.wasm");
    let file = std::fs::File::create(&huge).expect("Datei anlegen");
    file.set_len(photopersons_adapter_plugin::MAX_PLUGIN_BYTES + 1)
        .expect("Sparse-Größe setzen");
    drop(file);

    let error = WasmFormatter::load(&huge).expect_err("übergroße Datei muss abgelehnt werden");
    let message = error.to_string();
    assert!(
        message.contains("überschreitet das Limit"),
        "Größenlimit fehlt in Meldung: {message}"
    );

    let dir_error =
        WasmFormatter::load(directory.path()).expect_err("Verzeichnis muss abgelehnt werden");
    assert!(
        dir_error.to_string().contains("keine reguläre Datei"),
        "unerwartete Meldung für Verzeichnis: {dir_error}"
    );
}

// wasm-sandbox-hardening AC-6: Das CSV-Export-Plugin entschärft führende
// Formelzeichen (`=`, `+`, `-`, `@`, `\t`, `\r`) gegen CSV-Formula-Injection.
#[test]
fn csv_export_neutralizes_formula_injection() {
    let formatter = WasmFormatter::load(fixture("export-csv.wasm")).expect("geladen");
    let doc = ExportDocument::from_persons(vec![
        ExportPerson {
            id: PersonId::new(1),
            name: PersonName::parse("=cmd|' /C calc'!A0").expect("Name"),
            faces: 1,
            photos: vec![ExportPhoto {
                id: PhotoId::new(10),
                paths: vec!["+HYPERLINK(\"http://example.test\")".to_owned()],
            }],
        },
        ExportPerson {
            id: PersonId::new(2),
            name: PersonName::parse("-1+1").expect("Name"),
            faces: 1,
            photos: vec![ExportPhoto {
                id: PhotoId::new(11),
                paths: vec!["@SUM(A1:A2)".to_owned()],
            }],
        },
        ExportPerson {
            id: PersonId::new(3),
            name: PersonName::parse("Anna").expect("Name"),
            faces: 1,
            photos: vec![ExportPhoto {
                id: PhotoId::new(12),
                paths: vec!["/normal/bild.jpg".to_owned()],
            }],
        },
    ]);

    let csv = formatter.format(&doc).expect("CSV");
    assert!(csv.contains("\"'=cmd|' /C calc'!A0\""), "{csv}");
    assert!(
        csv.contains("\"'+HYPERLINK(\"\"http://example.test\"\")\""),
        "{csv}"
    );
    assert!(csv.contains("\"'-1+1\""), "{csv}");
    assert!(csv.contains("\"'@SUM(A1:A2)\""), "{csv}");
    assert!(csv.contains("3,\"Anna\",1,1,\"/normal/bild.jpg\""), "{csv}");
}
