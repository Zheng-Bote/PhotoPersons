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
        let invalid = |field: &'static str, reason: &str| ConfigError::Invalid {
            path: origin.to_path_buf(),
            field,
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
    /// Abstandsschwelle; Vektoren darüber gelten als verschieden.
    pub threshold: f32,
}

impl Default for Clustering {
    fn default() -> Self {
        Self {
            method: Method::Hdbscan,
            threshold: 0.45,
        }
    }
}

/// Unterstützte Gruppierungsverfahren.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// HDBSCAN, dichtebasiert mit variabler Dichte.
    Hdbscan,
    /// DBSCAN, dichtebasiert mit fester Dichte.
    Dbscan,
    /// Agglomerativ, hierarchisch.
    Agglomerative,
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Hdbscan => "hdbscan",
            Self::Dbscan => "dbscan",
            Self::Agglomerative => "agglomerative",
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
        /// Betroffenes Feld in Punktnotation.
        field: &'static str,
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
}
