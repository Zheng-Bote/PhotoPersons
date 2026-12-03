//! Kommandozeile von PhotoPersons.
//!
//! Das CLI bildet Argumente auf die Anwendungsschicht ab und enthält keine
//! Fachlogik (`constitution.md`, Architektur 8). Es ist der einzige Ort, an dem
//! konkrete Adapter gewählt werden: SQLite für den Bestand, das Dateisystem für
//! den Scan. Alles darunter spricht nur über Ports.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use photopersons_adapter_plugin::{EmbedSettings, WasmClusterer, WasmEmbedder, WasmFormatter};
use photopersons_adapter_scan::FsPhotoSource;
use photopersons_adapter_sqlite::SqlitePhotoRepository;
use photopersons_adapter_vision::{
    ArcFaceEmbedder, ChannelOrder, ConfidenceMode, DetectorSettings, EmbedderSettings,
    OnnxDetector, Requested,
};
use photopersons_application::{
    ClusterService, ClusterSummary, DetectService, DetectSummary, EmbedService, EmbedSummary,
    ExportService, PersonService, RecognizeService, RecognizeSummary, ScanService, ScanSummary,
};
use photopersons_domain::{
    ClusterId, Clusterer, FaceDetector, FaceEmbedder, PersonId, ScanError, StorageError,
    VisionError,
};
use photopersons_infrastructure::config::ReferenceScope;
use photopersons_infrastructure::{
    Category, Channel, Confidence, Config, ConfigError, LogError, LogFormat, Method,
};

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

    /// Ausführliches Log mit Dateipfaden.
    #[arg(long, short, global = true)]
    pub verbose: bool,

    /// Unterbefehl; ohne Angabe wird nur der Zustand gemeldet.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Unterbefehle von PhotoPersons.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Erfasst Bilddateien rekursiv und schreibt sie in den Bestand.
    Scan {
        /// Verzeichnisse, die durchlaufen werden.
        #[arg(value_name = "PFAD", required = true, num_args = 1..)]
        paths: Vec<PathBuf>,
    },
    /// Sucht Gesichter in allen Fotos, die noch nicht untersucht wurden.
    Detect,
    /// Berechnet Embeddings für alle Gesichter, die noch keinen Vektor haben.
    Embed,
    /// Gruppiert die Gesichter nach Ähnlichkeit.
    Cluster,
    /// Ordnet offene Gesichter bekannten Personen zu.
    Recognize {
        /// Nur rechnen: zeigt, was geschehen würde, und schreibt nichts.
        #[arg(long)]
        dry_run: bool,
    },
    /// Benennt eine Gruppe und macht aus ihr eine Person.
    AssignCluster {
        /// Kennung der Gruppe.
        #[arg(value_name = "ID")]
        cluster: u64,
        /// Name der Person; ein bereits vergebener Name hängt die Gruppe an.
        #[arg(value_name = "NAME")]
        name: String,
    },
    /// Zeigt die benannten Personen mit Gesichtern und Fotos.
    Persons,
    /// Benennt eine Person um.
    RenamePerson {
        /// Kennung der Person.
        #[arg(value_name = "ID")]
        person: u64,
        /// Neuer Name.
        #[arg(value_name = "NAME")]
        name: String,
    },
    /// Schreibt den Bestand an den genannten Pfad.
    ///
    /// Das Format ist JSON, solange kein Ausgabe-Plugin konfiguriert ist
    /// (`[plugins] export`).
    Export {
        /// Zieldatei; ein vorhandenes Elternverzeichnis wird vorausgesetzt.
        #[arg(value_name = "ZIEL")]
        target: PathBuf,
    },
    /// Führt zwei Personen zusammen; die Quelle verschwindet.
    MergePersons {
        /// Person, die bleibt.
        #[arg(value_name = "ZIEL")]
        target: u64,
        /// Person, die übernommen und entfernt wird.
        #[arg(value_name = "QUELLE")]
        source: u64,
    },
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
    /// Der Bestand ließ sich nicht öffnen oder schreiben.
    Storage(StorageError),
    /// Der Scan ist gescheitert.
    Scan(ScanError),
    /// Ein Pfad ließ sich nicht in einen absoluten Pfad überführen.
    Path(String),
    /// Das Erkennen ist gescheitert.
    Detect(photopersons_application::DetectError),
    /// Das Berechnen der Embeddings ist gescheitert.
    Embed(photopersons_application::EmbedError),
    /// Das Gruppieren ist gescheitert.
    Cluster(photopersons_application::ClusterError),
    /// Das Arbeiten mit Personen ist gescheitert.
    Person(photopersons_application::PersonError),
    /// Das Zuordnen ist gescheitert.
    Recognize(photopersons_application::RecognizeError),
    /// Das Ausgeben ist gescheitert.
    Export(photopersons_application::ExportError),
    /// Das Zielverzeichnis eines Exports gibt es nicht.
    ExportTarget(String),
    /// Ein Ausgabe-Plugin ließ sich nicht laden.
    Plugin(photopersons_adapter_plugin::PluginError),
    /// Das Modell ließ sich nicht laden.
    Vision(VisionError),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Log(error) => write!(f, "{error}"),
            Self::Config(error) => write!(f, "{error}"),
            Self::Storage(error) => write!(f, "Der Bestand ist nicht nutzbar: {error}"),
            Self::Scan(error) => write!(f, "Der Scan ist gescheitert: {error}"),
            Self::Path(path) => write!(f, "Der Pfad ist nicht darstellbar: {path}"),
            Self::Detect(error) => write!(f, "{error}"),
            Self::Embed(error) => write!(f, "{error}"),
            Self::Cluster(error) => write!(f, "{error}"),
            Self::Person(error) => write!(f, "{error}"),
            Self::Recognize(error) => write!(f, "{error}"),
            Self::Export(error) => write!(f, "{error}"),
            Self::ExportTarget(path) => {
                write!(f, "Das Zielverzeichnis gibt es nicht: {path}")
            }
            Self::Plugin(error) => write!(f, "{error}"),
            Self::Vision(error) => write!(f, "Die Erkennung ist nicht möglich: {error}"),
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

