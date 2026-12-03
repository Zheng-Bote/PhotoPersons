//! Typisierte Konfiguration aus TOML.
//!
//! Die Konfiguration wird an genau einer Stelle gelesen und geprüft; alle
//! anderen Schichten bekommen den fertigen Typ. Defaults sind so gewählt, dass
//! ein Aufruf ohne Datei den sicheren Betrieb ergibt: EXIF aus, Backend `auto`,
//! also rein lokale Ausführung (`constitution.md`, Security 1 und 4).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Vollständige Konfiguration von PhotoPersons.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Ablage der Datenbank.
    pub database: Database,
    /// Modellgewichte für Detektion und Embedding.
    pub models: Models,
    /// Wahl des Inferenz-Backends.
    pub inference: Inference,
    /// Umgang mit EXIF-Daten.
    pub metadata: Metadata,
    /// Verfahren und Schwellwert der Gruppierung.
    pub clustering: Clustering,
    /// Einstellungen des Gesichtsdetektors.
    pub detector: Detector,
    /// Einstellungen des Embedding-Modells.
    pub embedding: Embedding,
    /// Schwellen der Zuordnung zu bekannten Personen.
    pub recognition: Recognition,
    /// Plugins und ihre Grenzen.
    pub plugins: Plugins,
}

impl Config {
    /// Lädt die Konfiguration aus einer TOML-Datei.
    ///
    /// # Errors
    ///
    /// Liefert [`ConfigError::Read`], wenn die Datei nicht lesbar ist,
    /// [`ConfigError::Parse`] bei ungültigem TOML und [`ConfigError::Invalid`],
    /// wenn ein Wert die fachliche Prüfung nicht besteht. Jede Variante nennt
    /// den Dateipfad, die letzten beiden zusätzlich das betroffene Feld.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        let raw = fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source: source.to_string(),
        })?;
        Self::from_toml_str(&raw, path)
    }

    /// Liest die Konfiguration aus einem TOML-Text.
    ///
    /// # Errors
    ///
    /// Wie [`Config::load`], mit `origin` als Pfad in der Fehlermeldung.
    pub fn from_toml_str(raw: &str, origin: &Path) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(raw).map_err(|source| ConfigError::Parse {
            path: origin.to_path_buf(),
            field: offending_field(&source, raw),
            source: source.to_string(),
        })?;
        config.validate(origin)?;
        Ok(config)
    }

    fn validate(&self, origin: &Path) -> Result<(), ConfigError> {
        let invalid = |field: &str, reason: &str| ConfigError::Invalid {
            path: origin.to_path_buf(),
            field: field.to_owned(),
            reason: reason.to_owned(),
        };

        if self.database.path.trim().is_empty() {
            return Err(invalid("database.path", "Der Pfad ist leer."));
        }
        if self.models.detector.trim().is_empty() {
            return Err(invalid("models.detector", "Der Modellname ist leer."));
        }
        if self.models.embedding.trim().is_empty() {
            return Err(invalid("models.embedding", "Der Modellname ist leer."));
        }
        if !self.clustering.threshold.is_finite()
            || !(0.0..=2.0).contains(&self.clustering.threshold)
        {
            return Err(invalid(
                "clustering.threshold",
                "Der Schwellwert muss zwischen 0.0 und 2.0 liegen.",
            ));
        }
        if self.clustering.min_points == 0 {
            return Err(invalid(
                "clustering.min_points",
                "Die Mindestzahl muss größer als null sein.",
            ));
        }
        if self.clustering.min_cluster_size < 2 {
            return Err(invalid(
                "clustering.min_cluster_size",
                "Eine Gruppe braucht mindestens zwei Gesichter.",
            ));
        }
        if self.clustering.hdbscan_min_faces == 1 {
            return Err(invalid(
                "clustering.hdbscan_min_faces",
                "Entweder 0 (kein Rückfall) oder mindestens 2.",
            ));
        }

        self.validate_recognition(origin)?;
        self.validate_plugins(origin)?;
        self.validate_detector(origin)?;
        self.validate_embedding(origin)?;
        Ok(())
    }

    /// Prüft die Einstellungen des Gesichtsdetektors.
    fn validate_detector(&self, origin: &Path) -> Result<(), ConfigError> {
        let invalid = |field: &str, reason: &str| ConfigError::Invalid {
            path: origin.to_path_buf(),
            field: field.to_owned(),
            reason: reason.to_owned(),
        };

        if self.detector.size == 0 || self.detector.size > 4096 {
            return Err(invalid(
                "detector.size",
                "Die Modellgröße muss zwischen 1 und 4096 liegen.",
            ));
        }
        if self
            .detector
            .std
            .iter()
            .any(|value| !value.is_finite() || *value == 0.0)
        {
            return Err(invalid(
                "detector.std",
                "Die Streuung muss endlich und ungleich null sein.",
            ));
        }
        if self.detector.mean.iter().any(|value| !value.is_finite()) {
            return Err(invalid(
                "detector.mean",
                "Der Mittelwert muss endlich sein.",
            ));
        }
        if !(0.0..=1.0).contains(&self.detector.score_threshold) {
            return Err(invalid(
                "detector.score_threshold",
                "Der Schwellwert muss zwischen 0.0 und 1.0 liegen.",
            ));
        }
        if !(0.0..=1.0).contains(&self.detector.nms_iou) {
            return Err(invalid(
                "detector.nms_iou",
                "Die Überlappung muss zwischen 0.0 und 1.0 liegen.",
            ));
        }
        if self.detector.strides.contains(&0) {
            return Err(invalid(
                "detector.strides",
                "Jede Schrittweite muss größer als null sein.",
            ));
        }
        if self
            .detector
            .aspect_ratios
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
        {
            return Err(invalid(
                "detector.aspect_ratios",
                "Seitenverhältnisse müssen endlich und größer als null sein.",
            ));
        }
        if self
            .detector
            .min_sizes
            .iter()
            .flatten()
            .any(|value| !value.is_finite() || *value <= 0.0)
        {
            return Err(invalid(
                "detector.min_sizes",
                "Ankergrößen müssen endlich und größer als null sein.",
            ));
        }
        if self
            .detector
            .variance
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
        {
            return Err(invalid(
                "detector.variance",
                "Varianzen müssen endlich und größer als null sein.",
            ));
        }
        Ok(())
    }

    /// Prüft die Einstellungen des Embedding-Modells.
    fn validate_embedding(&self, origin: &Path) -> Result<(), ConfigError> {
        let invalid = |field: &str, reason: &str| ConfigError::Invalid {
            path: origin.to_path_buf(),
            field: field.to_owned(),
            reason: reason.to_owned(),
        };

        if self.embedding.size == 0 || self.embedding.size > 1024 {
            return Err(invalid(
                "embedding.size",
                "Die Modellgröße muss zwischen 1 und 1024 liegen.",
            ));
        }
        if self.embedding.mean.iter().any(|value| !value.is_finite()) {
            return Err(invalid(
                "embedding.mean",
                "Der Mittelwert muss endlich sein.",
            ));
        }
        if self
            .embedding
            .std
            .iter()
            .any(|value| !value.is_finite() || *value == 0.0)
        {
            return Err(invalid(
                "embedding.std",
                "Die Streuung muss endlich und ungleich null sein.",
            ));
        }
        if self.embedding.dimensions == 0 || self.embedding.dimensions > 4096 {
            return Err(invalid(
                "embedding.dimensions",
                "Die Dimension muss zwischen 1 und 4096 liegen.",
            ));
        }
        Ok(())
    }

    /// Prüft die Schwellen der Erkennung.
    ///
    /// Ein Abstand außerhalb 0..2 ist kein Abstand; ein nicht-endlicher Wert
    /// vergiftet jeden Vergleich, ohne dass es auffällt.
    fn validate_recognition(&self, origin: &Path) -> Result<(), ConfigError> {
        let invalid = |field: &str, reason: &str| ConfigError::Invalid {
            path: origin.to_path_buf(),
            field: field.to_owned(),
            reason: reason.to_owned(),
        };

        if !self.recognition.threshold.is_finite()
            || !(0.0..=2.0).contains(&self.recognition.threshold)
        {
            return Err(invalid(
                "recognition.threshold",
                "Der Abstand muss zwischen 0 und 2 liegen.",
            ));
        }
        if !self.recognition.ambiguity_margin.is_finite()
            || !(0.0..=2.0).contains(&self.recognition.ambiguity_margin)
        {
            return Err(invalid(
                "recognition.ambiguity_margin",
                "Der Spielraum muss zwischen 0 und 2 liegen.",
            ));
        }
        Ok(())
    }

    /// Prüft die Plugin-Angaben.
    ///
    /// Ein Plugin ohne Rechenzeit oder ohne Speicher kann nicht laufen; der
    /// Fehler soll beim Laden der Konfiguration auffallen, nicht erst beim
    /// ersten Export.
    fn validate_plugins(&self, origin: &Path) -> Result<(), ConfigError> {
        let invalid = |field: &str, reason: &str| ConfigError::Invalid {
            path: origin.to_path_buf(),
            field: field.to_owned(),
            reason: reason.to_owned(),
        };

        // Ohne Plugin braucht keine Grenze zu greifen. `embedding` gehört in
        // diese Bedingung: Vor ADR 0002 fehlte die Kategorie hier, und eine
        // Konfiguration mit nur einem Embedding-Plugin wurde ungeprüft geladen.
        if !self.plugins.any_configured() {
            return Ok(());
        }
        if self.plugins.fuel == 0 {
            return Err(invalid(
                "plugins.fuel",
                "Ein Plugin braucht mehr als null Fuel.",
            ));
        }
        if self.plugins.memory_mb == 0 {
            return Err(invalid(
                "plugins.memory_mb",
                "Ein Plugin braucht mehr als null Megabyte.",
            ));
        }

        // Die eigenen Werte je Kategorie: null ist nie eine Grenze, sondern
        // ein Tippfehler oder ein vergessenes Feld.
        for category in Category::ALL {
            let limit = self.plugins.limits.get(category);
            if limit.fuel == Some(0) {
                return Err(invalid(
                    &format!("plugins.limits.{category}.fuel"),
                    "Ein Plugin braucht mehr als null Fuel.",
                ));
            }
            if limit.memory_mb == Some(0) {
                return Err(invalid(
                    &format!("plugins.limits.{category}.memory_mb"),
                    "Ein Plugin braucht mehr als null Megabyte.",
                ));
            }
        }
        Ok(())
    }
}

