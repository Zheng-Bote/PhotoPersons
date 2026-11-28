//! Typen des Fotobestands und des Scans.
//!
//! Beide Typen beschreiben denselben Sachverhalt aus zwei Richtungen: Ein
//! [`SourceFile`] ist das, was beim Durchlaufen des Dateisystems gefunden wird;
//! ein [`StoredFile`] ist das, was über diesen Pfad bereits gespeichert ist.
//! Der Vergleich beider entscheidet, ob eine Datei erneut gelesen werden muss.

use std::fmt;

use crate::error::StorageError;
use crate::ids::PhotoId;

/// Eine beim Durchlaufen gefundene Bilddatei.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// Absoluter Pfad der Datei.
    pub path: String,
    /// Dateigröße in Bytes.
    pub size_bytes: u64,
    /// Änderungszeit als Nanosekunden seit der Unix-Epoche.
    pub modified: u64,
}

impl SourceFile {
    /// Legt eine gefundene Datei an.
    #[must_use]
    pub const fn new(path: String, size_bytes: u64, modified: u64) -> Self {
        Self {
            path,
            size_bytes,
            modified,
        }
    }

    /// Ob der gespeicherte Zustand zu dieser Datei passt.
    ///
    /// Passt er, ist die Datei seit dem letzten Lauf unverändert und muss nicht
    /// erneut gelesen werden.
    #[must_use]
    pub fn matches(&self, stored: &StoredFile) -> bool {
        self.size_bytes == stored.size_bytes && self.modified == stored.modified
    }
}

/// Eine bereits gespeicherte Fundstelle eines Bildes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    /// Absoluter Pfad der Datei.
    pub path: String,
    /// Das Bild, auf das der Pfad zeigt.
    pub photo: PhotoId,
    /// Gespeicherte Dateigröße in Bytes.
    pub size_bytes: u64,
    /// Gespeicherte Änderungszeit als Nanosekunden seit der Unix-Epoche.
    pub modified: u64,
}

impl StoredFile {
    /// Legt eine gespeicherte Fundstelle an.
    #[must_use]
    pub const fn new(path: String, photo: PhotoId, size_bytes: u64, modified: u64) -> Self {
        Self {
            path,
            photo,
            size_bytes,
            modified,
        }
    }
}

/// Fehler beim Lesen von Bilddateien.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanError {
    /// Eine Wurzel oder eine Datei war nicht lesbar.
    Unreadable {
        /// Betroffener Pfad.
        path: String,
        /// Grund des Fehlers.
        reason: String,
    },
    /// Der Bestand war nicht erreichbar.
    Storage(StorageError),
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, reason } => {
                write!(f, "Nicht lesbar: {path} ({reason})")
            }
            Self::Storage(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ScanError {}

impl From<StorageError> for ScanError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(size: u64, modified: u64) -> StoredFile {
        StoredFile::new("/bilder/a.jpg".to_owned(), PhotoId::new(1), size, modified)
    }

    // photo-scan AC-4: Unverändert heißt gleiche Größe und gleiche
    // Änderungszeit; jede Abweichung macht die Datei zum Kandidaten.
    #[test]
    fn unchanged_state_is_recognized() {
        let found = SourceFile::new("/bilder/a.jpg".to_owned(), 1024, 42);
        assert!(found.matches(&stored(1024, 42)));
        assert!(!found.matches(&stored(1025, 42)));
        assert!(!found.matches(&stored(1024, 43)));
    }
}
