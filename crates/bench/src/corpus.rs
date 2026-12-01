//! Der feste Eingabesatz.
//!
//! Gelesen wird nur und in fester Reihenfolge: nach Dateiname sortiert, damit
//! zwei Läufe über dasselbe Verzeichnis dieselbe Liste sehen (AC-3). Wer die
//! Reihenfolge des Dateisystems übernimmt, bekommt bei jedem Lauf eine andere
//! Messung — und merkt es nicht.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use photopersons_domain::{ImageFormat, SourceFile};

use crate::BenchError;

/// Eine Datei des Korpus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpusFile {
    /// Vollständiger Pfad.
    pub path: PathBuf,
    /// Dateiname ohne Verzeichnis; er bestimmt die Sortierung.
    pub name: String,
    /// Das Format, an der Dateiendung erkannt.
    pub format: ImageFormat,
    /// Größe in Bytes.
    pub size_bytes: u64,
    /// Änderungszeit in Nanosekunden seit der Unix-Epoche.
    pub modified: u64,
}

impl CorpusFile {
    /// Dieselbe Datei in der Form, die der Scan-Port erwartet.
    #[must_use]
    pub fn as_source(&self) -> SourceFile {
        SourceFile::new(
            self.path.to_string_lossy().into_owned(),
            self.size_bytes,
            self.modified,
        )
    }
}

/// Liest alle Bilder eines Verzeichnisses, sortiert nach Dateinamen.
///
/// Unterverzeichnisse werden nicht betreten: Der Korpus ist eine flache Liste,
/// und eine rekursive Suche machte die Zahl von der Verzeichnisstruktur
/// abhängig statt vom Bestand.
///
/// # Errors
///
/// Liefert [`BenchError::Corpus`], wenn das Verzeichnis nicht gelesen werden
/// kann.
pub fn list(root: &Path) -> Result<Vec<CorpusFile>, BenchError> {
    let entries = std::fs::read_dir(root).map_err(|error| BenchError::Corpus {
        path: root.to_path_buf(),
        reason: error.to_string(),
    })?;

    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| BenchError::Corpus {
            path: root.to_path_buf(),
            reason: error.to_string(),
        })?;
        let path = entry.path();

        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        // Der Name wird vor dem Verschieben des Pfads übernommen.
        let name = name.to_owned();
        let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
            continue;
        };
        let Some(format) = ImageFormat::from_extension(extension) else {
            continue;
        };

        // Eine Datei, deren Metadaten nicht lesbar sind, ist kein Grund, den
        // Korpus zu verwerfen; sie fehlt dann eben im Lauf.
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }

        files.push(CorpusFile {
            path,
            name,
            format,
            size_bytes: metadata.len(),
            modified: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |elapsed| {
                    u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
                }),
        });
    }

    files.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(files)
}
