//! Das Ausgabedokument eines Exports.
//!
//! Der Kern baut das Dokument und legt seine Reihenfolge fest; das Schreiben
//! liegt außerhalb. Damit ist die Form der Ausgabe ohne Datenbank und ohne
//! Dateisystem prüfbar — und das ist nötig, weil „deterministisch" eine Zusage
//! über die Reihenfolge ist, nicht über den Inhalt allein.
//!
//! **Kein Zeitstempel.** Er wäre die einfachste Art, den Export unbrauchbar zu
//! machen: Jeder Lauf ergäbe eine andere Datei, `diff` meldete immer
//! Unterschiede, und die Frage „hat sich der Bestand geändert?" wäre nicht mehr
//! zu beantworten.

use crate::ids::{PersonId, PhotoId};
use crate::person::PersonName;
use std::fmt;

/// Ein Foto mit allen Fundstellen.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ExportPhoto {
    /// Kennung des Fotos im Bestand.
    pub id: PhotoId,
    /// Pfade, unter denen das Foto gefunden wurde; alphabetisch.
    ///
    /// Ein Foto mit zwei Fundstellen ist eine Information, kein Fehler: Es
    /// liegt an zwei Stellen auf der Platte. Deshalb wird nicht dedupliziert.
    pub paths: Vec<String>,
}

/// Eine Person mit ihren Fotos.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ExportPerson {
    /// Kennung der Person.
    pub id: PersonId,
    /// Ihr Name.
    pub name: PersonName,
    /// Anzahl ihrer Gesichter — auch solcher ohne auffindbares Foto.
    pub faces: usize,
    /// Ihre Fotos, nach Kennung aufsteigend.
    pub photos: Vec<ExportPhoto>,
}

/// Das Dokument eines Exports.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ExportDocument {
    /// Die Form des Dokuments; siehe [`ExportDocument::VERSION`].
    pub version: u32,
    /// Die Personen, nach Kennung aufsteigend.
    pub persons: Vec<ExportPerson>,
}

impl ExportDocument {
    /// Die Form, die diese Version schreibt.
    ///
    /// Wird beim Bauen gesetzt, nicht vom Aufrufer entgegengenommen: Eine
    /// Version, die man vergessen kann, ist keine Version.
    pub const VERSION: u32 = 1;

    /// Baut das Dokument und bringt es in die zugesagte Reihenfolge.
    ///
    /// Sortiert wird hier und nicht in der Abfrage: Die Zusage gilt für das
    /// Dokument, und sie soll auch dann gelten, wenn ein anderer Adapter die
    /// Daten liefert.
    #[must_use]
    pub fn from_persons(mut persons: Vec<ExportPerson>) -> Self {
        persons.sort_by_key(|person| person.id);
        for person in &mut persons {
            person.photos.sort_by_key(|photo| photo.id);
            for photo in &mut person.photos {
                photo.paths.sort();
            }
        }
        Self {
            version: Self::VERSION,
            persons,
        }
    }
}

/// Fehler beim Formatieren eines Exports.
///
/// Eigener Typ statt [`crate::error::StorageError`]: Ein Formatierer, der nicht
/// formatieren kann, ist kein Speicherproblem. Die Meldung kommt von dem, der
/// es besser weiß — dem Plugin oder dem eingebauten Formatter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatError {
    /// Der Formatter konnte nicht formatieren; die Meldung nennt den Grund.
    Failed(String),
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(reason) => write!(f, "Die Ausgabe ließ sich nicht erzeugen: {reason}"),
        }
    }
}

impl std::error::Error for FormatError {}

#[cfg(test)]
mod tests {
    use super::*;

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

    // export AC-3: Personen nach Kennung, Fotos nach Kennung, Pfade
    // alphabetisch — unabhängig davon, in welcher Reihenfolge sie ankommen.
    #[test]
    fn document_is_sorted_and_stable() {
        let unordered = vec![
            person(
                3,
                "Cem",
                1,
                vec![photo(9, &["/z.jpg"]), photo(2, &["/b.jpg"])],
            ),
            person(1, "Anna", 2, vec![photo(5, &["/y.jpg", "/a.jpg"])]),
        ];

        let document = ExportDocument::from_persons(unordered);

        assert_eq!(document.version, 1);
        assert_eq!(
            document
                .persons
                .iter()
                .map(|entry| entry.id.get())
                .collect::<Vec<_>>(),
            vec![1, 3],
            "Personen aufsteigend"
        );
        assert_eq!(
            document.persons[1]
                .photos
                .iter()
                .map(|entry| entry.id.get())
                .collect::<Vec<_>>(),
            vec![2, 9],
            "Fotos aufsteigend"
        );
        assert_eq!(
            document.persons[0].photos[0].paths,
            vec!["/a.jpg".to_owned(), "/y.jpg".to_owned()],
            "Pfade alphabetisch"
        );
    }

    // export AC-2: Ein Foto mit zwei Fundstellen behält beide Pfade und bleibt
    // ein Foto.
    #[test]
    fn photo_keeps_both_paths() {
        let document = ExportDocument::from_persons(vec![person(
            1,
            "Anna",
            2,
            vec![photo(4, &["/b.jpg", "/a.jpg"])],
        )]);

        let photos = &document.persons[0].photos;
        assert_eq!(photos.len(), 1, "ein Foto, zwei Fundstellen");
        assert_eq!(photos[0].paths.len(), 2);
    }

    // export AC-4: Eine Person ohne Fotos bleibt im Dokument, mit leerer Liste.
    #[test]
    fn person_without_photos_is_kept() {
        let document = ExportDocument::from_persons(vec![person(1, "Anna", 0, Vec::new())]);

        assert_eq!(document.persons.len(), 1);
        assert_eq!(document.persons[0].photos.len(), 0);
    }

    // export AC-3: Zweimal bauen ergibt dieselbe Ordnung — die Sortierung ist
    // nicht von der Eingabereihenfolge abhängig.
    #[test]
    fn building_is_stable() {
        let one = ExportDocument::from_persons(vec![
            person(2, "Bernd", 1, vec![photo(3, &["/c.jpg"])]),
            person(1, "Anna", 1, vec![photo(4, &["/d.jpg"])]),
        ]);
        let other = ExportDocument::from_persons(vec![
            person(1, "Anna", 1, vec![photo(4, &["/d.jpg"])]),
            person(2, "Bernd", 1, vec![photo(3, &["/c.jpg"])]),
        ]);

        assert_eq!(one, other);
    }
}
