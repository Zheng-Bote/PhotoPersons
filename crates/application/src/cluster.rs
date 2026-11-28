//! Anwendungsfall „Gesichter gruppieren“.
//!
//! Der Dienst lädt die Vektoren eines Embedding-Modells, gruppiert sie und
//! schreibt die Gruppen zurück. Die Verfahren selbst liegen als reine
//! Funktionen im Kern ([`photopersons_domain::cluster`]) — hier steht nur die
//! Verbindung zum Bestand und die Wahl des Verfahrens.
//!
//! Was der Lauf **nicht** tut: Er ordnet niemandem einen Namen zu und er
//! verschiebt keine Vektoren. Gesichter ohne Gruppe bleiben ohne Gruppe; sie
//! werden gezählt, nicht in die nächstbeste Gruppe gedrückt.

use photopersons_domain::{
    ClusterSettings, ClusterStore, Embedding, FaceId, Labels, Method, ModelName, StorageError,
    cosine_distance, dbscan, hdbscan,
};

/// Ergebnis eines Gruppierungslaufs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClusterSummary {
    /// Gesichter, die der Lauf betrachtet hat.
    pub faces: u64,
    /// Gefundene Gruppen.
    pub groups: u64,
    /// Gesichter in der größten Gruppe.
    pub largest: u64,
    /// Gesichter ohne Gruppe.
    pub noise: u64,
}

impl ClusterSummary {
    /// Ob jede betrachtete Gesicht in einer Gruppe oder als Rauschen gezählt ist.
    #[must_use]
    pub const fn is_consistent(&self) -> bool {
        self.noise <= self.faces
    }
}

/// Fehler beim Gruppieren.
#[derive(Debug)]
pub enum ClusterError {
    /// Der Bestand war nicht erreichbar.
    Storage(StorageError),
    /// Das Verfahren passt nicht zur Konfiguration.
    Invalid(String),
}

impl std::fmt::Display for ClusterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "{error}"),
            Self::Invalid(reason) => write!(f, "{reason}"),
        }
    }
}

impl std::error::Error for ClusterError {}

impl From<StorageError> for ClusterError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

/// Gruppiert Gesichter eines Embedding-Modells.
pub struct ClusterService<'a> {
    store: &'a dyn ClusterStore,
    model: &'a ModelName,
    method: Method,
    threshold: f32,
    settings: ClusterSettings,
}

impl std::fmt::Debug for ClusterService<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClusterService")
            .field("method", &self.method)
            .field("threshold", &self.threshold)
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl<'a> ClusterService<'a> {
    /// Verdrahtet Bestand und Verfahren.
    #[must_use]
    pub const fn new(
        store: &'a dyn ClusterStore,
        model: &'a ModelName,
        method: Method,
        threshold: f32,
        settings: ClusterSettings,
    ) -> Self {
        Self {
            store,
            model,
            method,
            threshold,
            settings,
        }
    }

    /// Führt den Lauf aus.
    ///
    /// # Errors
    ///
    /// Liefert [`ClusterError::Storage`], wenn der Bestand nicht erreichbar ist,
    /// und [`ClusterError::Invalid`], wenn der Schwellwert unbrauchbar ist.
    pub fn run(&self) -> Result<ClusterSummary, ClusterError> {
        let vectors = self.store.embeddings_for_clustering(self.model)?;

        if vectors.is_empty() {
            tracing::info!("keine vektoren vorhanden");
            return Ok(ClusterSummary::default());
        }

        let distance =
            |left: usize, right: usize| cosine_distance(&vectors[left].1, &vectors[right].1);

        let labels = match self.method {
            Method::Dbscan => dbscan(vectors.len(), self.threshold, self.settings, distance),
            Method::Hdbscan => hdbscan(vectors.len(), self.settings, distance),
        }
        .map_err(ClusterError::Invalid)?;

        tracing::info!(
            faces = vectors.len(),
            groups = labels.group_count(),
            noise = labels.noise_count(),
            method = %self.method,
            "gruppierung berechnet"
        );

        let groups = self.persist(&labels, &vectors)?;

        Ok(ClusterSummary {
            faces: u64::try_from(vectors.len()).unwrap_or(u64::MAX),
            groups: u64::try_from(groups.len()).unwrap_or(0),
            largest: u64::try_from(groups.iter().map(Vec::len).max().unwrap_or(0)).unwrap_or(0),
            noise: u64::try_from(labels.noise_count()).unwrap_or(0),
        })
    }

    /// Schreibt die Gruppen in den Bestand und gibt sie zurück.
    fn persist(
        &self,
        labels: &Labels,
        vectors: &[(FaceId, Embedding)],
    ) -> Result<Vec<Vec<FaceId>>, ClusterError> {
        let groups: Vec<Vec<FaceId>> = labels
            .groups()
            .into_iter()
            .map(|points| {
                let mut faces: Vec<_> = points.iter().map(|point| vectors[*point].0).collect();
                faces.sort_unstable();
                faces
            })
            .collect();

        // Nach Größe absteigend speichern: Die größte Gruppe bekommt die
        // kleinste Kennung, damit sie beim Ansehen zuerst erscheint.
        let mut ordered = groups.clone();
        ordered.sort_by_key(|faces| std::cmp::Reverse(faces.len()));

        self.store
            .replace_clusters(self.model, &self.method.to_string(), &ordered)?;
        Ok(ordered)
    }
}