/// Ablage der Datenbank.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Database {
    /// Pfad zur SQLite-Datei.
    pub path: String,
}

impl Default for Database {
    fn default() -> Self {
        Self {
            path: "photopersons.db".to_owned(),
        }
    }
}

/// Modellgewichte; sie werden nie einkompiliert.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Models {
    /// Dateiname des Detektormodells, etwa `retinaface.onnx`.
    pub detector: String,
    /// Dateiname des Embedding-Modells, etwa `arcface.onnx`.
    pub embedding: String,
}

impl Default for Models {
    fn default() -> Self {
        Self {
            detector: "retinaface.onnx".to_owned(),
            embedding: "arcface.onnx".to_owned(),
        }
    }
}

/// Einstellungen des Gesichtsdetektors.
///
/// Alles, was ein anderes Detektormodell braucht, ist hier einstellbar: Größe,
/// Normalisierung, Schwellwerte. Ein Modellwechsel ist damit eine
/// Konfigurationsänderung (`constitution.md`, Architektur 3 und 4).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Detector {
    /// Kantenlänge, die das Modell erwartet.
    pub size: u32,
    /// Mittelwert je Farbkanal vor der Normalisierung.
    pub mean: [f32; 3],
    /// Streuung je Farbkanal vor der Normalisierung.
    pub std: [f32; 3],
    /// Mindestzuversicht, ab der ein Gesicht als gefunden gilt.
    pub score_threshold: f32,
    /// Überlappung, ab der eine Box beim NMS verworfen wird.
    pub nms_iou: f32,
    /// Obergrenze der Gesichter je Foto.
    pub max_faces: usize,
    /// Schrittweiten der drei Feature-Ebenen.
    pub strides: [u32; 3],
    /// Kleinste Ankergrößen je Ebene.
    pub min_sizes: [[f32; 2]; 3],
    /// Seitenverhältnisse der Anker.
    pub aspect_ratios: Vec<f32>,
    /// Varianzen für Mittelpunkt und Größe.
    pub variance: [f32; 2],
    /// Wie die Zuversicht aus der Modellausgabe zu lesen ist.
    pub confidence: Confidence,
    /// Kanalreihenfolge, die das Modell erwartet.
    pub channel_order: Channel,
}

