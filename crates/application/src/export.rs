//! Anwendungsfall „Bestand ausgeben“.
//!
//! Der Dienst liest Personen und Fotos über den Port, bringt sie in die
//! zugesagte Reihenfolge und erzeugt den Text. Er schreibt **keine** Datei:
//! Wohin die Ausgabe geht, entscheidet der Aufrufer.
//!
//! Damit ist der Dienst ohne Dateisystem prüfbar — und die Determinismus-Zusage
//! (`AC-3`) lässt sich als Textvergleich prüfen, ohne ein Verzeichnis anzulegen.

use photopersons_domain::{ExportDocument, ExportStore, StorageError};

/// Fehler beim Ausgeben.
#[derive(Debug)]
pub enum ExportError {
    /// Der Bestand war nicht erreichbar.
    Storage(StorageError),
    /// Das Dokument ließ sich nicht als JSON schreiben.
    ///
    /// Sollte nicht vorkommen: Das Dokument besteht aus Zahlen, Zeichenketten
    /// und Listen. Der Variante existiert trotzdem, weil ein `expect` in einer
    /// Bibliothek ein Absturz wäre.
    Serialization(String),
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "{error}"),
            Self::Serialization(reason) => {
                write!(f, "Die Ausgabe ließ sich nicht schreiben: {reason}")
            }
        }
    }
}

impl std::error::Error for ExportError {}

impl From<StorageError> for ExportError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

/// Erzeugt das Ausgabedokument.
pub struct ExportService<'a> {
    store: &'a dyn ExportStore,
}

impl std::fmt::Debug for ExportService<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportService").finish_non_exhaustive()
    }
}

impl<'a> ExportService<'a> {
    /// Verdrahtet den Dienst mit dem Bestand.
    #[must_use]
    pub const fn new(store: &'a dyn ExportStore) -> Self {
        Self { store }
    }

    /// Baut das Dokument.
    ///
    /// # Errors
    ///
    /// Liefert [`ExportError::Storage`], wenn der Bestand nicht erreichbar ist.
    pub fn document(&self) -> Result<ExportDocument, ExportError> {
        let persons = self.store.export_persons()?;
        let document = ExportDocument::from_persons(persons);

        tracing::info!(
            persons = document.persons.len(),
            photos = document
                .persons
                .iter()
                .map(|person| person.photos.len())
                .sum::<usize>(),
            version = document.version,
            "export vorbereitet"
        );

        Ok(document)
    }

    /// Baut das Dokument und gibt es als JSON-Text zurück.
    ///
    /// Zwei Leerzeichen Einrückung für Lesbarkeit, abschließender Zeilenumbruch
    /// für `diff` und Zeilenwerkzeuge. Kein Zeitstempel: Derselbe Bestand ergibt
    /// denselben Text.
    ///
    /// # Errors
    ///
    /// Liefert [`ExportError::Storage`], wenn der Bestand nicht erreichbar ist,
    /// und [`ExportError::Serialization`], wenn das Schreiben scheitert.
    pub fn run(&self) -> Result<String, ExportError> {
        let document = self.document()?;
        let mut text = serde_json::to_string_pretty(&document)
            .map_err(|error| ExportError::Serialization(error.to_string()))?;
        text.push('\n');
        Ok(text)
    }
}
