//! Anwendungsfall „neue Gesichter bekannten Personen zuordnen“.
//!
//! Der Dienst liest die offenen Gesichter und die Referenzen, entscheidet je
//! Gesicht über [`photopersons_domain::recognize`] und schreibt nur, was
//! entschieden ist. Die Entscheidung selbst liegt im Kern; hier steht die
//! Verbindung zum Bestand und die Zählung.
//!
//! Was der Lauf **nicht** tut: Er legt keine Person an und überschreibt keine
//! bestehende Zugehörigkeit. Ein Gesicht, das niemandem zugeordnet werden kann,
//! bleibt offen — es ist beim nächsten Lauf wieder dabei.

use photopersons_domain::{
    ModelName, Outcome, RecognitionSettings, RecognitionStore, Reference, ReferenceScope,
    StorageError, recognize,
};

/// Ergebnis eines Erkennungslaufs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecognizeSummary {
    /// Betrachtete Gesichter: zugeordnet, mehrdeutig und unbekannt zusammen.
    pub examined: u64,
    /// Gesichter, die einer Person zugeordnet wurden.
    pub assigned: u64,
    /// Gesichter, bei denen zwei Personen zu nah beieinander lagen.
    pub ambiguous: u64,
    /// Gesichter ohne bekannte Person innerhalb der Schwelle.
    pub unknown: u64,
    /// Gesichter, die nicht bewertet wurden — kein Vektor oder bereits vergeben.
    pub skipped: u64,
    /// Ob nur gerechnet und nichts geschrieben wurde.
    ///
    /// Steht in der Zusammenfassung, damit ein Probelauf nicht mit einem echten
    /// Lauf zu verwechseln ist — die Zahlen sind in beiden Fällen dieselben.
    pub dry_run: bool,
}

impl RecognizeSummary {
    /// Ob jede betrachtete Gesicht genau eine der drei Entscheidungen bekam.
    #[must_use]
    pub const fn is_consistent(&self) -> bool {
        self.assigned + self.ambiguous + self.unknown == self.examined
    }
}

/// Fehler beim Zuordnen.
#[derive(Debug)]
pub enum RecognizeError {
    /// Der Bestand war nicht erreichbar.
    Storage(StorageError),
}

impl std::fmt::Display for RecognizeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for RecognizeError {}

impl From<StorageError> for RecognizeError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

/// Ordnet offene Gesichter bekannten Personen zu.
pub struct RecognizeService<'a> {
    store: &'a dyn RecognitionStore,
    model: &'a ModelName,
    settings: RecognitionSettings,
    scope: ReferenceScope,
    /// Rechnen, aber nicht schreiben.
    dry_run: bool,
}

impl std::fmt::Debug for RecognizeService<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecognizeService")
            .field("model", &self.model.as_str())
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl<'a> RecognizeService<'a> {
    /// Verdrahtet Bestand, Modell und Schwellen.
    #[must_use]
    pub const fn new(
        store: &'a dyn RecognitionStore,
        model: &'a ModelName,
        settings: RecognitionSettings,
    ) -> Self {
        Self {
            store,
            model,
            settings,
            // Sicher ist, was sich nicht selbst verstärkt: Nur ausdrücklich
            // benannte Gesichter zählen als Referenz.
            scope: ReferenceScope::Assigned,
            dry_run: false,
        }
    }

    /// Rechnet den Lauf durch, ohne etwas zu schreiben.
    ///
    /// Die Entscheidungen entstehen wie im echten Lauf; nur der Schreibaufruf
    /// entfällt. Das ist der Unterschied an genau einer Stelle — ein Probelauf,
    /// der anders rechnet als der echte Lauf, wäre schlimmer als keiner.
    #[must_use]
    pub const fn dry_run(mut self) -> Self {
        self.dry_run = true;
        self
    }

    /// Wählt, welche Gesichter als Referenz dienen.
    #[must_use]
    pub const fn with_scope(mut self, scope: ReferenceScope) -> Self {
        self.scope = scope;
        self
    }

    /// Führt den Lauf aus.
    ///
    /// # Errors
    ///
    /// Liefert [`RecognizeError::Storage`], wenn der Bestand nicht erreichbar ist.
    pub fn run(&self) -> Result<RecognizeSummary, RecognizeError> {
        let unassigned = self.store.unassigned_faces(self.model)?;
        let references = self.store.person_references(self.model, self.scope)?;

        if references.is_empty() {
            // Ohne Referenz ist nichts bekannt. Das ist kein Fehler, aber ein
            // Zustand, den man kennen soll: Es sieht sonst aus, als hätte die
            // Erkennung versagt.
            tracing::warn!(
                faces = unassigned.with_embedding.len(),
                "keine benannten personen vorhanden — jedes gesicht bleibt unbekannt"
            );
        }

        let mut summary = RecognizeSummary {
            skipped: unassigned.without_embedding,
            dry_run: self.dry_run,
            ..RecognizeSummary::default()
        };

        for (face, embedding) in &unassigned.with_embedding {
            match recognize(embedding, &references, &self.settings) {
                Outcome::Assigned {
                    person,
                    reference,
                    distance,
                } => {
                    if self.dry_run {
                        // Kein Schreibaufruf, keine Rückfrage beim Bestand: Der
                        // Probelauf zählt, was er entschieden hat.
                        summary.assigned += 1;
                    } else if self
                        .store
                        .record_recognition(*face, person, reference, distance)?
                    {
                        summary.assigned += 1;
                    } else {
                        // Sollte nicht vorkommen: Der Bestand liefert nur
                        // offene Gesichter. Still übergehen wäre trotzdem
                        // falsch, weil die Summe sonst nicht stimmt.
                        tracing::warn!(
                            face = %face,
                            person = %person,
                            "gesicht war bereits zugeordnet — nicht überschrieben"
                        );
                        summary.skipped += 1;
                    }
                }
                Outcome::Ambiguous { first, second } => {
                    summary.ambiguous += 1;
                    // Kennungen statt Namen: Wer den Befehl absetzen kann, soll
                    // nicht erfahren, welche Personen im Bestand liegen
                    // (`constitution.md`, Security 3).
                    tracing::info!(
                        face = %face,
                        first = %first.0,
                        first_distance = first.1,
                        second = %second.0,
                        second_distance = second.1,
                        "mehrdeutig — nicht zugeordnet"
                    );
                }
                Outcome::Unknown { nearest } => {
                    summary.unknown += 1;
                    tracing::debug!(face = %face, nearest, "kein bekanntes gesicht in der schwelle");
                }
            }
        }

        summary.examined = summary.assigned + summary.ambiguous + summary.unknown;

        tracing::info!(
            examined = summary.examined,
            assigned = summary.assigned,
            ambiguous = summary.ambiguous,
            unknown = summary.unknown,
            skipped = summary.skipped,
            dry_run = summary.dry_run,
            "erkennung abgeschlossen"
        );

        Ok(summary)
    }

    /// Die Referenzen, gegen die entschieden wird — für Berichte und Tests.
    ///
    /// # Errors
    ///
    /// Liefert [`RecognizeError::Storage`], wenn der Bestand nicht erreichbar ist.
    pub fn references(&self) -> Result<Vec<Reference>, RecognizeError> {
        Ok(self.store.person_references(self.model, self.scope)?)
    }
}
