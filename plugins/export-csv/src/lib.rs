//! Beispiel-Plugin: gibt den Bestand als CSV aus.
//!
//! Es rechnet und sonst nichts: Es bekommt das Dokument als Wert und gibt eine
//! Zeichenkette zurück. Kein Dateizugriff, kein Netz, kein Bestand.
//!
//! Bauen:
//!     cd plugins/export-csv
//!     cargo build --target wasm32-wasip2 --release
//!     cp target/wasm32-wasip2/release/photopersons_plugin_export_csv.wasm \
//!        ../../crates/adapter-plugin/fixtures/export-csv.wasm

wit_bindgen::generate!({
    world: "formatter",
    path: "../../wit/formatter.wit",
});

struct Csv;

impl Guest for Csv {
    fn format(document: Document) -> Result<String, String> {
        if document.persons.is_empty() {
            // Eine Kopfzeile ohne Zeilen wäre eine Datei, die wie ein Fehler
            // aussieht. Ein Satz sagt, was los ist.
            return Ok("keine personen benannt\n".to_owned());
        }

        let mut out = String::from("id,name,gesichter,fotos,pfade\n");
        for person in &document.persons {
            // Pfade mit Semikolon verbunden: Ein Komma in einem Dateinamen
            // würde die Spalte zerreißen.
            let paths: Vec<&str> = person
                .photos
                .iter()
                .flat_map(|photo| photo.paths.iter().map(String::as_str))
                .collect();
            out.push_str(&format!(
                "{},{},{},{},{}\n",
                person.id,
                quote(&person.name),
                person.faces,
                person.photos.len(),
                quote(&paths.join(";"))
            ));
        }
        Ok(out)
    }
}

/// Setzt ein Feld in Anführungszeichen, verdoppelt enthaltene Anführungen und
/// entschärft führende Formelzeichen (`=`, `+`, `-`, `@`, `\t`, `\r`), damit
/// Tabellenkalkulationen Namen oder Pfade nicht als Formel ausführen.
fn quote(value: &str) -> String {
    let safe = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

export!(Csv);
