//! `photopersons-bench` — Durchsatz der Pipeline über einen festen Eingabesatz.
//!
//! Das Binary bildet Argumente auf einen Aufruf und den Bericht auf Ausgabe ab;
//! die Logik liegt in der Bibliothek (`constitution.md`, Architektur 8).

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use photopersons_bench::{BenchRequest, Stage, run};
use photopersons_infrastructure::config::Config;

#[derive(Debug, Parser)]
#[command(
    name = "photopersons-bench",
    version,
    about = "Misst den Durchsatz der Pipeline über einen festen Eingabesatz",
    long_about = None
)]
struct Args {
    /// Pfad zur TOML-Konfiguration; ohne Angabe gelten die Defaults.
    #[arg(long)]
    config: Option<PathBuf>,

    /// Verzeichnis mit den Bildern.
    #[arg(long, default_value = "Examples")]
    corpus: PathBuf,

    /// Wiederholungen je Stufe; berichtet wird der Median.
    #[arg(long, default_value_t = 3)]
    repeats: u32,

    /// Zahl der synthetischen Vektoren für die Cluster-Stufe.
    #[arg(long, default_value_t = 2000)]
    cluster_faces: usize,

    /// Nur diese Stufe messen; mehrfach angebbar.
    #[arg(long = "stage", value_name = "NAME")]
    stages: Vec<String>,

    /// Maschinenlesbare Ausgabe.
    #[arg(long)]
    json: bool,
}

fn main() -> ExitCode {
    match execute(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("photopersons-bench: {message}");
            ExitCode::from(2)
        }
    }
}

fn execute(args: Args) -> Result<(), String> {
    let stages = parse_stages(&args.stages)?;
    let config = match &args.config {
        Some(path) => Config::load(path).map_err(|error| error.to_string())?,
        None => Config::default(),
    };

    let request = BenchRequest {
        corpus: args.corpus,
        repeats: args.repeats,
        cluster_faces: args.cluster_faces,
        stages,
    };

    let report = run(&request, &config).map_err(|error| error.to_string())?;
    if args.json {
        println!("{}", report.to_json());
    } else {
        println!("{}", report.to_table());
    }
    Ok(())
}

/// Liest `--stage`-Werte; ein unbekannter Name ist ein Fehlaufruf.
fn parse_stages(names: &[String]) -> Result<Vec<Stage>, String> {
    names
        .iter()
        .map(|name| {
            Stage::ALL
                .iter()
                .copied()
                .find(|stage| stage.as_str() == name)
                .ok_or_else(|| {
                    let known: Vec<&str> = Stage::ALL.iter().map(|stage| stage.as_str()).collect();
                    format!("unbekannte Stufe `{name}`; erlaubt: {}", known.join(", "))
                })
        })
        .collect()
}
