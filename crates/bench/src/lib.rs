//! Benchmark-Gerüst für die Pipeline.
//!
//! Das Crate ist ein **Werkzeug, kein Layer**: Es hängt an den Adaptern, weil es
//! sie messen soll. Der Kern bekommt keine neue Abhängigkeit
//! (`docs/design/bench.md`).
//!
//! Die Logik liegt hier und nicht im Binary, damit die Akzeptanzkriterien prüfbar
//! sind: `main.rs` bildet Argumente auf Aufrufe und den Bericht auf Ausgabe ab
//! (`constitution.md`, Architektur 8).

#![forbid(unsafe_code)]

pub mod corpus;
pub mod report;
pub mod settings;
pub mod stages;
pub mod synthetic;

pub use corpus::CorpusFile;
pub use report::{Environment, Report, Stage, StageReport, median};
pub use stages::{BenchRequest, cluster_vectors, run};

use std::fmt;
use std::path::PathBuf;

/// Warum ein Lauf nicht zustande kam.
///
/// Ein gescheiterter Lauf ist etwas anderes als eine übersprungene Stufe: Ein
/// fehlendes Modell ist ein Ergebnis, das im Bericht steht; ein fehlendes
/// Korpusverzeichnis ist ein Fehlaufruf.
#[derive(Debug)]
pub enum BenchError {
    /// Das Korpusverzeichnis fehlt oder ist nicht lesbar.
    Corpus {
        /// Das Verzeichnis, das nicht gelesen werden konnte.
        path: PathBuf,
        /// Der Grund, wie das Betriebssystem ihn meldet.
        reason: String,
    },
    /// Eine Stufe hat nicht rechnen können.
    Stage {
        /// Name der betroffenen Stufe.
        stage: &'static str,
        /// Die Meldung, die der Nutzer sieht.
        reason: String,
    },
}

impl fmt::Display for BenchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Corpus { path, reason } => {
                write!(
                    formatter,
                    "Korpus {} nicht lesbar: {reason}",
                    path.display()
                )
            }
            Self::Stage { stage, reason } => write!(formatter, "Stufe {stage}: {reason}"),
        }
    }
}

impl std::error::Error for BenchError {}
