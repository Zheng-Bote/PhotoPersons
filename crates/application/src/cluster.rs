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
    cosine_distance, dbscan, effective_method, hdbscan,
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
    /// Das Verfahren, das angefordert war.
    pub requested: Method,
    /// Das Verfahren, das tatsächlich gelaufen ist.
    ///
    /// Weicht es vom angeforderten ab, hat der Rückfall gegriffen — die
    /// Zusammenfassung nennt beides, damit das nicht unbemerkt bleibt.
    pub method: Method,
}

impl ClusterSummary {
    /// Ob der Rückfall gegriffen hat.
    #[must_use]
    pub const fn fell_back(&self) -> bool {
        !matches!(
            (self.requested, self.method),
            (Method::Dbscan, Method::Dbscan) | (Method::Hdbscan, Method::Hdbscan)
        )
    }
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
    hdbscan_min_faces: usize,
}

impl std::fmt::Debug for ClusterService<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClusterService")
            .field("method", &self.method)
            .field("threshold", &self.threshold)
            .field("settings", &self.settings)
            .field("hdbscan_min_faces", &self.hdbscan_min_faces)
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
            // Kein Rückfall, solange niemand ihn verlangt: `new` bleibt die
            // einfache Verdrahtung, `with_hdbscan_min_faces` schaltet ihn ein.
            hdbscan_min_faces: 0,
        }
    }

    /// Setzt die Mindestzahl, unter der HDBSCAN auf DBSCAN zurückfällt.
    ///
    /// `0` schaltet den Rückfall ab.
    #[must_use]
    pub const fn with_hdbscan_min_faces(mut self, min_faces: usize) -> Self {
        self.hdbscan_min_faces = min_faces;
        self
    }

    /// Führt den Lauf aus.
    ///
    /// # Errors
    ///
    /// Liefert [`ClusterError::Storage`], wenn der Bestand nicht erreichbar ist,
    /// und [`ClusterError::Invalid`], wenn der Schwellwert unbrauchbar ist.
    pub fn run(&self) -> Result<ClusterSummary, ClusterError> {
        let vectors = self.store.embeddings_for_clustering(self.model)?;

        let method = effective_method(self.method, vectors.len(), self.hdbscan_min_faces);

        if vectors.is_empty() {
            tracing::info!(method = %method, "keine vektoren vorhanden");
            return Ok(ClusterSummary {
                requested: self.method,
                method,
                ..ClusterSummary::default()
            });
        }

        // Der Rückfall ist eine Entscheidung, die im Protokoll steht: Wer
        // hinterher ein anderes Verfahren erwartet hatte, soll es hier lesen.
        if method != self.method {
            tracing::warn!(
                requested = %self.method,
                actual = %method,
                faces = vectors.len(),
                min_faces = self.hdbscan_min_faces,
                "hdbscan fällt auf dbscan zurück: zu wenige gesichter für eine stabile hierarchie"
            );
        }

        let distance =
            |left: usize, right: usize| cosine_distance(&vectors[left].1, &vectors[right].1);

        let labels = match method {
            Method::Dbscan => dbscan(vectors.len(), self.threshold, self.settings, distance),
            Method::Hdbscan => hdbscan(vectors.len(), self.settings, distance),
        }
        .map_err(ClusterError::Invalid)?;

        tracing::info!(
            faces = vectors.len(),
            groups = labels.group_count(),
            noise = labels.noise_count(),
            method = %method,
            "gruppierung berechnet"
        );

        // Gespeichert wird das ausgeführte Verfahren. Wer später fragt, womit
        // eine Gruppe entstanden ist, bekommt die Wahrheit und nicht den Wunsch.
        let groups = self.persist(&labels, &vectors, method)?;

        Ok(ClusterSummary {
            faces: u64::try_from(vectors.len()).unwrap_or(u64::MAX),
            groups: u64::try_from(groups.len()).unwrap_or(0),
            largest: u64::try_from(groups.iter().map(Vec::len).max().unwrap_or(0)).unwrap_or(0),
            noise: u64::try_from(labels.noise_count()).unwrap_or(0),
            requested: self.method,
            method,
        })
    }

    /// Schreibt die Gruppen in den Bestand und gibt sie zurück.
    fn persist(
        &self,
        labels: &Labels,
        vectors: &[(FaceId, Embedding)],
        method: Method,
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
            .replace_clusters(self.model, &method.to_string(), &ordered)?;
        Ok(ordered)
    }
}