/// Auslegung der Zuversicht aus dem zweiten Modelltensor.
///
/// Die Referenzfamilie (biubug6/Pytorch_Retinaface) endet mit einer
/// Softmax-Schicht; andere Exporte geben rohe Logits aus. Wer das verwechselt,
/// bekommt plausible Zahlen mit falscher Skala.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    /// Der zweite Wert je Anker ist bereits eine Wahrscheinlichkeit.
    #[default]
    Softmax,
    /// Die beiden Werte sind rohe Logits.
    Logits,
}

impl std::fmt::Display for Confidence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Softmax => f.write_str("softmax"),
            Self::Logits => f.write_str("logits"),
        }
    }
}

/// Reihenfolge der Farbkanäle im Modelltensor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Rot, Grün, Blau.
    Rgb,
    /// Blau, Grün, Rot — wie in der Referenzfamilie.
    #[default]
    Bgr,
}

impl std::fmt::Display for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rgb => f.write_str("rgb"),
            Self::Bgr => f.write_str("bgr"),
        }
    }
}

impl Default for Detector {
    fn default() -> Self {
        Self {
            size: 640,
            // Mittelwert der Referenzfamilie, in der dort erwarteten
            // Reihenfolge (BGR).
            mean: [104.0, 117.0, 123.0],
            std: [1.0, 1.0, 1.0],
            score_threshold: 0.5,
            nms_iou: 0.4,
            max_faces: 750,
            strides: [8, 16, 32],
            min_sizes: [[16.0, 32.0], [64.0, 128.0], [256.0, 512.0]],
            aspect_ratios: vec![1.0],
            variance: [0.1, 0.2],
            confidence: Confidence::Softmax,
            channel_order: Channel::Bgr,
        }
    }
}

/// Einstellungen des Embedding-Modells.
///
/// Die Vorlage (112×112, ausgerichtet an fünf Landmarken) ist Teil des Modells,
/// nicht des Codes: Ein anderes Embedding-Netz kann eine andere Größe und andere
/// Normalisierung erwarten (`constitution.md`, Architektur 3 und 4).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Embedding {
    /// Kantenlänge des ausgerichteten Ausschnitts.
    pub size: u32,
    /// Mittelwert je Farbkanal vor der Normalisierung.
    pub mean: [f32; 3],
    /// Streuung je Farbkanal vor der Normalisierung.
    pub std: [f32; 3],
    /// Erwartete Dimension des Vektors.
    pub dimensions: usize,
}

impl Default for Embedding {
    fn default() -> Self {
        Self {
            size: 112,
            // ArcFace-Referenz: (pixel − 127.5) / 127.5.
            mean: [127.5, 127.5, 127.5],
            std: [127.5, 127.5, 127.5],
            dimensions: 512,
        }
    }
}

/// Wahl des Inferenz-Backends.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Inference {
    /// Gewünschtes Backend; `auto` wählt zur Laufzeit das beste verfügbare.
    pub backend: Backend,
}

impl Default for Inference {
    fn default() -> Self {
        Self {
            backend: Backend::Auto,
        }
    }
}

/// Unterstützte Inferenz-Backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// Bestes verfügbares Backend, ersatzweise CPU.
    Auto,
    /// Nur CPU.
    Cpu,
    /// Metal auf Apple Silicon.
    Metal,
    /// CUDA auf Linux.
    Cuda,
    /// ROCm auf Linux.
    Rocm,
    /// OpenVINO auf Linux.
    #[serde(rename = "openvino")]
    OpenVino,
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Auto => "auto",
            Self::Cpu => "cpu",
            Self::Metal => "metal",
            Self::Cuda => "cuda",
            Self::Rocm => "rocm",
            Self::OpenVino => "openvino",
        };
        f.write_str(name)
    }
}

/// Umgang mit EXIF-Daten.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Metadata {
    /// EXIF lesen; standardmäßig aus.
    pub enable_exif: bool,
}