impl From<StorageError> for CliError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<photopersons_application::DetectError> for CliError {
    fn from(value: photopersons_application::DetectError) -> Self {
        Self::Detect(value)
    }
}

impl From<photopersons_application::EmbedError> for CliError {
    fn from(value: photopersons_application::EmbedError) -> Self {
        Self::Embed(value)
    }
}

impl From<photopersons_application::ClusterError> for CliError {
    fn from(value: photopersons_application::ClusterError) -> Self {
        Self::Cluster(value)
    }
}

impl From<photopersons_application::PersonError> for CliError {
    fn from(value: photopersons_application::PersonError) -> Self {
        Self::Person(value)
    }
}

impl From<photopersons_application::RecognizeError> for CliError {
    fn from(value: photopersons_application::RecognizeError) -> Self {
        Self::Recognize(value)
    }
}

impl From<photopersons_application::ExportError> for CliError {
    fn from(value: photopersons_application::ExportError) -> Self {
        Self::Export(value)
    }
}

impl From<photopersons_adapter_plugin::PluginError> for CliError {
    fn from(value: photopersons_adapter_plugin::PluginError) -> Self {
        Self::Plugin(value)
    }
}

impl From<VisionError> for CliError {
    fn from(value: VisionError) -> Self {
        Self::Vision(value)
    }
}

