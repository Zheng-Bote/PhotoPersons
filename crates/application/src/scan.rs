//! Anwendungsfall „Fotobestand scannen“.
//!
//! Der Dienst entscheidet je Datei, ob sie übergangen, neu aufgenommen oder als
//! Duplikat gezählt wird. Er kennt nur Ports: das Dateisystem über
//! [`PhotoSource`], den Bestand über [`PhotoRepository`]. Deshalb läuft derselbe
//! Code gegen SQLite, gegen einen Bestand im Arbeitsspeicher und gegen einen
//! Testdoppel, ohne dass eine Zeile angepasst wird.

use photopersons_domain::{
    HashOutcome, PhotoRepository, PhotoSource, ScanError, SourceFile, StoredFile,
};

/// Ergebnis eines Scanlaufs.
///
/// Jede gefundene Datei fällt in genau einen Eintrag; es gilt
/// `seen = unchanged + changed + added + duplicates + failed`. Das macht die
/// Zahlen prüfbar, statt sie nur zu drucken.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanSummary {
    /// Gefundene Dateien der Pflichtformate.
    pub seen: u64,
    /// Unverändert seit dem letzten Lauf und deshalb übergangen.
    pub unchanged: u64,
    /// Bekannter Pfad, aber Größe oder Änderungszeit haben sich geändert.
    pub changed: u64,
    /// Neuer Pfad mit bisher unbekanntem Inhalt.
    pub added: u64,
    /// Neuer Pfad, dessen Inhalt bereits unter einem anderen Pfad liegt.
    pub duplicates: u64,
    /// Dateien, deren Prüfsumme nicht berechnet werden konnte.
    pub failed: u64,
}

impl ScanSummary {
    /// Ob die Summe der Einzelposten der Anzahl gefundener Dateien entspricht.
    #[must_use]
    pub const fn is_consistent(&self) -> bool {
        self.seen == self.unchanged + self.changed + self.added + self.duplicates + self.failed
    }
}

/// Führt einen Scanlauf aus.
pub struct ScanService<'a> {
    source: &'a dyn PhotoSource,
    photos: &'a dyn PhotoRepository,
}

impl std::fmt::Debug for ScanService<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScanService").finish_non_exhaustive()
    }
}

impl<'a> ScanService<'a> {
    /// Verdrahtet Quelle und Bestand.
    #[must_use]
    pub const fn new(source: &'a dyn PhotoSource, photos: &'a dyn PhotoRepository) -> Self {
        Self { source, photos }
    }

    /// Durchläuft die Wurzeln und schreibt den Bestand fort.
    ///
    /// Geschrieben wird je Datei, sobald ihre Prüfsumme feststeht. Ein Abbruch
    /// hinterlässt deshalb einen gültigen Bestand: Was geschrieben ist, bleibt;
    /// was fehlt, holt der nächste Lauf nach. Ein Lauf über bereits erfasste,
    /// unveränderte Dateien liest sie nicht erneut.
    ///
    /// # Errors
    ///
    /// Liefert [`ScanError::Unreadable`], wenn eine Wurzel nicht lesbar ist, und
    /// [`ScanError::Storage`], wenn der Bestand nicht erreichbar ist. Einzelne
    /// unlesbare Dateien beenden den Lauf nicht; sie werden gezählt.
    pub fn run(&self, roots: &[String]) -> Result<ScanSummary, ScanError> {
        let files = self.source.list(roots)?;
        let mut summary = ScanSummary {
            seen: u64::try_from(files.len()).unwrap_or(u64::MAX),
            ..ScanSummary::default()
        };

        let mut candidates: Vec<(SourceFile, bool)> = Vec::new();
        for file in files {
            match self.photos.find_file(&file.path)? {
                Some(stored) if file.matches(&stored) => {
                    summary.unchanged += 1;
                    tracing::debug!(path = %file.path, "unverändert");
                }
                Some(_) => {
                    summary.changed += 1;
                    candidates.push((file, true));
                }
                None => candidates.push((file, false)),
            }
        }

        tracing::info!(
            candidates = candidates.len(),
            unchanged = summary.unchanged,
            "prüfsummen werden berechnet"
        );

        let outcomes = self.source.hash_all(
            &candidates
                .iter()
                .map(|(file, _)| file.clone())
                .collect::<Vec<_>>(),
        );

        for ((file, known_path), outcome) in candidates.iter().zip(outcomes) {
            match outcome {
                HashOutcome::Failed { path, reason } => {
                    summary.failed += 1;
                    // Der Pfad steht nur im ausführlichen Log: Im Standardfall
                    // enthält ein Protokoll keine Namen aus dem Dateisystem
                    // (constitution.md, Security 3).
                    tracing::warn!(reason = %reason, "datei nicht lesbar");
                    tracing::debug!(path = %path, "betroffener pfad");
                }
                HashOutcome::Hashed(digest) => {
                    let content_known = self.photos.find_by_digest(&digest)?.is_some();
                    let photo = self.photos.upsert_photo(&digest, file.size_bytes)?;
                    self.photos.save_file(&StoredFile::new(
                        file.path.clone(),
                        photo,
                        file.size_bytes,
                        file.modified,
                    ))?;

                    if *known_path {
                        // Bereits als geändert gezählt.
                        tracing::debug!(path = %file.path, "geändert");
                    } else if content_known {
                        summary.duplicates += 1;
                        tracing::debug!(path = %file.path, "duplikat");
                    } else {
                        summary.added += 1;
                        tracing::debug!(path = %file.path, "neu aufgenommen");
                    }
                }
            }
        }

        tracing::info!(
            seen = summary.seen,
            added = summary.added,
            changed = summary.changed,
            unchanged = summary.unchanged,
            duplicates = summary.duplicates,
            failed = summary.failed,
            "scan abgeschlossen"
        );

        Ok(summary)
    }
}
