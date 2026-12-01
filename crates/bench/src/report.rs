//! Der Bericht: eine Zeile je Stufe, als Tabelle und als JSON.
//!
//! Zwei Ausgabeformen für zwei Leser: Die Tabelle ist für den Menschen am
//! Terminal, das JSON für eine spätere Auswertung. Beide tragen dieselbe
//! Feldmenge (AC-4) — eine Ausgabeform, die weniger sagt als die andere, wäre
//! eine zweite Wahrheit.

// Millisekunden und Einheiten sind Größen aus der Messung; die Umrechnung nach
// `f64` ist der einzige Weg, sie zu teilen, und die Genauigkeit von 53 Bit
// reicht für jede Zahl, die hier entsteht.
#![allow(clippy::cast_precision_loss)]

use std::fmt::Write as _;

use serde::Serialize;

/// Eine Stufe des Laufs, in fester Reihenfolge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// Dateien finden und ihre Prüfsumme berechnen.
    Scan,
    /// Bilder dekodieren.
    Decode,
    /// Gesichter suchen.
    Detect,
    /// Vektoren berechnen.
    Embed,
    /// Vektoren gruppieren.
    Cluster,
}

impl Stage {
    /// Alle Stufen in der Reihenfolge, in der sie laufen (AC-1).
    pub const ALL: [Self; 5] = [
        Self::Scan,
        Self::Decode,
        Self::Detect,
        Self::Embed,
        Self::Cluster,
    ];

    /// Der Name in der Ausgabe, auch der Name für `--stage`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scan => "scan",
            Self::Decode => "decode",
            Self::Detect => "detect",
            Self::Embed => "embed",
            Self::Cluster => "cluster",
        }
    }
}

/// Das Ergebnis einer Stufe.
///
/// `median_ms` ist der berichtete Wert (AC-7), `best_ms` der schnellste Lauf.
/// Beide stehen im Bericht, weil der Median allein nicht zeigt, ob die Maschine
/// während der Messung gestört war.
#[derive(Debug, Clone, Serialize)]
pub struct StageReport {
    /// Welche Stufe.
    pub stage: Stage,
    /// Versuchte Einheiten: Dateien, Gesichter oder Vektoren.
    pub items: u64,
    /// Einheiten, die einzeln scheiterten. Sie beenden die Stufe nicht.
    pub failed: u64,
    /// Zahl der Wiederholungen, über die der Median gebildet wurde.
    pub repeats: u32,
    /// Median der Wiederholungen; `null`, wenn nichts gerechnet wurde.
    pub median_ms: Option<f64>,
    /// Median je Einheit; `null`, wenn es keine Einheit gab.
    pub per_item_ms: Option<f64>,
    /// Schnellster Lauf; `null`, wenn nichts gerechnet wurde.
    pub best_ms: Option<f64>,
    /// Grund des Überspringens. Fehlt, wenn die Stufe gelaufen ist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

impl StageReport {
    /// Eine Stufe, die mit Grund übersprungen wurde (AC-2).
    #[must_use]
    pub fn skipped(stage: Stage, reason: impl Into<String>) -> Self {
        Self {
            stage,
            items: 0,
            failed: 0,
            repeats: 0,
            median_ms: None,
            per_item_ms: None,
            best_ms: None,
            skipped: Some(reason.into()),
        }
    }

    /// Eine gemessene Stufe aus den Dauern ihrer Wiederholungen.
    ///
    /// Ohne Einheiten wird keine Dauer berichtet: Eine Stufe über null Dateien
    /// hat keine Durchsatzaussage, und „0 ms" wäre eine Zahl, die niemand
    /// gemessen hat.
    #[must_use]
    pub fn measured(stage: Stage, items: u64, failed: u64, repeats: u32, samples: &[f64]) -> Self {
        if items == 0 {
            return Self::skipped(stage, "keine Einheiten");
        }
        let median_ms = median(samples);
        let best_ms = samples
            .iter()
            .copied()
            .filter(|value| value.is_finite())
            .fold(None, |best: Option<f64>, value| match best {
                Some(current) => Some(current.min(value)),
                None => Some(value),
            });
        Self {
            stage,
            items,
            failed,
            repeats,
            median_ms: median_ms.map(round_thousandths),
            per_item_ms: median_ms.map(|value| round_thousandths(value / items as f64)),
            best_ms: best_ms.map(round_thousandths),
            skipped: None,
        }
    }