impl From<ScanError> for CliError {
    fn from(value: ScanError) -> Self {
        Self::Scan(value)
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

/// Führt den gewählten Unterbefehl aus.
///
/// # Errors
///
/// Liefert [`CliError`], wenn Logging, Konfiguration, Bestand oder Scan
/// scheitern.
pub fn execute(cli: &Cli) -> Result<(), CliError> {
    let level = if cli.verbose {
        tracing::Level::DEBUG
    } else {
        tracing::Level::INFO
    };
    photopersons_infrastructure::init_at(cli.log_format.into(), level)?;

    let config = match &cli.config {
        Some(path) => Config::load(path)?,
        None => Config::default(),
    };

    match &cli.command {
        None => {
            report(&config);
            Ok(())
        }
        Some(Command::Scan { paths }) => scan(&config, paths),
        Some(Command::Detect) => detect(&config),
        Some(Command::Embed) => embed(&config),
        Some(Command::Cluster) => cluster(&config),
        Some(Command::Recognize { dry_run }) => recognize(&config, *dry_run),
        Some(Command::Export { target }) => export(&config, target),
        Some(Command::AssignCluster { cluster, name }) => assign_cluster(&config, *cluster, name),
        Some(Command::Persons) => persons(&config),
        Some(Command::RenamePerson { person, name }) => rename_person(&config, *person, name),
        Some(Command::MergePersons { target, source }) => merge_persons(&config, *target, *source),
    }
}

/// Meldet den wirksamen Zustand, ohne den Bestand zu berühren.
fn report(config: &Config) {
    tracing::info!(count = 0_u64, "anwendungskontext bereit");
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
}

/// Scannt die angegebenen Verzeichnisse in den Bestand.
fn scan(config: &Config, paths: &[PathBuf]) -> Result<(), CliError> {
    let roots = absolute_roots(paths)?;
    let repository = SqlitePhotoRepository::open(&config.database.path)?;
    let source = FsPhotoSource::new();

    tracing::info!(database = %repository.origin().display(), "bestand geöffnet");

    let summary = ScanService::new(&source, &repository).run(&roots)?;
    print_summary(&summary);
    Ok(())
}

/// Macht alle Wurzeln absolut, damit der Bestand nicht vom Arbeitsverzeichnis
/// abhängt.
fn absolute_roots(paths: &[PathBuf]) -> Result<Vec<String>, CliError> {
    paths
        .iter()
        .map(|path| {
            let absolute = std::path::absolute(path)
                .map_err(|error| CliError::Path(format!("{}: {error}", path.display())))?;
            to_str(&absolute).ok_or_else(|| CliError::Path(absolute.display().to_string()))
        })
        .collect()
}

fn to_str(path: &Path) -> Option<String> {
    path.to_str().map(str::to_owned)
}

/// Sucht Gesichter in allen noch nicht untersuchten Fotos.
fn detect(config: &Config) -> Result<(), CliError> {
    let settings = detector_settings(config)?;
    let detector = OnnxDetector::load(&config.models.detector, settings)?;
    tracing::info!(
        model = detector.model_name().as_str(),
        backend = %detector.backend(),
        "detektor bereit"
    );

    let repository = SqlitePhotoRepository::open(&config.database.path)?;
    let loader = FsPhotoSource::new();
    let summary = DetectService::new(&detector, &repository, &loader).run()?;
    print_detect_summary(&summary);
    Ok(())
}

/// Übersetzt die Konfiguration in die Einstellungen des Detektors.
fn detector_settings(config: &Config) -> Result<DetectorSettings, CliError> {
    let backend = Requested::parse(&config.inference.backend.to_string())?;
    Ok(DetectorSettings {
        size: config.detector.size,
        mean: config.detector.mean,
        std: config.detector.std,
        score_threshold: config.detector.score_threshold,
        nms_iou: config.detector.nms_iou,
        max_faces: config.detector.max_faces,
        backend,
        confidence: match config.detector.confidence {
            Confidence::Softmax => ConfidenceMode::Softmax,
            Confidence::Logits => ConfidenceMode::Logits,
        },
        channel_order: match config.detector.channel_order {
            Channel::Rgb => ChannelOrder::Rgb,
            Channel::Bgr => ChannelOrder::Bgr,
        },
        anchors: photopersons_adapter_vision::AnchorConfig {
            strides: config.detector.strides,
            min_sizes: config.detector.min_sizes,
            aspect_ratios: config.detector.aspect_ratios.clone(),
            variance: config.detector.variance,
        },
    })
}

/// Die Grenzen eines Plugin-Gasts für eine Kategorie.
///
/// Eine Stelle für die Frage, mit welchen Zahlen ein Gast läuft. Ohne sie
/// entscheidet jede Aufrufstelle selbst, ob sie den gemeinsamen Wert oder den
/// der Kategorie nimmt — und eine davon vergisst es (ADR 0002).
#[must_use]
pub fn plugin_limits(config: &Config, category: Category) -> (u64, u64) {
    (
        config.plugins.fuel_for(category),
        config.plugins.memory_mb_for(category),
    )
}

/// Berechnet Embeddings für alle Gesichter ohne Vektor.
fn embed(config: &Config) -> Result<(), CliError> {
    let embedder = select_embedder(config)?;
    run_embed(config, embedder.as_ref())
}

/// Wählt das Embedding-Verfahren: Komponente, wenn eine konfiguriert ist,
/// sonst das eingebaute ArcFace.
///
/// Öffentlich, damit die Wahl prüfbar ist: Sie ist der Unterschied zwischen
/// „das Plugin läuft" und „das Plugin wird ignoriert", und beides sieht im
/// Protokoll gleich aus, wenn niemand es prüft.
///
/// # Errors
///
/// Liefert [`CliError::Plugin`], wenn die Komponente nicht lädt,
/// [`CliError::Vision`], wenn das eingebaute Modell fehlt, und
/// [`CliError::Storage`], wenn die Gewichte der Komponente nicht lesbar sind.
pub fn select_embedder(config: &Config) -> Result<Box<dyn FaceEmbedder>, CliError> {
    // Zwei Wege, ein Port: Der eingebaute Adapter und der Plugin-Adapter
    // erfüllen dasselbe `FaceEmbedder`. Was danach kommt, weiß nicht, welcher
    // von beiden gerechnet hat.
    if config.plugins.embedding.trim().is_empty() {
        let settings = EmbedderSettings {
            size: config.embedding.size,
            mean: config.embedding.mean,
            std: config.embedding.std,
            dimensions: config.embedding.dimensions,
            backend: Requested::parse(&config.inference.backend.to_string())?,
        };
        let embedder = ArcFaceEmbedder::load(&config.models.embedding, settings)?;
        tracing::info!(
            model = embedder.model_name().as_str(),
            backend = %embedder.backend(),
            "embedding-modell bereit"
        );
        Ok(Box::new(embedder))
    } else {
        let path = Path::new(&config.plugins.embedding);
        let (weights, label) = if config.plugins.embedding_model.trim().is_empty() {
            (Vec::new(), String::new())
        } else {
            let model_path = Path::new(&config.plugins.embedding_model);
            let metadata = std::fs::metadata(model_path).map_err(|error| {
                CliError::Plugin(photopersons_adapter_plugin::PluginError::Unreadable {
                    path: model_path.to_path_buf(),
                    reason: error.to_string(),
                })
            })?;
            if !metadata.is_file() {
                return Err(CliError::Plugin(
                    photopersons_adapter_plugin::PluginError::Unreadable {
                        path: model_path.to_path_buf(),
                        reason: "Pfad ist keine reguläre Datei.".to_owned(),
                    },
                ));
            }
            if metadata.len() > photopersons_adapter_vision::MAX_MODEL_BYTES {
                return Err(CliError::Plugin(
                    photopersons_adapter_plugin::PluginError::Unreadable {
                        path: model_path.to_path_buf(),
                        reason: format!(
                            "Modell ist {} Bytes groß und überschreitet das Limit von {} Bytes.",
                            metadata.len(),
                            photopersons_adapter_vision::MAX_MODEL_BYTES
                        ),
                    },
                ));
            }
            let bytes = std::fs::read(model_path).map_err(|error| {
                CliError::Plugin(photopersons_adapter_plugin::PluginError::Unreadable {
                    path: model_path.to_path_buf(),
                    reason: error.to_string(),
                })
            })?;
            let label = model_path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            (bytes, label)
        };

        let (fuel, memory_mb) = plugin_limits(config, Category::Embedding);
        let embedder = WasmEmbedder::load(
            path,
            &weights,
            &label,
            EmbedSettings {
                size: config.embedding.size,
                dimensions: config.embedding.dimensions,
                fuel,
                memory_bytes: usize::try_from(memory_mb.saturating_mul(1024 * 1024))
                    .unwrap_or(usize::MAX),
            },
        )?;
        tracing::info!(
            model = embedder.model_name().as_str(),
            plugin = %embedder.path().display(),
            "embedding-plugin bereit"
        );
        Ok(Box::new(embedder))
    }
}

/// Führt den Lauf mit dem gewählten Embedding-Verfahren aus.
fn run_embed(config: &Config, embedder: &dyn FaceEmbedder) -> Result<(), CliError> {
    let repository = SqlitePhotoRepository::open(&config.database.path)?;
    let loader = FsPhotoSource::new();
    let summary = EmbedService::new(embedder, &repository, &loader).run()?;
    print_embed_summary(&summary);
    Ok(())
}

/// Der wirksame Name des Embedding-Modells — einheitlich für `embed`, `cluster`
/// und `recognize`.
///
/// Ist ein Embedding-Plugin konfiguriert, entsteht derselbe Name, unter dem
/// [`WasmEmbedder`] die Vektoren ablegt (`<stem>` oder `<stem>+<label>`).
/// Ohne Plugin gilt `models.embedding`.
///
/// # Errors
///
/// Liefert [`CliError::Path`], wenn der resultierende Modellname leer ist.
pub fn effective_embedding_model(
    config: &Config,
) -> Result<photopersons_domain::ModelName, CliError> {
    if config.plugins.embedding.trim().is_empty() {
        return photopersons_domain::ModelName::new(&config.models.embedding)
            .map_err(|error| CliError::Path(error.to_string()));
    }
    let plugin_path = Path::new(&config.plugins.embedding);
    let stem = plugin_path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "embedding-plugin".to_owned());
    let name = if config.plugins.embedding_model.trim().is_empty() {
        stem
    } else {
        let model_path = Path::new(&config.plugins.embedding_model);
        let label = model_path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        if label.is_empty() {
            stem
        } else {
            format!("{stem}+{label}")
        }
    };
    photopersons_domain::ModelName::new(name).map_err(|error| CliError::Path(error.to_string()))
}

/// Gruppiert die Vektoren des Embedding-Modells.
fn cluster(config: &Config) -> Result<(), CliError> {
    let model = effective_embedding_model(config)?;
    let settings = photopersons_domain::ClusterSettings {
        min_points: config.clustering.min_points,
        min_cluster_size: config.clustering.min_cluster_size,
    };
    let method = match config.clustering.method {
        Method::Hdbscan => photopersons_domain::Method::Hdbscan,
        Method::Dbscan => photopersons_domain::Method::Dbscan,
    };

    let repository = SqlitePhotoRepository::open(&config.database.path)?;
    tracing::info!(
        model = model.as_str(),
        method = %method,
        threshold = config.clustering.threshold,
        "gruppierung startet"
    );

    // Erst hier laden, nicht beim Start: Ein Clustering-Plugin wird nur
    // gebraucht, wenn wirklich gruppiert wird. Ein Fehler nennt den Pfad.
    let plugin = config.plugins.clustering.trim();
    let clusterer = if plugin.is_empty() {
        None
    } else {
        let (fuel, memory_mb) = plugin_limits(config, Category::Clustering);
        let loaded = WasmClusterer::with_limits(plugin, fuel, memory_mb)?;
        tracing::info!(
            plugin = %loaded.path().display(),
            name = loaded.method_name(),
            "gruppierungs-plugin geladen"
        );
        Some(loaded)
    };

    let mut service = ClusterService::new(
        &repository,
        &model,
        method,
        config.clustering.threshold,
        settings,
    )
    .with_hdbscan_min_faces(config.clustering.hdbscan_min_faces)
    .with_persons(&repository);

    if let Some(clusterer) = &clusterer {
        service = service.with_clusterer(clusterer);
    }

    let summary = service.run()?;
    print_cluster_summary(&summary);
    Ok(())
}

fn export(config: &Config, target: &Path) -> Result<(), CliError> {
    // Kein `create_dir_all`: Ein Werkzeug, das Verzeichnisse anlegt, legt sie
    // irgendwann am falschen Ort an. Ein Tippfehler im Pfad soll auffallen,
    // nicht still ein Baum entstehen.
    match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() && !parent.is_dir() => {
            return Err(CliError::ExportTarget(parent.display().to_string()));
        }
        _ => {}
    }

