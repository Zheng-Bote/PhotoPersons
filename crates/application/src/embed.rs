//! Anwendungsfall „Gesichts-Embeddings berechnen“.
//!
//! Der Dienst arbeitet auf dem Bestand, nicht auf dem Dateisystem: Er fragt den
//! [`EmbeddingStore`], welche Gesichter noch keinen Vektor haben, und liest
//! jedes Foto **einmal**, auch wenn mehrere Gesichter darauf warten. Bei 100.000
//! Fotos ist das der Unterschied zwischen „läuft über Nacht“ und „läuft nicht“.
//!
//! Gesichter ohne Landmarken werden gezählt und übergangen. Ein Vektor aus einem
//! unausgerichteten Ausschnitt wäre nicht als falsch erkennbar — und damit
//! schlechter als kein Vektor (`face-embedding`, AC-7).

use std::collections::BTreeMap;

use photopersons_domain::{
    DetectedFace, EmbeddingStore, FaceEmbedder, ImageFormat, ImageLoader, ImageRef, StorageError,
    VisionError,
};

use photopersons_domain::FaceToEmbed;

/// Ergebnis eines Embedding-Laufs.
///
/// Die drei Zähler des Vorrats (`stored`, `skipped`, `no_landmarks`) ergeben
/// zusammen alle Gesichter im Bestand; `failed` zählt die, die in diesem Lauf
/// nicht bearbeitet werden konnten.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EmbedSummary {
    /// Gesichter, für die in diesem Lauf ein Vektor entstanden ist.
    pub stored: u64,
    /// Gesichter, die bereits einen Vektor hatten.
    pub skipped: u64,
    /// Gesichter ohne Landmarken; sie lassen sich nicht ausrichten.
    pub no_landmarks: u64,
    /// Gesichter, bei denen dieser Lauf scheiterte.
    pub failed: u64,
}

/// Fehler beim Berechnen von Embeddings.
#[derive(Debug)]
pub enum EmbedError {
    /// Der Bestand war nicht erreichbar.
    Storage(StorageError),
    /// Das Embedding-Modell oder -Plugin war nicht verfügbar.
    Vision(VisionError),
}

impl std::fmt::Display for EmbedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "{error}"),
            Self::Vision(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for EmbedError {}

impl From<StorageError> for EmbedError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<VisionError> for EmbedError {
    fn from(value: VisionError) -> Self {
        Self::Vision(value)
    }
}

/// Berechnet Embeddings für den Bestand.
pub struct EmbedService<'a> {
    embedder: &'a dyn FaceEmbedder,
    store: &'a dyn EmbeddingStore,
    loader: &'a dyn ImageLoader,
}

impl std::fmt::Debug for EmbedService<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmbedService").finish_non_exhaustive()
    }
}

impl<'a> EmbedService<'a> {
    /// Verdrahtet Embedder, Bestand und Dateizugriff.
    #[must_use]
    pub const fn new(
        embedder: &'a dyn FaceEmbedder,
        store: &'a dyn EmbeddingStore,
        loader: &'a dyn ImageLoader,
    ) -> Self {
        Self {
            embedder,
            store,
            loader,
        }
    }

    /// Berechnet die fehlenden Vektoren.
    ///
    /// # Errors
    ///
    /// Liefert [`EmbedError::Storage`], wenn der Bestand nicht erreichbar ist.
    /// Ein unlesbares Foto oder ein Gesicht ohne ausreichende Daten beendet den
    /// Lauf nicht; beides wird gezählt.
    pub fn run(&self) -> Result<EmbedSummary, EmbedError> {
        let model = self.embedder.model_name().clone();
        let scope = self.store.embedding_scope(&model)?;

        let mut summary = EmbedSummary {
            skipped: scope.skipped,
            no_landmarks: scope.no_landmarks,
            ..EmbedSummary::default()
        };

        if scope.pending.is_empty() {
            tracing::info!(
                skipped = summary.skipped,
                no_landmarks = summary.no_landmarks,
                "keine offenen gesichter"
            );
            return Ok(summary);
        }

        // Nach Foto gruppieren: Ein Bild wird einmal gelesen, nicht je Gesicht.
        let mut by_photo: BTreeMap<String, Vec<FaceToEmbed>> = BTreeMap::new();
        for task in scope.pending {
            by_photo.entry(task.path.clone()).or_default().push(task);
        }

        tracing::info!(
            faces = by_photo.values().map(Vec::len).sum::<usize>(),
            photos = by_photo.len(),
            model = model.as_str(),
            "embedding startet"
        );

        for (path, tasks) in by_photo {
            let Some(format) = ImageFormat::from_extension(extension(&path)) else {
                summary.failed += u64::try_from(tasks.len()).unwrap_or(0);
                tracing::debug!(path = %path, "endung nicht unterstützt");
                continue;
            };

            let bytes = match self.loader.load(&path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    summary.failed += u64::try_from(tasks.len()).unwrap_or(0);
                    // `ScanError::Unreadable::Display` enthält den Pfad; im
                    // Standard-Log erscheint nur die technische Ursache, der
                    // Pfad bleibt auf DEBUG (`constitution.md`, Security 3).
                    let reason = match &error {
                        photopersons_domain::ScanError::Unreadable { reason, .. } => {
                            reason.as_str()
                        }
                        photopersons_domain::ScanError::Storage(_) => "speicherfehler",
                    };
                    tracing::warn!(reason = %reason, "foto nicht lesbar");
                    tracing::debug!(path = %path, "betroffenes foto");
                    continue;
                }
            };

            let faces: Vec<DetectedFace> = tasks
                .iter()
                .map(|task| DetectedFace::new(task.area, 1.0).with_landmarks(task.landmarks))
                .collect();
            let results = self
                .embedder
                .embed_batch(ImageRef::new(&bytes, format), &faces);

            for (task, result) in tasks.into_iter().zip(results) {
                match result {
                    Ok(embedding) => {
                        self.store.save_embedding(task.face, &model, &embedding)?;
                        summary.stored += 1;
                        tracing::debug!(face_id = task.face.get(), "vektor gespeichert");
                    }
                    Err(error) => {
                        summary.failed += 1;
                        tracing::warn!(reason = %error, "gesicht übersprungen");
                        if matches!(error, VisionError::ModelUnavailable(_)) {
                            // Ein fehlendes Modell würde bei jedem Gesicht
                            // erneut scheitern; der Lauf endet hier.
                            return Err(EmbedError::Vision(error));
                        }
                    }
                }
            }
        }

        tracing::info!(
            stored = summary.stored,
            skipped = summary.skipped,
            no_landmarks = summary.no_landmarks,
            failed = summary.failed,
            "embedding abgeschlossen"
        );

        Ok(summary)
    }
}

/// Die Endung eines Pfades.
fn extension(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(_, extension)| extension)
}
