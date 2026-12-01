//! Grenzen je Plugin-Kategorie (ADR 0002).
//!
//! Zwei Ebenen: Die Auflösung in der Konfiguration und die Wirkung im Host.
//! Beides wird geprüft, weil dazwischen eine Zeile im CLI liegt — und genau
//! dort verschwindet ein Fehler gern unbemerkt.

use std::path::{Path, PathBuf};

use photopersons_adapter_plugin::WasmFormatter;
use photopersons_cli::plugin_limits;
use photopersons_domain::{
    ExportDocument, ExportFormatter, ExportPerson, ExportPhoto, PersonId, PersonName, PhotoId,
};
use photopersons_infrastructure::Category;
use photopersons_infrastructure::config::Config;

/// Lädt eine Konfiguration aus TOML-Text.
fn config(raw: &str) -> Config {
    Config::from_toml_str(raw, Path::new("test.toml")).expect("Konfiguration muss laden")
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../adapter-plugin/fixtures")
        .join(name)
}

fn document() -> ExportDocument {
    ExportDocument::from_persons(vec![ExportPerson {
        id: PersonId::new(1),
        name: PersonName::parse("Anna").expect("Name"),
        faces: 1,
        photos: vec![ExportPhoto {
            id: PhotoId::new(7),
            paths: vec!["/a.jpg".to_owned()],
        }],
    }])
}

// plugin-limits AC-1: Ist [plugins.limits.<kategorie>] gesetzt, benutzt diese
// Kategorie den Wert; sonst gilt der gemeinsame aus [plugins].
#[test]
fn category_limit_wins_over_the_shared_one() {
    let config = config(
        r"
[plugins]
fuel = 100
memory_mb = 10

[plugins.limits.clustering]
fuel = 200
memory_mb = 20
",
    );

    assert_eq!(
        config.plugins.fuel_for(Category::Clustering),
        200,
        "die Kategorie muss ihren eigenen Wert bekommen"
    );
    assert_eq!(config.plugins.memory_mb_for(Category::Clustering), 20);
    assert_eq!(
        config.plugins.fuel_for(Category::Export),
        100,
        "eine Kategorie ohne Eintrag fällt auf den gemeinsamen Wert zurück"
    );
    assert_eq!(config.plugins.memory_mb_for(Category::Embedding), 10);
}

// plugin-limits AC-2: fuel und memory_mb sind je Kategorie unabhängig
// überschreibbar — ein gesetztes Feld gilt, das andere fällt zurück.
#[test]
fn fields_fall_back_independently() {
    let config = config(
        r"
[plugins]
fuel = 100
memory_mb = 10

[plugins.limits.embedding]
memory_mb = 2048
",
    );

    assert_eq!(
        config.plugins.memory_mb_for(Category::Embedding),
        2048,
        "der gesetzte Wert gilt"
    );
    assert_eq!(
        config.plugins.fuel_for(Category::Embedding),
        100,
        "das nicht gesetzte Feld fällt zurück"
    );
}

// plugin-limits AC-3: Ohne den Abschnitt [plugins.limits] verhält sich alles wie
// bisher; eine Konfiguration von vor diesem Feature lädt unverändert.
#[test]
fn old_configuration_stays_valid() {
    let config = config(
        r#"
[plugins]
clustering = "/pfad/zu/cluster-demo.wasm"
fuel = 1234
memory_mb = 56
"#,
    );

    for category in Category::ALL {
        assert_eq!(config.plugins.fuel_for(category), 1234);
        assert_eq!(config.plugins.memory_mb_for(category), 56);
    }
}

// plugin-limits AC-4: Ein Wert von null in einer Kategorie ist ein
// Konfigurationsfehler, der Kategorie und Feld nennt.
#[test]
fn zero_limit_names_category_and_field() {
    let fuel = Config::from_toml_str(
        r#"
[plugins]
export = "/pfad/zur/komponente.wasm"

[plugins.limits.export]
fuel = 0
"#,
        Path::new("test.toml"),
    )
    .expect_err("null Fuel ist keine Grenze");
    let text = fuel.to_string();
    assert!(
        text.contains("plugins.limits.export.fuel"),
        "Feld und Kategorie fehlen in der Meldung: {text}"
    );

    let memory = Config::from_toml_str(
        r#"
[plugins]
clustering = "/pfad/zur/komponente.wasm"

[plugins.limits.clustering]
memory_mb = 0
"#,
        Path::new("test.toml"),
    )
    .expect_err("null Speicher ist keine Grenze");
    let text = memory.to_string();
    assert!(
        text.contains("plugins.limits.clustering.memory_mb"),
        "Feld und Kategorie fehlen in der Meldung: {text}"
    );
}

// plugin-limits AC-5: Die Validierung greift auch, wenn nur [plugins] embedding
// gesetzt ist.
#[test]
fn validation_reaches_the_embedding_category() {
    let error = Config::from_toml_str(
        r#"
[plugins]
embedding = "/pfad/zur/komponente.wasm"
memory_mb = 0
"#,
        Path::new("test.toml"),
    )
    .expect_err("die Grenzprüfung muss auch für embedding greifen");

    assert!(
        error.to_string().contains("memory_mb"),
        "die Meldung nennt das Feld nicht: {error}"
    );
}

// plugin-limits AC-6: Die Meldung bei gerissener Grenze nennt die Grenze, die
// gerissen wurde, und ihren Wert — und zwar den aufgelösten, nicht den
// gemeinsamen.
#[test]
fn error_names_the_resolved_limit() {
    let path = fixture("export-csv.wasm");
    let config = config(&format!(
        r#"
[plugins]
export = "{}"
fuel = 100000000
memory_mb = 64

[plugins.limits.export]
# Reich für das Laden, zu knapp für den Aufruf.
fuel = 4242
"#,
        path.display()
    ));

    // Über dieselbe Funktion, die das CLI benutzt — nicht mit von Hand
    // gewählten Zahlen. Sonst prüfte der Test die Auflösung und die
    // Verdrahtung getrennt, und dazwischen läge genau die Zeile, die man
    // vergessen kann.
    let (fuel, memory_mb) = plugin_limits(&config, Category::Export);
    assert_eq!(fuel, 4242, "die Auflösung muss den eigenen Wert liefern");
    assert_eq!(memory_mb, 64, "der nicht gesetzte Wert fällt zurück");

    let formatter = WasmFormatter::with_limits(&path, fuel, memory_mb).expect("geladen");
    let error = formatter.format(&document()).expect_err("Limit greift");
    let message = error.to_string();
    assert!(
        message.contains("Fuel-Limit"),
        "die Meldung nennt die Grenze nicht: {message}"
    );
    assert!(
        message.contains("4242"),
        "die Meldung nennt den aufgelösten Wert nicht: {message}"
    );
    assert!(
        !message.contains("100000000"),
        "die Meldung nennt den gemeinsamen Wert statt des aufgelösten: {message}"
    );
}