    // Symbolische Verknüpfungen und Verzeichnisse am Zielpfad ablehnen, bevor
    // der Bestand gelesen oder eine Datei ersetzt wird (`constitution.md`, Security 5).
    match std::fs::symlink_metadata(target) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(CliError::Path(format!(
                "{}: Ziel ist eine symbolische Verknüpfung",
                target.display()
            )));
        }
        Ok(meta) if meta.is_dir() => {
            return Err(CliError::Path(format!(
                "{}: Ziel ist ein Verzeichnis",
                target.display()
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(CliError::Path(format!("{}: {error}", target.display())));
        }
    }

    let repository = SqlitePhotoRepository::open(&config.database.path)?;

    // Ein Plugin wird vor dem Schreiben geladen: Ein kaputtes Plugin soll den
    // Bestand nicht erst auslesen und dann scheitern.
    let text = match config.plugins.export.trim() {
        "" => ExportService::new(&repository).run()?,
        path => {
            let (fuel, memory_mb) = plugin_limits(config, Category::Export);
            let formatter = WasmFormatter::with_limits(path, fuel, memory_mb)?;
            tracing::info!(plugin = %formatter.path().display(), "ausgabe-plugin geladen");
            ExportService::new(&repository)
                .with_formatter(&formatter)
                .run()?
        }
    };

    write_atomic(target, text.as_bytes())
        .map_err(|error| CliError::Path(format!("{}: {error}", target.display())))?;

    tracing::info!(target = %target.display(), bytes = text.len(), "export geschrieben");
    println!("geschrieben:  {}", target.display());
    println!("bytes:        {}", text.len());
    Ok(())
}

/// Schreibt `bytes` atomar über eine temporäre Datei im selben Verzeichnis und
/// benennt erst nach vollständigem Schreiben um.
fn write_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let parent = match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let stem = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("export");
    let pid = std::process::id();

    let (mut file, temp_path) = loop {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{stem}.tmp.{pid}.{seq}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (file, candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    };

    let write_result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);

    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temp_path);
        return Err(error);
    }

    if let Err(error) = std::fs::rename(&temp_path, target) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(error);
    }

    Ok(())
}

