//! Die fünf Stufen des Laufs.
//!
//! Jede Stufe rechnet über den ganzen Korpus, wird einmal zum Aufwärmen
//! ausgeführt und danach `repeats`-mal gemessen. Berichtet wird der Median
//! (AC-7); die Einzelwerte bleiben im Speicher, damit `best_ms` zeigen kann, ob
//! die Maschine während der Messung gestört war.
//!
//! **Was die Stufen nicht tun.** Sie optimieren nichts und ändern nichts. Sie
//! rufen dieselben Ports und Kernfunktionen auf, die auch die Pipeline benutzt —
//! ein Benchmark, der einen anderen Weg misst als den echten, misst eine Zahl
//! ohne Adressat.

use std::path::Path;
use std::time::Instant;

use photopersons_adapter_scan::FsPhotoSource;
use photopersons_adapter_vision::{ArcFaceEmbedder, OnnxDetector, decode as vision_decode};
use photopersons_domain::{
    ClusterSettings, DetectedFace, FaceDetector, FaceEmbedder, HashOutcome, ImageRef, Labels,
    Method, PhotoSource, dbscan, effective_method, hdbscan,
};
use photopersons_infrastructure::config::{Config, Method as RequestedMethod};

use crate::corpus::{self, CorpusFile};
use crate::report::{Environment, Report, Stage, StageReport};
use crate::{BenchError, settings, synthetic};

/// Was gemessen werden soll.
#[derive(Debug, Clone)]
pub struct BenchRequest {
    /// Verzeichnis mit den Bildern.
    pub corpus: std::path::PathBuf,
    /// Wiederholungen je Stufe.
    pub repeats: u32,
    /// Synthetische Vektoren für die Cluster-Stufe.
    pub cluster_faces: usize,
    /// Gewünschte Stufen; leer heißt alle.
    pub stages: Vec<Stage>,
}

impl BenchRequest {
    /// Ob eine Stufe gewünscht ist.
    #[must_use]
    pub fn wants(&self, stage: Stage) -> bool {
        self.stages.is_empty() || self.stages.contains(&stage)
    }
}

/// Führt den Lauf aus.
///
/// # Errors
///
/// Liefert [`BenchError::Corpus`], wenn das Korpusverzeichnis nicht lesbar ist.
/// Eine fehlende Modelldatei ist kein Fehler, sondern eine übersprungene Stufe
/// (AC-2).
pub fn run(request: &BenchRequest, config: &Config) -> Result<Report, BenchError> {
    let files = corpus::list(&request.corpus)?;
    let repeats = request.repeats.max(1);

    let mut stages: Vec<StageReport> = Vec::new();
    let mut model_load_ms = None;
    let mut selected_backend = None;

    if request.wants(Stage::Scan) {
        stages.push(scan_stage(&files, repeats));
    }
    if request.wants(Stage::Decode) {
        stages.push(decode_stage(&files, repeats));
    }

    // `embed` braucht die Gesichter aus `detect`. Läuft `detect` nicht, kann
    // `embed` nicht laufen — nicht mit einem leeren Ergebnis, sondern gar nicht.
    let needs_detection = request.wants(Stage::Detect) || request.wants(Stage::Embed);
    let detection = needs_detection.then(|| detect_stage(&files, config, repeats));

    if let Some(detection) = &detection {
        model_load_ms = detection.load_ms;
        selected_backend.clone_from(&detection.selected);
        if request.wants(Stage::Detect) {
            stages.push(detection.report.clone());
        }
    }

    if request.wants(Stage::Embed) {
        match &detection {
            Some(detection) if detection.report.ran() => {
                let report = embed_stage(&files, &detection.faces, config, repeats);
                stages.push(report);
            }
            Some(detection) => stages.push(StageReport::skipped(
                Stage::Embed,
                format!(
                    "Detektion nicht gelaufen: {}",
                    detection.report.skipped.as_deref().unwrap_or("ohne Grund")
                ),
            )),
            None => stages.push(StageReport::skipped(
                Stage::Embed,
                "Detektion nicht angefordert",
            )),
        }
    }

    if request.wants(Stage::Cluster) {
        stages.push(cluster_stage(config, request.cluster_faces, repeats));
    }

    let backend = match &selected_backend {
        Some(name) => format!("{} → {name}", config.inference.backend),
        None => format!("{} → nicht geladen", config.inference.backend),
    };

    Ok(Report {
        environment: Environment {
            version: env!("CARGO_PKG_VERSION"),
            platform: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            cores: std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get),
            backend,
            repeats,
            corpus: request.corpus.display().to_string(),
            files: count(files.len()),
            models: describe_models(config, model_load_ms),
            model_load_ms,
        },
        stages,
    })
}