    /// Ob die Stufe gerechnet hat.
    #[must_use]
    pub const fn ran(&self) -> bool {
        self.skipped.is_none()
    }
}

/// Rundet auf drei Nachkommastellen — Mikrosekunden.
///
/// Ohne diese Rundung steht im JSON `1.1262502915000001`, und eine Ziffer, die
/// nur aus der Gleitkommadarstellung folgt, sieht aus wie eine Genauigkeit, die
/// die Messung nicht hat.
fn round_thousandths(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Der Median der Stichprobe.
///
/// Bei gerader Anzahl das Mittel der beiden mittleren Werte. Ein einzelner
/// Ausreißer verschiebt ihn nicht (AC-7) — genau deshalb ist er der berichtete
/// Wert und nicht das arithmetische Mittel.
#[must_use]
pub fn median(samples: &[f64]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    Some(if sorted.len() % 2 == 0 {
        f64::midpoint(sorted[middle - 1], sorted[middle])
    } else {
        sorted[middle]
    })
}

/// Kopf des Berichts: womit gemessen wurde, nicht was gemessen wurde (AC-6).
#[derive(Debug, Clone, Serialize)]
pub struct Environment {
    /// Version des Werkzeugs.
    pub version: &'static str,
    /// Betriebssystem und Architektur.
    pub platform: String,
    /// Zahl der Kerne, die dem Prozess zur Verfügung stehen.
    pub cores: usize,
    /// Verlangtes und gewähltes Backend, etwa `auto → coreml`.
    pub backend: String,
    /// Zahl der Wiederholungen je Stufe.
    pub repeats: u32,
    /// Der Korpus.
    pub corpus: String,
    /// Zahl der Dateien im Korpus.
    pub files: u64,
    /// Die Modelldateien und, wenn geladen, die Ladezeit.
    pub models: String,
    /// Ladezeit der Modelle in Millisekunden; `null`, wenn keine geladen wurden.
    pub model_load_ms: Option<f64>,
}

impl Environment {
    /// Die Kopfzeilen, wie sie vor der Tabelle stehen.
    #[must_use]
    pub fn header(&self) -> Vec<String> {
        let mut lines = vec![
            format!("photopersons-bench {}", self.version),
            format!("plattform   {}, {} kerne", self.platform, self.cores),
            format!("backend     {}", self.backend),
            format!("korpus      {} dateien aus {}", self.files, self.corpus),
            format!("modelle     {}", self.models),
            format!("wiederholungen {}", self.repeats),
        ];
        lines.push(String::new());
        lines
    }
}

/// Der vollständige Lauf: Kopf und eine Zeile je Stufe.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// Womit gemessen wurde.
    pub environment: Environment,
    /// Die Stufen in der Reihenfolge ihres Laufs.
    pub stages: Vec<StageReport>,
}

impl Report {
    /// Der Bericht als maschinenlesbares JSON.
    ///
    /// # Panics
    ///
    /// Nicht: Die Struktur enthält ausschließlich Serialisierbares ohne
    /// Zusicherungen, die scheitern könnten. Der Rückfall auf `{}` ist totes
    /// Holz, aber billiger als ein `unwrap`, das niemand begründen kann.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Der Bericht als Tabelle für das Terminal.
    #[must_use]
    pub fn to_table(&self) -> String {
        let mut lines = self.environment.header();
        lines.push(format!(
            "{:<9}{:>10}{:>16}{:>13}{:>13}{:>11}",
            "stufe", "einheiten", "fehlgeschlagen", "median", "je einheit", "bester"
        ));
        for report in &self.stages {
            lines.push(row(report));
        }
        lines.join("\n")
    }
}

/// Eine Zeile der Tabelle.
fn row(report: &StageReport) -> String {
    if let Some(reason) = &report.skipped {
        return format!("{:<9}übersprungen: {reason}", report.stage.as_str());
    }
    format!(
        "{:<9}{:>10}{:>16}{:>13}{:>13}{:>11}",
        report.stage.as_str(),
        report.items,
        report.failed,
        milliseconds(report.median_ms),
        milliseconds(report.per_item_ms),
        milliseconds(report.best_ms),
    )
}

/// Eine Dauer mit deutschem Dezimalkomma; ein fehlender Wert wird benannt.
fn milliseconds(value: Option<f64>) -> String {
    match value {
        Some(number) => {
            let mut text = String::new();
            // Schreiben in einen String kann nicht scheitern; das Ergebnis
            // interessiert deshalb nicht.
            let _ = write!(text, "{number:.1} ms");
            text.replace('.', ",")
        }
        None => "—".to_owned(),
    }
}