fn recognize(config: &Config, dry_run: bool) -> Result<(), CliError> {
    let model = effective_embedding_model(config)?;
    let settings = photopersons_domain::RecognitionSettings {
        threshold: config.recognition.threshold,
        ambiguity_margin: config.recognition.ambiguity_margin,
    };

    let repository = SqlitePhotoRepository::open(&config.database.path)?;
    // Zwei Nachkommastellen: Der rohe f32 eines Werts wie 0,68 erscheint sonst
    // als 0.6800000071525574 und sieht nach einem Fehler aus.
    tracing::info!(
        model = model.as_str(),
        threshold = %format_args!("{:.2}", settings.threshold),
        ambiguity_margin = %format_args!("{:.2}", settings.ambiguity_margin),
        references = %config.recognition.references,
        dry_run,
        "erkennung startet"
    );

    let scope = match config.recognition.references {
        ReferenceScope::Assigned => photopersons_domain::ReferenceScope::Assigned,
        ReferenceScope::All => photopersons_domain::ReferenceScope::All,
    };

    let mut service = RecognizeService::new(&repository, &model, settings).with_scope(scope);
    if dry_run {
        service = service.dry_run();
    }

    let summary = service.run()?;
    print_recognize_summary(&summary);
    Ok(())
}

fn print_recognize_summary(summary: &RecognizeSummary) {
    println!("betrachtet:   {}", summary.examined);
    println!("zugeordnet:   {}", summary.assigned);
    println!("mehrdeutig:   {}", summary.ambiguous);
    println!("unbekannt:    {}", summary.unknown);
    println!("übersprungen: {}", summary.skipped);
    // Immer eine Zeile im Probelauf, auch ohne Treffer: Sonst sähe ein Probelauf
    // ohne Zuordnung aus wie ein echter Lauf ohne Zuordnung, und wer die Ausgabe
    // später liest, wüsste nicht, ob geschrieben wurde. Beim echten Lauf fehlt
    // die Zeile ganz — ein „nein", das nie etwas anderes bedeutet, trägt nichts.
    if summary.dry_run {
        println!("probelauf:    ja — nichts geschrieben");
    }
}

