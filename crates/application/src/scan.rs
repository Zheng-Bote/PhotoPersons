//! Anwendungsfall „Fotobestand scannen“.
//!
//! Der Dienst entscheidet je Datei, ob sie übergangen, neu aufgenommen oder als
//! Duplikat gezählt wird. Er kennt nur Ports: das Dateisystem über
//! [`PhotoSource`], den Bestand über [`PhotoRepository`]. Deshalb läuft derselbe
//! Code gegen SQLite, gegen einen Bestand im Arbeitsspeicher und gegen einen
//! Testdoppel, ohne dass eine Zeile angepasst wird.

use photopersons_domain::{
    HashOutcome, PhotoRepository, PhotoSource, ScanBatchEntry, ScanError, SourceFile,
};

/// Standardgröße eines Scan-Chunks für Hashen und Batch-Persistierung.
pub const DEFAULT_CHUNK_SIZE: usize = 256;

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
    chunk_size: usize,
}

impl std::fmt::Debug for ScanService<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScanService")
            .field("chunk_size", &self.chunk_size)
            .finish_non_exhaustive()
    }
}

impl<'a> ScanService<'a> {
    /// Verdrahtet Quelle und Bestand.
    #[must_use]
    pub const fn new(source: &'a dyn PhotoSource, photos: &'a dyn PhotoRepository) -> Self {
        Self {
            source,
            photos,
            chunk_size: DEFAULT_CHUNK_SIZE,
        }
    }

    /// Überschreibt die Chunk-Größe für Hashen und Batch-Persistierung.
    #[must_use]
    pub const fn with_chunk_size(mut self, chunk_size: usize) -> Self {
        self.chunk_size = if chunk_size == 0 { 1 } else { chunk_size };
        self
    }

    /// Durchläuft die Wurzeln und schreibt den Bestand chunkweise fort.
    ///
    /// Jeder Chunk wird gehasht und anschließend geschlossen persistiert. Ein
    /// Abbruch hinterlässt deshalb einen gültigen Bestand: Alle bisher
    /// geschriebenen Chunks bleiben; was fehlt, holt der nächste Lauf nach.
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
                Some(_) => candidates.push((file, true)),
                None => candidates.push((file, false)),
            }
        }

        tracing::info!(
            candidates = candidates.len(),
            unchanged = summary.unchanged,
            chunk_size = self.chunk_size,
            "prüfsummen werden berechnet"
        );

        for chunk in candidates.chunks(self.chunk_size) {
            let chunk_files: Vec<SourceFile> = chunk.iter().map(|(file, _)| file.clone()).collect();
            let outcomes = self.source.hash_all(&chunk_files);
            let mut batch = Vec::with_capacity(chunk.len());

            for ((file, known_path), outcome) in chunk.iter().zip(outcomes) {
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
                        tracing::debug!(
                            path = %file.path,
                            changed = *known_path,
                            "datei gehasht"
                        );
                        batch.push(ScanBatchEntry {
                            file: file.clone(),
                            digest,
                            known_path: *known_path,
                        });
                    }
                }
            }

            if !batch.is_empty() {
                let outcome = self.photos.save_scan_batch(&batch)?;
                summary.added += outcome.added;
                summary.changed += outcome.changed;
                summary.duplicates += outcome.duplicates;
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
