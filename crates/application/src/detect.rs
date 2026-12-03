//! Anwendungsfall „Gesichter erkennen“.
//!
//! Der Dienst geht den Bestand durch, nicht das Dateisystem: Er fragt den
//! [`FaceStore`], welche Fotos für dieses Modell noch keine Gesichter haben,
//! liest genau diese Dateien und schreibt das Ergebnis zurück. Ein zweiter Lauf
//! ist damit billig, und ein abgebrochener Lauf setzt dort an, wo er aufgehört
//! hat.
//!
//! Der Dienst kennt nur Ports. Welches Modell erkennt und wie es dekodiert,
//! entscheidet der Adapter (`constitution.md`, Architektur 3).

use photopersons_domain::{
    FaceDetector, FaceStore, ImageFormat, ImageLoader, ImageRef, StorageError, VisionError,
};

/// Ergebnis eines Erkennungslaufs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DetectSummary {
    /// Fotos, die bereits Gesichter hatten und übersprungen wurden.
    pub skipped: u64,
    /// Fotos, die untersucht wurden.
    pub examined: u64,
    /// Fotos, bei denen die Untersuchung scheiterte.
    pub failed: u64,
    /// Gefundene Gesichter insgesamt.
    pub faces: u64,
}

/// Fehler beim Erkennen.
#[derive(Debug)]
pub enum DetectError {
    /// Der Bestand war nicht erreichbar.
    Storage(StorageError),
    /// Das Detektormodell war nicht verfügbar.
    Vision(VisionError),
    /// Ein Foto konnte nicht gelesen werden; der Lauf endet hier, weil ohne
    /// Datei kein Bild zu untersuchen ist.
    Read {
        /// Pfad des betroffenen Fotos.
        path: String,
        /// Grund des Fehlers.
        reason: String,
    },
}

impl std::fmt::Display for DetectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "{error}"),
            Self::Vision(error) => write!(f, "{error}"),
            Self::Read { path, reason } => write!(f, "Nicht lesbar: {path} ({reason})"),
        }
    }
}

impl std::error::Error for DetectError {}

impl From<StorageError> for DetectError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<VisionError> for DetectError {
    fn from(value: VisionError) -> Self {
        Self::Vision(value)
    }
}

/// Führt einen Erkennungslauf aus.
pub struct DetectService<'a> {
    detector: &'a dyn FaceDetector,
    faces: &'a dyn FaceStore,
    loader: &'a dyn ImageLoader,
}

impl std::fmt::Debug for DetectService<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DetectService").finish_non_exhaustive()
    }
}

impl<'a> DetectService<'a> {
    /// Verdrahtet Detektor, Bestand und Dateizugriff.
    #[must_use]
    pub const fn new(
        detector: &'a dyn FaceDetector,
        faces: &'a dyn FaceStore,
        loader: &'a dyn ImageLoader,
    ) -> Self {
        Self {
            detector,
            faces,
            loader,
        }
    }

    /// Sucht Gesichter in allen noch nicht untersuchten Fotos.
    ///
    /// Ein Foto, dessen Bild sich nicht dekodieren lässt, wird gezählt und
    /// übergangen; ein Foto, das sich nicht lesen lässt, beendet den Lauf —
    /// zwischen „dieses Format kann ich nicht“ und „diese Datei ist weg“ liegt
    /// ein Unterschied, und nur der zweite ist ein Systemfehler.
    ///
    /// # Errors
    ///
    /// Liefert [`DetectError::Storage`], wenn der Bestand nicht erreichbar ist,
    /// und [`DetectError::Read`], wenn ein Foto nicht gelesen werden kann.
    pub fn run(&self) -> Result<DetectSummary, DetectError> {
        let model = self.detector.model_name().clone();
        let pending = self.faces.photos_without_faces(&model)?;

        let total = self.faces.count_photos()?;
        let mut summary = DetectSummary {
            skipped: total.saturating_sub(u64::try_from(pending.len()).unwrap_or(0)),
            ..DetectSummary::default()
        };
        if pending.is_empty() {
            tracing::info!(skipped = summary.skipped, "keine offenen fotos");
            return Ok(summary);
        }

        tracing::info!(
            pending = pending.len(),
            skipped = summary.skipped,
            model = model.as_str(),
            "erkennung startet"
        );

        for job in pending {
            let bytes = self
                .loader
                .load(&job.path)
                .map_err(|error| DetectError::Read {
                    path: job.path.clone(),
                    reason: error.to_string(),
                })?;

            summary.examined += 1;

            let format = ImageFormat::from_extension(extension(&job.path));
            let Some(format) = format else {
                summary.failed += 1;
                tracing::debug!(path = %job.path, "endung nicht unterstützt");
                continue;
            };

            match self.detector.detect(ImageRef::new(&bytes, format)) {
                Ok(faces) => {
                    let count = self.faces.save_faces(job.photo, &model, &faces)?;
                    summary.faces += u64::try_from(count).unwrap_or(0);
                    tracing::debug!(
                        photo_id = job.photo.get(),
                        count = count,
                        "gesichter gespeichert"
                    );
                }
                Err(error) => {
                    summary.failed += 1;
                    // Der Grund gehört ins Log, der Pfad nur ins ausführliche.
                    tracing::warn!(reason = %error, "foto übersprungen");
                    tracing::debug!(path = %job.path, "betroffenes foto");
                    if matches!(error, VisionError::ModelUnavailable(_)) {
                        // Ein fehlendes Modell ist kein Bildproblem: Der Lauf
                        // würde bei jedem Foto erneut scheitern.
                        return Err(DetectError::Vision(error));
                    }
                }
            }
        }

        tracing::info!(
            examined = summary.examined,
            faces = summary.faces,
            failed = summary.failed,
            skipped = summary.skipped,
            "erkennung abgeschlossen"
        );

        Ok(summary)
    }
}

/// Die Endung eines Pfades in Kleinbuchstaben.
fn extension(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(_, extension)| extension)
}