/// Das Ergebnis der Detektion, samt der Gesichter für `embed`.
struct Detection {
    report: StageReport,
    /// Je Korpusindex die gefundenen Gesichter des letzten Laufs.
    faces: Vec<(usize, Vec<DetectedFace>)>,
    load_ms: Option<f64>,
    selected: Option<String>,
}

/// Findet Gesichter in allen Fotos.
fn detect_stage(files: &[CorpusFile], config: &Config, repeats: u32) -> Detection {
    let path = Path::new(&config.models.detector);
    if !path.is_file() {
        return Detection {
            report: StageReport::skipped(
                Stage::Detect,
                format!("Modelldatei fehlt: {}", path.display()),
            ),
            faces: Vec::new(),
            load_ms: None,
            selected: None,
        };
    }

    let built = settings::detector(config).and_then(|detector_settings| {
        let start = Instant::now();
        let detector =
            OnnxDetector::load(path, detector_settings).map_err(|error| error.to_string())?;
        Ok((detector, start.elapsed().as_secs_f64() * 1000.0))
    });

    let (detector, load_ms) = match built {
        Ok(built) => built,
        Err(reason) => {
            return Detection {
                report: StageReport::skipped(Stage::Detect, reason),
                faces: Vec::new(),
                load_ms: None,
                selected: None,
            };
        }
    };

    let mut faces: Vec<(usize, Vec<DetectedFace>)> = Vec::new();
    let mut failed = 0_u64;
    let samples = time(repeats, || {
        failed = 0;
        faces.clear();
        for (index, file) in files.iter().enumerate() {
            let found = read(file).map_err(|_| ()).and_then(|bytes| {
                detector
                    .detect(ImageRef::new(&bytes, file.format))
                    .map_err(|_| ())
            });
            match found {
                Ok(found) if found.is_empty() => {}
                Ok(found) => faces.push((index, found)),
                Err(()) => failed += 1,
            }
        }
    });

    Detection {
        report: StageReport::measured(Stage::Detect, count(files.len()), failed, repeats, &samples),
        faces,
        load_ms: Some(load_ms),
        selected: Some(detector.backend().to_string()),
    }
}

/// Berechnet Vektoren für die gefundenen Gesichter.
///
/// Die Datei wird je Foto einmal gelesen und für jedes Gesicht erneut dekodiert
/// — genau das tut `EmbedService` auch. Ein Benchmark, der das weglässt, misst
/// einen Aufruf, den die Pipeline nie macht.
fn embed_stage(
    files: &[CorpusFile],
    faces: &[(usize, Vec<DetectedFace>)],
    config: &Config,
    repeats: u32,
) -> StageReport {
    let items = count(faces.iter().map(|(_, found)| found.len()).sum());
    if items == 0 {
        return StageReport::skipped(Stage::Embed, "keine Gesichter erkannt");
    }

    let path = Path::new(&config.models.embedding);
    if !path.is_file() {
        return StageReport::skipped(
            Stage::Embed,
            format!("Modelldatei fehlt: {}", path.display()),
        );
    }

    let built = settings::embedder(config).and_then(|embedder_settings| {
        ArcFaceEmbedder::load(path, embedder_settings).map_err(|error| error.to_string())
    });
    let embedder = match built {
        Ok(embedder) => embedder,
        Err(reason) => return StageReport::skipped(Stage::Embed, reason),
    };

    let mut failed = 0_u64;
    let samples = time(repeats, || {
        failed = 0;
        for (index, found) in faces {
            let Some(file) = files.get(*index) else {
                failed += count(found.len());
                continue;
            };
            let Ok(bytes) = read(file) else {
                failed += count(found.len());
                continue;
            };
            for face in found {
                if embedder
                    .embed(ImageRef::new(&bytes, file.format), face)
                    .is_err()
                {
                    failed += 1;
                }
            }
        }
    });

    StageReport::measured(Stage::Embed, items, failed, repeats, &samples)
}

/// Gruppiert synthetische Vektoren mit den Einstellungen aus der Konfiguration.
fn cluster_stage(config: &Config, faces: usize, repeats: u32) -> StageReport {
    let vectors = synthetic::vectors(faces);
    let mut error: Option<String> = None;
    let samples = time(repeats, || {
        if let Err(reason) = cluster_vectors(&vectors, config) {
            error = Some(reason);
        }
    });

    match error {
        Some(reason) => StageReport::skipped(Stage::Cluster, reason),
        None => StageReport::measured(Stage::Cluster, count(faces), 0, repeats, &samples),
    }
}