/// Verfahren und Schwellwert der Gruppierung.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Clustering {
    /// Verfahren der Gruppierung.
    pub method: Method,
    /// Kosinusabstand, bis zu dem zwei Gesichter als Nachbarn gelten.
    ///
    /// Wirkt nur bei `dbscan` als fester Radius. HDBSCAN leitet die Dichte aus
    /// den Daten ab und braucht ihn nicht.
    pub threshold: f32,
    /// Punkte, die eine Nachbarschaft braucht (sich selbst eingeschlossen).
    pub min_points: usize,
    /// Kleinste zulässige Gruppengröße bei HDBSCAN.
    pub min_cluster_size: usize,
    /// Unter dieser Zahl von Gesichtern fällt HDBSCAN auf DBSCAN zurück.
    ///
    /// Bei wenigen Punkten ist die Dichtehierarchie zu dünn, und die
    /// Einzelverknüpfung springt über Brücken zwischen Personen. Gemessen auf
    /// 20 echten Gesichtern: HDBSCAN erzeugte dort in jeder Einstellung falsche
    /// Gruppen, DBSCAN keine. `0` schaltet den Rückfall ab.
    pub hdbscan_min_faces: usize,
}

impl Default for Clustering {
    fn default() -> Self {
        Self {
            method: Method::Hdbscan,
            threshold: 0.45,
            min_points: 3,
            min_cluster_size: 3,
            hdbscan_min_faces: 200,
        }
    }
}

/// Ausgabe-Plugins und ihre Grenzen.
///
/// Ein Plugin ist eine lokale `.wasm`-Komponente. Leer heißt: das eingebaute
/// Verhalten. Es gibt keinen Vorgabepfad und keinen Download — ein Plugin
/// entsteht nur durch eine Zeile in der Konfiguration.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Plugins {
    /// Pfad zur Ausgabe-Komponente; leer = eingebautes JSON.
    pub export: String,
    /// Pfad zur Gruppierungs-Komponente; leer = eingebaute Verfahren.
    pub clustering: String,
    /// Pfad zur Embedding-Komponente; leer = eingebautes ArcFace.
    pub embedding: String,
    /// Gewichte für die Embedding-Komponente; leer = der Gast bekommt keine.
    ///
    /// Getrennt von `models.embedding`, weil ein Plugin ein anderes Modell
    /// benutzen darf als der Kern — das ist der Zweck der Kategorie
    /// (`constitution.md`, Architektur 4).
    pub embedding_model: String,
    /// Rechenzeitgrenze je Aufruf, in Fuel — der Rückfall für Kategorien ohne
    /// eigenen Eintrag unter [`Plugins::limits`].
    ///
    /// Eine Obergrenze gegen Endlosschleifen, keine Laufzeitzusage: Wie viel
    /// Fuel ein Plugin braucht, hängt von seinem Code ab. Gemessen unterscheidet
    /// sich der Verbrauch je Millisekunde um Faktor 22 — je nachdem, ob der
    /// Gast skalar rechnet oder SIMD.
    pub fuel: u64,
    /// Speichergrenze des Gasts in Megabyte — der Rückfall.
    pub memory_mb: u64,
    /// Grenzen je Kategorie; ein fehlendes Feld fällt auf die gemeinsamen Werte
    /// zurück (ADR 0002).
    pub limits: Limits,
}

impl Plugins {
    /// Die Rechenzeitgrenze für eine Kategorie.
    ///
    /// Eigener Wert vor gemeinsamem — die Reihenfolge steht hier und nur hier,
    /// damit sie nicht an jeder Aufrufstelle neu entschieden wird.
    #[must_use]
    pub fn fuel_for(&self, category: Category) -> u64 {
        self.limits.get(category).fuel.unwrap_or(self.fuel)
    }

    /// Die Speichergrenze für eine Kategorie, in Megabyte.
    #[must_use]
    pub fn memory_mb_for(&self, category: Category) -> u64 {
        self.limits
            .get(category)
            .memory_mb
            .unwrap_or(self.memory_mb)
    }

    /// Ob irgendeine Kategorie eine Komponente nennt.
    ///
    /// Die Grenzprüfung hängt daran: Ohne Plugin braucht sie nicht zu greifen.
    #[must_use]
    pub fn any_configured(&self) -> bool {
        !self.export.trim().is_empty()
            || !self.clustering.trim().is_empty()
            || !self.embedding.trim().is_empty()
    }
}

impl Default for Plugins {
    fn default() -> Self {
        Self {
            export: String::new(),
            clustering: String::new(),
            embedding: String::new(),
            embedding_model: String::new(),
            fuel: 100_000_000,
            memory_mb: 64,
            limits: Limits::default(),
        }
    }
}

/// Die Kategorien, für die eigene Grenzen gesetzt werden können.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// Ausgabe-Formate.
    Export,
    /// Gruppierungs-Verfahren.
    Clustering,
    /// Embedding-Verfahren.
    Embedding,
}

impl Category {
    /// Alle Kategorien.
    pub const ALL: [Self; 3] = [Self::Export, Self::Clustering, Self::Embedding];

    /// Der Name in der Konfiguration und in Meldungen.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Export => "export",
            Self::Clustering => "clustering",
            Self::Embedding => "embedding",
        }
    }
}

impl std::fmt::Display for Category {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Grenzen einer Kategorie; jede Angabe ist freiwillig.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limit {
    /// Rechenzeitgrenze; `None` heißt: der gemeinsame Wert gilt.
    pub fuel: Option<u64>,
    /// Speichergrenze; `None` heißt: der gemeinsame Wert gilt.
    pub memory_mb: Option<u64>,
}

/// Grenzen je Kategorie.
///
/// Fehlt der Abschnitt ganz, gelten für alle Kategorien die gemeinsamen Werte
/// aus [`Plugins`] — eine Konfiguration von vor ADR 0002 bleibt damit gültig.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Grenzen der Ausgabe-Kategorie.
    pub export: Limit,
    /// Grenzen der Gruppierungs-Kategorie.
    pub clustering: Limit,
    /// Grenzen der Embedding-Kategorie.
    pub embedding: Limit,
}