/// Benennt eine Gruppe und macht aus ihr eine Person.
fn assign_cluster(config: &Config, cluster: u64, name: &str) -> Result<(), CliError> {
    let repository = SqlitePhotoRepository::open(&config.database.path)?;
    let service = PersonService::new(&repository);
    let summary = service.assign_cluster(ClusterId::new(cluster), name)?;

    println!("person:      {}", summary.person);
    println!("name:        {}", summary.name);
    println!(
        "neu:         {}",
        if summary.created { "ja" } else { "nein" }
    );
    println!("gesichter:   {}", summary.faces);
    Ok(())
}

/// Zeigt die Personen mit ihren Zählern.
fn persons(config: &Config) -> Result<(), CliError> {
    let repository = SqlitePhotoRepository::open(&config.database.path)?;
    let service = PersonService::new(&repository);
    let persons = service.persons()?;

    if persons.is_empty() {
        println!("keine personen benannt");
        return Ok(());
    }

    println!(
        "{:>4}  {:<24}  {:>9}  {:>6}",
        "id", "name", "gesichter", "fotos"
    );
    for person in persons {
        println!(
            "{:>4}  {:<24}  {:>9}  {:>6}",
            person.id,
            person.name.as_str(),
            person.face_count(),
            person.photos
        );
    }
    Ok(())
}

