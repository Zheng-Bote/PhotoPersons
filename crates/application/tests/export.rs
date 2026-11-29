//! Tests des Anwendungsfalls „ausgeben“.
//!
//! Geprüft wird der erzeugte Text, nicht der Weg dorthin: Der Dienst schreibt
//! keine Datei, also braucht der Test kein Verzeichnis. Das ist Absicht — die
//! Determinismus-Zusage (AC-3) ist eine Aussage über Bytes.

use photopersons_application::ExportService;
use photopersons_domain::{
    ExportPerson, ExportPhoto, ExportStore, PersonId, PersonName, PhotoId, StorageError,
};

#[derive(Debug, Default)]
struct FakeExportStore {
    persons: Vec<ExportPerson>,
}

impl ExportStore for FakeExportStore {
    fn export_persons(&self) -> Result<Vec<ExportPerson>, StorageError> {
        Ok(self.persons.clone())
    }
}

fn photo(id: u64, paths: &[&str]) -> ExportPhoto {
    ExportPhoto {
        id: PhotoId::new(id),
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    }
}

fn person(id: u64, name: &str, faces: usize, photos: Vec<ExportPhoto>) -> ExportPerson {
    ExportPerson {
        id: PersonId::new(id),
        name: PersonName::parse(name).expect("Name"),
        faces,
        photos,
    }
}

// export AC-5: Das Dokument trägt `version` als oberstes Feld mit dem Wert 1.
#[test]
fn document_carries_version() {
    let store = FakeExportStore::default();
    let text = ExportService::new(&store).run().expect("Text");

    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(value["version"], 1);

    // Reihenfolge am Text prüfen, nicht am geparsten Wert: `serde_json::Value`
    // sortiert Schlüssel alphabetisch und verlöre die Ordnung des Dokuments.
    let version_at = text.find("\"version\"").expect("version im Text");
    let persons_at = text.find("\"persons\"").expect("persons im Text");
    assert!(version_at < persons_at, "version steht vor persons");
}

// export AC-3: Zwei Läufe über denselben Bestand ergeben bytegleichen Text.
#[test]
fn two_runs_are_byte_identical() {
    let store = FakeExportStore {
        persons: vec![
            person(2, "Bernd", 1, vec![photo(3, &["/b.jpg"])]),
            person(1, "Anna", 2, vec![photo(4, &["/a.jpg"])]),
        ],
    };
    let service = ExportService::new(&store);

    assert_eq!(
        service.run().expect("erster Lauf"),
        service.run().expect("zweiter Lauf")
    );
}

// export AC-2: Personen mit ihren Fotos und allen Pfaden erscheinen im Text.
#[test]
fn document_lists_persons_and_paths() {
    let store = FakeExportStore {
        persons: vec![person(
            1,
            "Anna",
            2,
            vec![photo(4, &["/archiv/a.jpg", "/fotos/a.jpg"])],
        )],
    };
    let text = ExportService::new(&store).run().expect("Text");
    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");

    let anna = &value["persons"][0];
    assert_eq!(anna["id"], 1);
    assert_eq!(anna["name"], "Anna");
    assert_eq!(anna["faces"], 2);
    let paths = anna["photos"][0]["paths"].as_array().expect("Pfade");
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0], "/archiv/a.jpg");
}

// export AC-4: Eine Person ohne Fotos erscheint mit leerer Liste.
#[test]
fn person_without_photos_appears_with_empty_list() {
    let store = FakeExportStore {
        persons: vec![person(1, "Anna", 0, Vec::new())],
    };
    let text = ExportService::new(&store).run().expect("Text");
    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");

    assert_eq!(
        value["persons"][0]["photos"],
        serde_json::json!([]),
        "leere Liste, kein fehlendes Feld"
    );
}

// export AC-6: Kein Vektor, kein Bildbereich, keine EXIF-Daten im Text.
#[test]
fn document_has_no_vectors_or_boxes() {
    let store = FakeExportStore {
        persons: vec![person(1, "Anna", 1, vec![photo(4, &["/a.jpg"])])],
    };
    let text = ExportService::new(&store).run().expect("Text");

    for forbidden in [
        "vector",
        "embedding",
        "exif",
        "confidence",
        "width",
        "height",
    ] {
        assert!(
            !text.to_lowercase().contains(forbidden),
            "der Export enthält {forbidden}"
        );
    }
}

// export AC-5: Ein leerer Bestand ergibt ein gültiges Dokument, kein Fehler.
#[test]
fn empty_bestand_is_valid_json() {
    let store = FakeExportStore::default();
    let text = ExportService::new(&store).run().expect("Text");
    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");

    assert_eq!(value["version"], 1);
    assert_eq!(value["persons"], serde_json::json!([]));
}