impl Limits {
    /// Die Grenzen einer Kategorie.
    #[must_use]
    pub const fn get(&self, category: Category) -> Limit {
        match category {
            Category::Export => self.export,
            Category::Clustering => self.clustering,
            Category::Embedding => self.embedding,
        }
    }
}

/// Schwellen der Erkennung bekannter Personen.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Recognition {
    /// Kosinusabstand, bis zu dem ein Gesicht einer Person zugeordnet wird.
    ///
    /// Vorgabe 0,68. Der Wert stammt aus der Messung vom 2026-11-28: 190 Paare,
    /// zweigipflige Verteilung mit einer Lücke zwischen 0,60 und 0,75. Er liegt
    /// in der Mitte der Lücke. **Begründet, nicht gemessen** — für eine
    /// Trefferquote bräuchte es einen beschrifteten Bestand, den es nicht gibt.
    pub threshold: f32,
    /// Mindestabstand zwischen erster und zweiter Person, damit entschieden wird.
    ///
    /// Liegen zwei Personen enger beieinander, ist die Entscheidung ein
    /// Münzwurf; dann wird nicht zugeordnet. `0` schaltet die Prüfung ab.
    pub ambiguity_margin: f32,
    /// Welche Gesichter als Referenz dienen.
    pub references: ReferenceScope,
}

impl Default for Recognition {
    fn default() -> Self {
        Self {
            threshold: 0.68,
            ambiguity_margin: 0.02,
            references: ReferenceScope::Assigned,
        }
    }
}

/// Welche Gesichter als Referenz dienen dürfen.
///
/// `assigned` ist die sichere Vorgabe: Nur was ausdrücklich einer Person
/// zugeordnet wurde, zählt. Mit `all` wird auch eine erkannte Zuordnung zur
/// Referenz — das erhöht die Reichweite und zieht eine falsche Zuordnung
/// dauerhaft mit, weil sie weitere Gesichter anzieht.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReferenceScope {
    /// Nur von Hand zugeordnete Gesichter.
    #[default]
    Assigned,
    /// Auch erkannte Gesichter.
    All,
}

impl std::fmt::Display for ReferenceScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Assigned => f.write_str("assigned"),
            Self::All => f.write_str("all"),
        }
    }
}

/// Unterstützte Gruppierungsverfahren.
///
/// Agglomeratives Clustering steht in `data/prompt.md` als optional; es ist
/// nicht umgesetzt und deshalb auch nicht wählbar. Ein Konfigurationswert, den
/// das Programm nicht kennt, ist ein Fehler — kein stiller Rückfall.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// HDBSCAN, dichtebasiert mit variabler Dichte.
    #[default]
    Hdbscan,
    /// DBSCAN, dichtebasiert mit fester Dichte.
    Dbscan,
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Hdbscan => "hdbscan",
            Self::Dbscan => "dbscan",
        };
        f.write_str(name)
    }
}