/// Benennt eine Person um.
fn rename_person(config: &Config, person: u64, name: &str) -> Result<(), CliError> {
    let repository = SqlitePhotoRepository::open(&config.database.path)?;
    let service = PersonService::new(&repository);
    service.rename(PersonId::new(person), name)?;
    println!("person {person} heißt jetzt {name}");
    Ok(())
}

/// Führt zwei Personen zusammen.
fn merge_persons(config: &Config, target: u64, source: u64) -> Result<(), CliError> {
    let repository = SqlitePhotoRepository::open(&config.database.path)?;
    let service = PersonService::new(&repository);
    let moved = service.merge(PersonId::new(target), PersonId::new(source))?;
    println!("übernommen:  {moved}");
    println!("ziel:        {target}");
    println!("entfernt:    {source}");
    Ok(())
}

fn print_cluster_summary(summary: &ClusterSummary) {
    println!("gesichter:   {}", summary.faces);
    println!("gruppen:     {}", summary.groups);
    println!("größte:      {}", summary.largest);
    println!("rauschen:    {}", summary.noise);
    if summary.orphaned > 0 {
        println!(
            "ohne gruppe: {} (person bleibt benannt, siehe log)",
            summary.orphaned
        );
    }

    // Der Rückfall gehört sichtbar in die Ausgabe, nicht nur ins Log: Wer das
    // Ergebnis weiterverwendet, soll wissen, womit es entstanden ist.
    if summary.fell_back() {
        println!(
            "verfahren:   {} (angefordert {}, zu wenige gesichter für eine stabile hierarchie)",
            summary.method, summary.requested
        );
    } else {
        println!("verfahren:   {}", summary.method);
    }
}

fn print_embed_summary(summary: &EmbedSummary) {
    println!("berechnet:        {}", summary.stored);
    println!("übersprungen:     {}", summary.skipped);
    println!("ohne landmarken:  {}", summary.no_landmarks);
    println!("fehlgeschlagen:   {}", summary.failed);
}

fn print_detect_summary(summary: &DetectSummary) {
    println!("untersucht:     {}", summary.examined);
    println!("gesichter:      {}", summary.faces);
    println!("übersprungen:   {}", summary.skipped);
    println!("fehlgeschlagen: {}", summary.failed);
}

fn print_summary(summary: &ScanSummary) {
    println!("gefunden:       {}", summary.seen);
    println!("neu:            {}", summary.added);
    println!("geändert:       {}", summary.changed);
    println!("unverändert:    {}", summary.unchanged);
    println!("duplikate:      {}", summary.duplicates);
    println!("fehlgeschlagen: {}", summary.failed);
}