/// Gruppiert Vektoren mit dem Verfahren, das die Rückfallregel auswählt.
///
/// Öffentlich, weil der Bericht Zahlen trägt und keine Gruppen: Dass derselbe
/// Eingang dieselben Gruppen ergibt (AC-5), lässt sich nur hier prüfen.
///
/// # Errors
///
/// Liefert den Text des Verfahrens, wenn es nicht rechnen konnte.
pub fn cluster_vectors(vectors: &[Vec<f32>], config: &Config) -> Result<Labels, String> {
    let settings = ClusterSettings {
        min_points: config.clustering.min_points,
        min_cluster_size: config.clustering.min_cluster_size,
    };
    let requested = match config.clustering.method {
        RequestedMethod::Dbscan => Method::Dbscan,
        RequestedMethod::Hdbscan => Method::Hdbscan,
    };
    let method = effective_method(
        requested,
        vectors.len(),
        config.clustering.hdbscan_min_faces,
    );

    // `dbscan` und `hdbscan` bekommen eine Distanzfunktion, weil der Kern keine
    // Vektoren speichert, sondern Abstände erfragt.
    let distance = |left: usize, right: usize| -> f32 {
        let (Some(left), Some(right)) = (vectors.get(left), vectors.get(right)) else {
            return 1.0;
        };
        let dot: f32 = left.iter().zip(right).map(|(a, b)| a * b).sum();
        (1.0 - dot).clamp(0.0, 2.0)
    };

    match method {
        Method::Dbscan => dbscan(
            vectors.len(),
            config.clustering.threshold,
            settings,
            distance,
        ),
        Method::Hdbscan => hdbscan(vectors.len(), settings, distance),
    }
}

/// Liest eine Datei des Korpus.
fn read(file: &CorpusFile) -> Result<Vec<u8>, std::io::Error> {
    std::fs::read(&file.path)
}

/// Führt eine Stufe `repeats`-mal aus und liefert die Dauern in Millisekunden.
///
/// Der erste Aufruf wird nicht gemessen: Er zahlt das Füllen der Caches und das
/// erste Anlegen von Puffern, was keiner der folgenden Aufrufe wiederholt.
fn time(repeats: u32, mut body: impl FnMut()) -> Vec<f64> {
    body();
    (0..repeats)
        .map(|_| {
            let start = Instant::now();
            body();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect()
}

/// Rechnet die Zahl der Dateien in den Berichtstyp um.
fn count(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

/// Beschreibt die Modelldateien für den Kopf des Berichts.
fn describe_models(config: &Config, load_ms: Option<f64>) -> String {
    let loaded = load_ms.map_or(String::new(), |ms| format!(" (geladen in {ms:.0} ms)"));
    format!(
        "{}, {}{loaded}",
        config.models.detector, config.models.embedding
    )
}

/// Die Stufe `scan`: Prüfsummen über die sortierte Liste.
///
/// Das Verzeichnisgehen selbst ist nicht Teil der Zahl: Es hängt von der
/// Verzeichnisstruktur ab, nicht von der Pipeline, und wäre bei 100.000 Dateien
/// über Unterverzeichnisse eine andere Messung als hier.
fn scan_stage(files: &[CorpusFile], repeats: u32) -> StageReport {
    let sources: Vec<_> = files.iter().map(CorpusFile::as_source).collect();
    let source = FsPhotoSource::new();
    let mut failed = 0_u64;
    let samples = time(repeats, || {
        failed = count(
            source
                .hash_all(&sources)
                .iter()
                .filter(|outcome| !matches!(outcome, HashOutcome::Hashed(_)))
                .count(),
        );
    });

    StageReport::measured(Stage::Scan, count(files.len()), failed, repeats, &samples)
}

/// Die Stufe `decode`: kodierte Bytes zu Pixeln.
fn decode_stage(files: &[CorpusFile], repeats: u32) -> StageReport {
    let mut failed = 0_u64;
    let samples = time(repeats, || {
        failed = count(
            files
                .iter()
                .filter(|file| {
                    read(file)
                        .map_err(|_| ())
                        .and_then(|bytes| vision_decode(&bytes, file.format).map_err(|_| ()))
                        .is_err()
                })
                .count(),
        );
    });

    StageReport::measured(Stage::Decode, count(files.len()), failed, repeats, &samples)
}