/// Fehler beim Lesen oder Prüfen der Konfiguration.
///
/// Jede Variante nennt den Pfad der Datei; `Parse` und `Invalid` nennen
/// zusätzlich das Feld, damit der Fehler ohne Blick in die Datei zu beheben ist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// Die Datei konnte nicht gelesen werden.
    Read {
        /// Pfad der Konfigurationsdatei.
        path: PathBuf,
        /// Ursache des Lesefehlers.
        source: String,
    },
    /// Die Datei war kein gültiges TOML oder enthielt unbekannte Felder.
    Parse {
        /// Pfad der Konfigurationsdatei.
        path: PathBuf,
        /// Betroffenes Feld, soweit aus dem Fehler ableitbar.
        field: Option<String>,
        /// Meldung des TOML-Parsers.
        source: String,
    },
    /// Ein Wert bestand die fachliche Prüfung nicht.
    Invalid {
        /// Pfad der Konfigurationsdatei.
        path: PathBuf,
        /// Betroffenes Feld in Punktnotation, etwa `plugins.limits.embedding.fuel`.
        field: String,
        /// Grund der Ablehnung.
        reason: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(
                f,
                "Die Konfiguration {} ist nicht lesbar: {source}",
                path.display()
            ),
            Self::Parse {
                path,
                field,
                source,
            } => {
                write!(f, "Die Konfiguration {} ist ungültig", path.display())?;
                match field {
                    Some(field) => write!(f, " (Feld `{field}`): {source}"),
                    None => write!(f, ": {source}"),
                }
            }
            Self::Invalid {
                path,
                field,
                reason,
            } => write!(
                f,
                "Die Konfiguration {} ist ungültig (Feld `{field}`): {reason}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Ermittelt das Feld, das den Parse-Fehler ausgelöst hat.
///
/// Serde nennt unbekannte Felder in der Meldung; für alle anderen Fehler wird
/// die Zeile über den Span des Parsers bestimmt und der Schlüssel davor gelesen.
fn offending_field(error: &toml::de::Error, raw: &str) -> Option<String> {
    let message = error.to_string();
    if let Some(rest) = message.split("unknown field `").nth(1) {
        return rest.split('`').next().map(str::to_owned);
    }
    if let Some(rest) = message.split("missing field `").nth(1) {
        return rest.split('`').next().map(str::to_owned);
    }

    let span = error.span()?;
    let offset = span.start.min(raw.len());
    let line_start = raw[..offset].rfind('\n').map_or(0, |index| index + 1);
    let line = raw[line_start..].lines().next()?;
    let key = line.split('=').next()?.trim().trim_matches('"').trim();
    if key.is_empty() {
        None
    } else {
        Some(key.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn temp_file(name: &str, content: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("photopersons-{name}-{}.toml", std::process::id()));
        let mut file = fs::File::create(&path).expect("Testdatei anlegen");
        file.write_all(content.as_bytes())
            .expect("Testdatei füllen");
        path
    }

    // workspace-scaffold AC-3: Ohne Datei gelten sichere Defaults.
    #[test]
    fn defaults_are_safe() {
        let config = Config::default();
        assert!(!config.metadata.enable_exif);
        assert_eq!(config.inference.backend, Backend::Auto);
        assert_eq!(config.clustering.method, Method::Hdbscan);
    }

    // workspace-scaffold AC-3: Eine gültige Datei wird geladen und typisiert.
    #[test]
    fn valid_file_is_loaded() {
        let path = temp_file(
            "valid",
            r#"
[metadata]
enable_exif = true

[inference]
backend = "metal"
"#,
        );
        let config = Config::load(&path).expect("gültige Konfiguration");
        assert!(config.metadata.enable_exif);
        assert_eq!(config.inference.backend, Backend::Metal);
        let _ = fs::remove_file(path);
    }

    // workspace-scaffold AC-3: Ungültige Werte nennen Datei und Feld.
    #[test]
    fn invalid_value_names_file_and_field() {
        let path = temp_file(
            "invalid",
            r"
[clustering]
threshold = 9.5
",
        );
        let error = Config::load(&path).expect_err("Schwellwert außerhalb des Bereichs");
        let message = error.to_string();
        assert!(message.contains("invalid"), "{message}");
        assert!(message.contains("clustering.threshold"), "{message}");
        let _ = fs::remove_file(path);
    }

    // workspace-scaffold AC-3: Unbekannte Felder werden nicht stillschweigend
    // geschluckt, sondern mit Feldnamen gemeldet.
    #[test]
    fn unknown_field_names_the_field() {
        let path = temp_file(
            "unknown",
            r"
[inference]
quantum_acceleration = true
",
        );
        let error = Config::load(&path).expect_err("unbekanntes Feld");
        let message = error.to_string();
        assert!(message.contains("unknown"), "{message}");
        assert!(message.contains("quantum_acceleration"), "{message}");
        let _ = fs::remove_file(path);
    }

    // detector-accuracy AC-3: Ein unbekannter Wert für `confidence` oder
    // `channel_order` wird gemeldet, mit Datei und Feld.
    #[test]
    fn unknown_detector_choice_names_file_and_field() {
        let path = temp_file(
            "detector-confidence",
            r#"
[detector]
confidence = "sigmoid"
"#,
        );
        let error = Config::load(&path).expect_err("unbekannter Wert");
        let message = error.to_string();
        assert!(message.contains("detector-confidence"), "{message}");
        assert!(message.contains("confidence"), "{message}");
        let _ = fs::remove_file(path);

        let path = temp_file(
            "detector-channel",
            r#"
[detector]
channel_order = "ycbcr"
"#,
        );
        let error = Config::load(&path).expect_err("unbekannter Wert");
        let message = error.to_string();
        assert!(message.contains("detector-channel"), "{message}");
        assert!(message.contains("channel_order"), "{message}");
        let _ = fs::remove_file(path);
    }

    // detector-accuracy AC-3 / face-embedding AC-4: Werte außerhalb ihres
    // Bereichs werden abgelehnt, mit Feldnamen. Ohne diese Prüfung findet ein
    // Schwellwert von 1.5 entweder alles oder nichts, und eine Streuung von
    // null erzeugt NaN-Tensoren — beides fällt erst im Betrieb auf.
    #[test]
    fn detector_values_are_validated() {
        for (name, body, field) in [
            (
                "detector-score",
                "[detector]\nscore_threshold = 1.5\n",
                "detector.score_threshold",
            ),
            (
                "detector-iou",
                "[detector]\nnms_iou = -0.2\n",
                "detector.nms_iou",
            ),
            ("detector-size", "[detector]\nsize = 0\n", "detector.size"),
            (
                "detector-std",
                "[detector]\nstd = [1.0, 0.0, 1.0]\n",
                "detector.std",
            ),
        ] {
            let path = temp_file(name, body);
            let error = Config::load(&path).expect_err(name);
            let message = error.to_string();
            assert!(message.contains(field), "{name}: {message}");
            let _ = fs::remove_file(path);
        }
    }

    // face-clustering AC-6: Verfahren und Mindestgrößen kommen aus der
    // Konfiguration — nicht aus stillen Vorgaben im Code.
    #[test]
    fn clustering_parameters_are_read_from_the_file() {
        let path = temp_file(
            "clustering",
            "[clustering]\nmethod = \"dbscan\"\nthreshold = 0.3\nmin_points = 2\nmin_cluster_size = 4\n",
        );
        let config = Config::load(&path).expect("gültige Konfiguration");
        assert_eq!(config.clustering.method, Method::Dbscan);
        assert!((config.clustering.threshold - 0.3).abs() < 1e-6);
        assert_eq!(config.clustering.min_points, 2);
        assert_eq!(config.clustering.min_cluster_size, 4);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn clustering_fallback_default_is_documented() {
        // clustering-fallback AC-5: Die Vorgabe ist Teil des Vertrags.
        assert_eq!(Config::default().clustering.hdbscan_min_faces, 200);
    }

    // face-recognition AC-1: Die Schwelle steht auf 0,68 und ist dokumentiert
    // begründet, nicht geraten — der Wert ist Teil des Vertrags.
    #[test]
    fn recognition_threshold_defaults_to_068() {
        let config = Config::default();
        assert!((config.recognition.threshold - 0.68).abs() < f32::EPSILON);
        assert!((config.recognition.ambiguity_margin - 0.02).abs() < f32::EPSILON);
    }

    // face-recognition AC-9: Die Vorgabe nimmt nur benannte Gesichter als
    // Referenz, damit eine Zuordnung keine weiteren nachzieht.
    #[test]
    fn reference_scope_defaults_to_assigned() {
        assert_eq!(
            Config::default().recognition.references,
            ReferenceScope::Assigned
        );
    }

    // face-recognition AC-9: Die weitere Variante ist wählbar.
    #[test]
    fn reference_scope_is_read_from_the_file() {
        let path = temp_file("recognition-scope", "[recognition]\nreferences = \"all\"\n");
        let config = Config::load(&path).expect("gültige Konfiguration");
        let _ = fs::remove_file(&path);
        assert_eq!(config.recognition.references, ReferenceScope::All);
    }

    // face-recognition AC-1: Die Schwelle kommt aus der Datei.
    #[test]
    fn recognition_threshold_is_read_from_the_file() {
        let path = temp_file(
            "recognition-threshold",
            "[recognition]\nthreshold = 0.55\nambiguity_margin = 0.05\n",
        );
        let config = Config::load(&path).expect("gültige Konfiguration");
        let _ = fs::remove_file(&path);
        assert!((config.recognition.threshold - 0.55).abs() < f32::EPSILON);
        assert!((config.recognition.ambiguity_margin - 0.05).abs() < f32::EPSILON);
    }

    // face-recognition AC-1: Ein Abstand außerhalb 0..2 wird mit Feldnamen
    // abgelehnt.
    #[test]
    fn recognition_threshold_out_of_range_names_the_field() {
        let path = temp_file("recognition-range", "[recognition]\nthreshold = 3.5\n");
        let error = Config::load(&path).expect_err("unbrauchbarer Wert");
        let _ = fs::remove_file(&path);
        let message = error.to_string();
        assert!(message.contains("recognition.threshold"), "{message}");
    }

    // face-recognition AC-1: Ein nicht-endlicher Wert würde jeden Vergleich
    // vergiften und wird deshalb abgelehnt.
    #[test]
    fn recognition_threshold_must_be_finite() {
        let path = temp_file("recognition-nan", "[recognition]\nthreshold = nan\n");
        let error = Config::load(&path).expect_err("unbrauchbarer Wert");
        let _ = fs::remove_file(&path);
        let message = error.to_string();
        assert!(message.contains("recognition.threshold"), "{message}");
    }

    // face-recognition AC-1: Auch der Spielraum wird geprüft.
    #[test]
    fn recognition_margin_out_of_range_names_the_field() {
        let path = temp_file(
            "recognition-margin",
            "[recognition]\nambiguity_margin = -1.0\n",
        );
        let error = Config::load(&path).expect_err("unbrauchbarer Wert");
        let _ = fs::remove_file(&path);
        let message = error.to_string();
        assert!(
            message.contains("recognition.ambiguity_margin"),
            "{message}"
        );
    }

    #[test]
    fn clustering_fallback_value_is_validated() {
        // clustering-fallback AC-5: Ein Wert von 1 ist weder ein sinnvoller
        // Rückfall noch "aus"; er wird mit Feldnamen abgelehnt.
        let path = temp_file("hdbscan-min-faces", "[clustering]\nhdbscan_min_faces = 1\n");
        let error = Config::load(&path).expect_err("unbrauchbarer Wert");
        let message = error.to_string();
        assert!(
            message.contains("clustering.hdbscan_min_faces"),
            "{message}"
        );
        let _ = fs::remove_file(path);

        // 0 und 200 sind gültig.
        for (name, body) in [
            ("fallback-off", "[clustering]\nhdbscan_min_faces = 0\n"),
            ("fallback-on", "[clustering]\nhdbscan_min_faces = 200\n"),
        ] {
            let path = temp_file(name, body);
            Config::load(&path).expect(name);
            let _ = fs::remove_file(path);
        }
    }

    #[test]
    fn clustering_defaults_are_usable() {
        let config = Config::default();
        assert_eq!(config.clustering.method, Method::Hdbscan);
        assert_eq!(config.clustering.min_points, 3);
        assert_eq!(config.clustering.min_cluster_size, 3);
    }

    #[test]
    fn unknown_clustering_method_is_rejected() {
        let path = temp_file(
            "clustering-method",
            "[clustering]\nmethod = \"agglomerative\"\n",
        );
        let error = Config::load(&path).expect_err("unbekanntes Verfahren");
        let message = error.to_string();
        assert!(message.contains("method"), "{message}");
        let _ = fs::remove_file(path);
    }

    // face-embedding AC-4: Die Voreinstellung des Embedding-Modells ist die
    // ArcFace-Vorlage; Streuung null wäre eine stille Division durch null.
    #[test]
    fn embedding_defaults_match_arcface() {
        let config = Config::default();
        assert_eq!(config.embedding.size, 112);
        assert_eq!(config.embedding.mean, [127.5, 127.5, 127.5]);
        assert_eq!(config.embedding.std, [127.5, 127.5, 127.5]);
        assert_eq!(config.embedding.dimensions, 512);
    }

    #[test]
    fn zero_embedding_std_is_rejected() {
        let path = temp_file(
            "embedding-std",
            r"
[embedding]
std = [127.5, 0.0, 127.5]
",
        );
        let error = Config::load(&path).expect_err("Streuung null");
        let message = error.to_string();
        assert!(message.contains("embedding.std"), "{message}");
        let _ = fs::remove_file(path);
    }

    // detector-accuracy AC-4: Die Defaults entsprechen der Referenzfamilie.
    #[test]
    fn detector_defaults_match_the_reference_family() {
        let config = Config::default();
        assert_eq!(config.detector.size, 640);
        assert_eq!(config.detector.confidence, Confidence::Softmax);
        assert_eq!(config.detector.channel_order, Channel::Bgr);
        assert_eq!(config.detector.mean, [104.0, 117.0, 123.0]);
        assert_eq!(config.detector.std, [1.0, 1.0, 1.0]);
        assert_eq!(config.detector.strides, [8, 16, 32]);
        assert_eq!(config.detector.variance, [0.1, 0.2]);
    }

    // detector-accuracy AC-3: Beide Werte lassen sich setzen und werden
    // gelesen; die Auswahl ist keine stille Annahme.
    #[test]
    fn detector_choices_are_read_from_the_file() {
        let path = temp_file(
            "detector-choices",
            r#"
[detector]
confidence = "logits"
channel_order = "rgb"
"#,
        );
        let config = Config::load(&path).expect("gültige Konfiguration");
        assert_eq!(config.detector.confidence, Confidence::Logits);
        assert_eq!(config.detector.channel_order, Channel::Rgb);
        let _ = fs::remove_file(path);
    }

    // workspace-scaffold AC-3: Eine fehlende Datei meldet den Pfad.
    #[test]
    fn missing_file_names_the_path() {
        let path = std::env::temp_dir().join("photopersons-gibt-es-nicht.toml");
        let error = Config::load(&path).expect_err("Datei fehlt");
        assert!(
            error
                .to_string()
                .contains("photopersons-gibt-es-nicht.toml")
        );
    }

    // cli-security-hardening AC-3: Ungültige Schrittweiten, Seitenverhältnisse,
    // nicht-endliche Werte und übergroße Modellmaße werden mit Feldnamen abgelehnt.
    #[test]
    fn invalid_detector_and_embedding_bounds_are_rejected() {
        let cases = [
            (
                "strides-zero",
                "[detector]\nstrides = [0, 16, 32]\n",
                "detector.strides",
            ),
            (
                "aspect-neg",
                "[detector]\naspect_ratios = [-1.0]\n",
                "detector.aspect_ratios",
            ),
            (
                "aspect-nan",
                "[detector]\naspect_ratios = [nan]\n",
                "detector.aspect_ratios",
            ),
            (
                "detector-std-inf",
                "[detector]\nstd = [inf, 1.0, 1.0]\n",
                "detector.std",
            ),
            (
                "detector-min-sizes",
                "[detector]\nmin_sizes = [[0.0, 32.0], [64.0, 128.0], [256.0, 512.0]]\n",
                "detector.min_sizes",
            ),
            (
                "detector-variance-nan",
                "[detector]\nvariance = [0.1, nan]\n",
                "detector.variance",
            ),
            (
                "detector-size-huge",
                "[detector]\nsize = 8192\n",
                "detector.size",
            ),
            (
                "embedding-size-huge",
                "[embedding]\nsize = 2048\n",
                "embedding.size",
            ),
            (
                "embedding-mean-nan",
                "[embedding]\nmean = [nan, 127.5, 127.5]\n",
                "embedding.mean",
            ),
            (
                "embedding-std-inf",
                "[embedding]\nstd = [127.5, inf, 127.5]\n",
                "embedding.std",
            ),
            (
                "embedding-dim-huge",
                "[embedding]\ndimensions = 8192\n",
                "embedding.dimensions",
            ),
        ];

        for (name, body, field) in cases {
            let error = Config::from_toml_str(body, Path::new(name)).expect_err(name);
            let message = error.to_string();
            assert!(message.contains(field), "{name}: {message}");
        }
    }
}

#[cfg(test)]
mod plugin_tests {
    use super::*;

    fn temp_file(name: &str, content: &str) -> PathBuf {
        use std::io::Write as _;
        let mut path = std::env::temp_dir();
        path.push(format!("photopersons-{name}-{}.toml", std::process::id()));
        let mut file = fs::File::create(&path).expect("Testdatei anlegen");
        file.write_all(content.as_bytes())
            .expect("Testdatei füllen");
        path
    }

    // clustering-plugin AC-5: Der Pfad zur Gruppierungs-Komponente wird gelesen;
    // ohne Eintrag bleibt die Kategorie leer und der eingebaute Weg gilt.
    #[test]
    fn clustering_plugin_path_is_read_from_the_file() {
        let path = temp_file(
            "clustering-plugin",
            r#"
[plugins]
clustering = "/pfad/zu/cluster-demo.wasm"
memory_mb = 256
"#,
        );
        let config = Config::load(&path).expect("gültige Konfiguration");

        assert_eq!(config.plugins.clustering, "/pfad/zu/cluster-demo.wasm");
        assert_eq!(config.plugins.memory_mb, 256);
        assert_eq!(config.plugins.export, "", "Export bleibt leer");
    }

    // clustering-plugin AC-5: Eine gesetzte Kategorie ohne Speicher wird beim
    // Laden abgelehnt — nicht erst beim ersten Lauf.
    #[test]
    fn clustering_plugin_without_memory_is_rejected() {
        let path = temp_file(
            "clustering-memory",
            r#"
[plugins]
clustering = "/pfad/zu/cluster-demo.wasm"
memory_mb = 0
"#,
        );
        let error = Config::load(&path).expect_err("Speicher null");

        assert!(error.to_string().contains("memory_mb"), "{error}");
    }
}
