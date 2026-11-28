//! Kommandozeile von PhotoPersons.
//!
//! Das CLI bildet Argumente auf die Anwendungsschicht ab und enthält keine
//! Fachlogik (`constitution.md`, Architektur 8). Die Pipeline-Unterbefehle
//! (`scan`, `cluster`, …) entstehen mit ihren Features; ein Befehl, der nur
//! existiert, um später gefüllt zu werden, wäre ein Stub.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, ValueEnum};
use photopersons_adapter_persistence::InMemoryPhotoRepository;
use photopersons_application::Application;
use photopersons_infrastructure::{Config, ConfigError, LogError, LogFormat};

/// Gesichtserkennung für große Fotobestände — vollständig lokal.
#[derive(Debug, Parser)]
#[command(
    name = "photopersons",
    version,
    about = "Lokale Gesichtserkennung für große Fotobestände",
    long_about = None
)]
pub struct Cli {
    /// Pfad zur TOML-Konfiguration; ohne Angabe gelten die Defaults.
    #[arg(long, global = true, value_name = "PFAD")]
    pub config: Option<PathBuf>,

    /// Format der Log-Ausgabe auf stderr.
    #[arg(
        long,
        global = true,
        value_name = "FORMAT",
        default_value_t = LogFormatArg::Text
    )]
    pub log_format: LogFormatArg,
}

/// Ausgabeformat des Logs auf der Kommandozeile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogFormatArg {
    /// Lesbarer Text.
    Text,
    /// Eine JSON-Zeile je Ereignis.
    Json,
}

impl std::fmt::Display for LogFormatArg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text => f.write_str("text"),
            Self::Json => f.write_str("json"),
        }
    }
}

impl From<LogFormatArg> for LogFormat {
    fn from(value: LogFormatArg) -> Self {
        match value {
            LogFormatArg::Text => Self::Text,
            LogFormatArg::Json => Self::Json,
        }
    }
}

/// Fehler, die das CLI selbst meldet.
#[derive(Debug)]
pub enum CliError {
    /// Logging ließ sich nicht aufsetzen.
    Log(LogError),
    /// Konfiguration ließ sich nicht laden.
    Config(ConfigError),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Log(error) => write!(f, "{error}"),
            Self::Config(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for CliError {}

impl From<LogError> for CliError {
    fn from(value: LogError) -> Self {
        Self::Log(value)
    }
}

impl From<ConfigError> for CliError {
    fn from(value: ConfigError) -> Self {
        Self::Config(value)
    }
}

/// Startet das CLI mit den Prozessargumenten.
pub fn run() -> ExitCode {
    let cli = Cli::parse();
    match execute(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Führt einen Lauf ohne Unterbefehl aus: Logging und Konfiguration aufsetzen,
/// Anwendungskontext verdrahten.
///
/// # Errors
///
/// Liefert [`CliError`], wenn Logging oder Konfiguration scheitern.
pub fn execute(cli: &Cli) -> Result<(), CliError> {
    photopersons_infrastructure::init(cli.log_format.into())?;

    let config = match &cli.config {
        Some(path) => Config::load(path)?,
        None => Config::default(),
    };

    let repository = Arc::new(InMemoryPhotoRepository::new());
    let application = Application::new(repository);
    let photos = application.photo_count().unwrap_or_default();

    tracing::info!(count = photos, "anwendungskontext bereit");
    println!(
        "photopersons {} — Backend {backend}, Clustering {method}, EXIF {exif}",
        env!("CARGO_PKG_VERSION"),
        backend = config.inference.backend,
        method = config.clustering.method,
        exif = if config.metadata.enable_exif {
            "an"
        } else {
            "aus"
        }
    );

    Ok(())
}
