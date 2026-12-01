//! Plugin-Host: lädt Ausgabe-Plugins als WASI-Component-Model-Komponenten.
//!
//! Ein Plugin ist eine `.wasm`-Datei, die eine Zeichenkette aus einem Dokument
//! macht. Mehr kann es nicht: Es bekommt das Dokument als Wert, keine Ports,
//! keinen Bestand. Das ist keine Einschränkung aus Vorsicht, sondern die
//! Bedingung dafür, dass ein Plugin eine Erweiterung bleibt und nicht ein
//! zweiter Kern wird (`constitution.md`, Architektur 5).
//!
//! **Was der Gast trotzdem kann — und was nicht.** Ein Gast mit `std` importiert
//! WASI (`wasi:io/poll`), das lässt sich nicht vermeiden. Der Host verlinkt
//! deshalb eine `WasiCtx` **ohne** vorab geöffnete Verzeichnisse, ohne
//! Umgebung, ohne Argumente und ohne Socket-Host. Es gibt keinen Weg nach
//! draußen, auch wenn die Importe existieren.
//!
//! **Grenzen.** Speicher über `StoreLimits`, Rechenzeit über Fuel. Ein Plugin,
//! das beides überschreitet, wird abgebrochen — nicht ignoriert, nicht
//! weiterlaufen gelassen.

use std::path::{Path, PathBuf};

use photopersons_adapter_vision::{Similarity, crop_aligned, decode};
use photopersons_domain::{
    Clusterer, ClusteringError, ClusteringRequest, DetectedFace, EMBEDDING_DIMENSIONS, Embedding,
    ExportDocument, ExportFormatter, ExportPerson, ExportPhoto, FaceEmbedder, FaceId, FormatError,
    ImageRef, Labels, Method, ModelName, VisionError,
};
use wasmtime::component::{Component, Linker};
use wasmtime::{Config as WasmConfig, Engine, Store, StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{ResourceTable, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

// Das WIT ist die Wahrheit über die Schnittstelle; die Bindings entstehen
// daraus, nicht aus handgeschriebenem Code.
wasmtime::component::bindgen!({
    path: "../../wit/formatter.wit",
    world: "formatter",
});

use photopersons::formatter::types as wit;

// Eigener Modulbereich: `bindgen!` legt je WIT-Paket ein Modul an. Zwei Aufrufe
// im selben Bereich würden denselben Namen doppelt definieren.
mod cluster_wit {
    wasmtime::component::bindgen!({
        path: "../../wit/clusterer.wit",
        world: "clusterer",
    });
}

use cluster_wit::photopersons::clusterer::types as cluster_types;

mod embed_wit {
    wasmtime::component::bindgen!({
        path: "../../wit/embedder.wit",
        world: "embedder",
    });
}

use embed_wit::photopersons::embedder::types as embed_types;

/// Die ABI der Gruppierungs-Kategorie.
///
/// Eine eigene Version neben `photopersons:formatter@0.1.0`: Zwei Kategorien
/// dürfen sich einzeln weiterentwickeln.
pub const CLUSTERING_ABI: &str = "photopersons:clusterer@0.1.0";

/// Die ABI der Embedding-Kategorie.
///
/// Dritte eigene Version: Jede Kategorie entwickelt sich einzeln weiter.
pub const EMBEDDING_ABI: &str = "photopersons:embedder@0.1.0";

/// Die ABI, die dieser Host spricht.
pub const ABI: &str = "photopersons:formatter@0.1.0";

/// Vorgabe für die Rechenzeit eines Plugin-Aufrufs.
///
/// Eine Obergrenze gegen Endlosschleifen, keine Laufzeitzusage: Wie viel Fuel
/// ein Plugin braucht, hängt von seinem Code ab.
pub const DEFAULT_FUEL: u64 = 100_000_000;

/// Vorgabe für den Speicher eines Plugins in Megabyte.
pub const DEFAULT_MEMORY_MB: u64 = 64;

/// Fuel für die Schnittstellenprüfung beim Laden.
///
/// Reichlich bemessen: Die Prüfung soll belegen, dass die Komponente die
/// richtige Schnittstelle anbietet, nicht dass sie in die Grenzen des
/// Betreibers passt.
const PROBE_FUEL: u64 = 10_000_000_000;

/// Fehler beim Laden oder Ausführen eines Plugins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginError {
    /// Die Datei ließ sich nicht lesen.
    Unreadable {
        /// Der Pfad, wie er in der Konfiguration stand.
        path: PathBuf,
        /// Was das Betriebssystem gesagt hat.
        reason: String,
    },
    /// Die Datei ist keine WebAssembly-Komponente.
    ///
    /// Ein einfaches Wasm-Modul ist keine Komponente; es hat keine typisierten
    /// Importe und Exporte.
    NotAComponent {
        /// Der Pfad.
        path: PathBuf,
        /// Was der Übersetzer gesagt hat.
        reason: String,
    },
    /// Die Komponente ist geladen, aber nicht bereit.
    ///
    /// `load` im Gast ist gescheitert — Gewichte unlesbar, Modell passt nicht
    /// zur erwarteten Dimension. Das ist ein Fehler beim Start, nicht je
    /// Gesicht: Ein Gast ohne Modell würde jeden Aufruf erneut scheitern lassen.
    NotReady {
        /// Der Pfad.
        path: PathBuf,
        /// Was der Gast gesagt hat.
        reason: String,
    },
    /// Die Komponente spricht eine andere Schnittstelle als erwartet.
    ForeignInterface {
        /// Der Pfad.
        path: PathBuf,
        /// Die Schnittstelle, die erwartet war.
        ///
        /// Sie gehört in die Meldung, weil zwei Kategorien zwei Schnittstellen
        /// haben: Wer versehentlich ein Ausgabe-Plugin als Gruppierung einträgt,
        /// soll den Namen der erwarteten Schnittstelle lesen, nicht den der
        /// anderen.
        expected: &'static str,
        /// Was der Übersetzer gesagt hat.
        reason: String,
    },
}

impl std::fmt::Display for PluginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable { path, reason } => write!(
                f,
                "Das Plugin {} ließ sich nicht lesen: {reason}",
                path.display()
            ),
            Self::NotAComponent { path, reason } => write!(
                f,
                "{} ist keine WebAssembly-Komponente: {reason}",
                path.display()
            ),
            Self::NotReady { path, reason } => write!(
                f,
                "Das Plugin {} ist nicht bereit: {reason}",
                path.display()
            ),
            Self::ForeignInterface {
                path,
                expected,
                reason,
            } => write!(
                f,
                "{} spricht nicht die Schnittstelle {expected}: {reason}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for PluginError {}

/// Zustand eines Plugin-Aufrufs: WASI ohne Rechte und die Speichergrenze.
struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limiter: Limiter,
}

/// Speichergrenze, die mitzählt, ob sie etwas abgelehnt hat.
///
/// Warum nicht einfach `StoreLimits`? Weil sich ein Limitabbruch sonst nur am
/// Fehlertext erkennen lässt — und der unterscheidet sich je Plattform. Unter
/// Linux meldet eine Fuel-Erschöpfung nur einen Trap mit Backtrace, ohne das
/// Wort „fuel". Ein Test, der auf Textmatch baut, ist dann grün auf macOS und
/// rot auf Linux. Diese Struktur merkt sich die Ablehnung selbst.
struct Limiter {
    limits: StoreLimits,
    denied_memory: bool,
}

impl wasmtime::ResourceLimiter for Limiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let allowed = self.limits.memory_growing(current, desired, maximum)?;
        if !allowed {
            self.denied_memory = true;
        }
        Ok(allowed)
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        self.limits.table_growing(current, desired, maximum)
    }

    fn memory_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()> {
        self.denied_memory = true;
        self.limits.memory_grow_failed(error)
    }
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// Baut einen Store mit den übergebenen Grenzen.
///
/// Gemeinsam für alle Kategorien: gleiche Sandbox, gleiche Grenzen. Eine zweite
/// Kopie wäre eine zweite Stelle, an der die Sandbox versehentlich weiter wird.
fn build_store(engine: &Engine, fuel: u64, memory_bytes: usize) -> Result<Store<State>, String> {
    let limits = StoreLimitsBuilder::new().memory_size(memory_bytes).build();
    let mut store = Store::new(
        engine,
        State {
            // Leer: keine Verzeichnisse, keine Umgebung, keine Argumente.
            wasi: WasiCtxBuilder::new().build(),
            table: ResourceTable::new(),
            limiter: Limiter {
                limits,
                denied_memory: false,
            },
        },
    );
    store.limiter(|state| &mut state.limiter);
    store.set_fuel(fuel).map_err(|error| error.to_string())?;
    Ok(store)
}

/// Welche Grenze gerissen wurde, ohne Pfad — für Meldungen, die den Pfad
/// schon selbst nennen.
///
/// Dieselbe Einordnung wie [`failure_message`]: über den Zustand des Stores,
/// nicht über den Fehlertext.
fn limit_reason(store: &Store<State>, fuel: u64, memory_bytes: usize) -> Option<String> {
    if store.data().limiter.denied_memory {
        Some(format!(
            "Speicherlimit von {memory_bytes} Bytes überschritten"
        ))
    } else if matches!(store.get_fuel(), Ok(0) | Err(_)) {
        Some(format!("Fuel-Limit von {fuel} überschritten"))
    } else {
        None
    }
}

/// Ordnet einen Abbruch ein: Speicherlimit, Fuel oder gewöhnlicher Fehler.
///
/// Die Einordnung liest den **Zustand** des Stores, nicht den Fehlertext. Der
/// Text unterscheidet sich je Plattform: Unter Linux meldet eine
/// Fuel-Erschöpfung nur einen Trap mit Backtrace, ohne das Wort „fuel". Ein
/// Test, der auf Textmatch baut, wäre grün auf macOS und rot auf Linux — genau
/// das passierte im ersten CI-Lauf.
fn failure_message(
    path: &Path,
    store: &Store<State>,
    fuel: u64,
    memory_bytes: usize,
    reason: &str,
) -> String {
    let memory_denied = store.data().limiter.denied_memory;
    let fuel_gone = matches!(store.get_fuel(), Ok(0) | Err(_));
    if fuel_gone && !memory_denied {
        format!(
            "{} hat das Fuel-Limit von {fuel} überschritten",
            path.display()
        )
    } else if memory_denied {
        format!(
            "{} hat das Speicherlimit von {memory_bytes} Bytes überschritten",
            path.display()
        )
    } else {
        format!("{} ist gescheitert: {reason}", path.display())
    }
}

/// Ein geladenes Ausgabe-Plugin.
///
/// Das Laden und Übersetzen der Komponente passiert einmal; jeder Aufruf
/// bekommt einen frischen `Store`, damit ein Plugin keine Zustände zwischen
/// zwei Ausgaben mitschleppt.
pub struct WasmFormatter {
    engine: Engine,
    component: Component,
    path: PathBuf,
    fuel: u64,
    memory_bytes: usize,
}

impl std::fmt::Debug for WasmFormatter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasmFormatter")
            .field("path", &self.path)
            .field("fuel", &self.fuel)
            .field("memory_bytes", &self.memory_bytes)
            .finish_non_exhaustive()
    }
}

fn engine() -> Result<Engine, String> {
    let mut config = WasmConfig::new();
    // Fuel ist die Rechenzeitgrenze; ohne diese Zeile schlägt `set_fuel` fehl.
    config.consume_fuel(true);
    Engine::new(&config).map_err(|error| error.to_string())
}

impl WasmFormatter {
    /// Lädt eine Komponente aus einer Datei.
    ///
    /// # Errors
    ///
    /// Liefert [`PluginError::Unreadable`], wenn die Datei fehlt oder nicht
    /// lesbar ist, [`PluginError::NotAComponent`], wenn sie kein
    /// Component-Model-Binary ist, und [`PluginError::ForeignInterface`], wenn
    /// sie die erwartete Schnittstelle nicht anbietet.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, PluginError> {
        Self::with_limits(path, DEFAULT_FUEL, DEFAULT_MEMORY_MB)
    }

    /// Lädt eine Komponente mit eigenen Grenzen.
    ///
    /// # Errors
    ///
    /// Wie [`Self::load`].
    pub fn with_limits(
        path: impl AsRef<Path>,
        fuel: u64,
        memory_mb: u64,
    ) -> Result<Self, PluginError> {
        let path = path.as_ref().to_path_buf();
        let engine = engine().map_err(|reason| PluginError::NotAComponent {
            path: path.clone(),
            reason,
        })?;

        let bytes = std::fs::read(&path).map_err(|error| PluginError::Unreadable {
            path: path.clone(),
            reason: error.to_string(),
        })?;

        let component =
            Component::new(&engine, &bytes).map_err(|error| PluginError::NotAComponent {
                path: path.clone(),
                reason: first_line(&error.to_string()),
            })?;

        // Die Schnittstelle prüfen, bevor sie gebraucht wird: Ein Fehler beim
        // Laden nennt den Pfad, ein Fehler beim ersten Export wäre später und
        // schwerer zuzuordnen.
        let probe = Self {
            engine: engine.clone(),
            component: component.clone(),
            path: path.clone(),
            fuel,
            memory_bytes: usize::try_from(memory_mb.saturating_mul(1024 * 1024))
                .unwrap_or(usize::MAX),
        };
        // Die Prüfung läuft mit eigenen, großzügigen Grenzen: Sie soll die
        // Schnittstelle belegen, nicht die Grenzen des Betreibers vorwegnehmen.
        // Mit den Betriebsgrenzen wäre ein kleines Fuel-Limit schon beim Laden
        // ein Fehler — und würde als „fremde Schnittstelle" gemeldet, was
        // falsch wäre.
        probe
            .probe()
            .map_err(|reason| PluginError::ForeignInterface {
                path: path.clone(),
                expected: ABI,
                reason,
            })?;

        Ok(Self {
            engine,
            component,
            path,
            fuel,
            memory_bytes: usize::try_from(memory_mb.saturating_mul(1024 * 1024))
                .unwrap_or(usize::MAX),
        })
    }

    /// Der Pfad, aus dem das Plugin geladen wurde.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Baut einen Store mit den übergebenen Grenzen.
    fn build_store(&self, fuel: u64, memory_bytes: usize) -> Result<Store<State>, String> {
        build_store(&self.engine, fuel, memory_bytes)
    }

    /// Instanziiert die Komponente in einen fertigen Store.
    fn instantiate_in(&self, store: &mut Store<State>) -> Result<Formatter, String> {
        let mut linker = Linker::<State>::new(&self.engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|error| error.to_string())?;
        Formatter::instantiate(store, &self.component, &linker)
            .map_err(|error| first_line(&error.to_string()))
    }

    /// Prüft beim Laden, dass die Schnittstelle stimmt — mit eigenen Grenzen.
    fn probe(&self) -> Result<(), String> {
        let mut store = self.build_store(PROBE_FUEL, usize::MAX)?;
        self.instantiate_in(&mut store).map(|_| ())
    }
}

impl WasmFormatter {
    /// Ordnet einen Abbruch ein: Speicherlimit, Fuel oder gewöhnlicher Fehler.
    ///
    /// Die Einordnung liest den **Zustand** des Stores, nicht den Fehlertext.
    /// Der Text unterscheidet sich je Plattform: Unter Linux meldet eine
    /// Fuel-Erschöpfung nur einen Trap mit Backtrace, ohne das Wort „fuel".
    /// Ein Test, der auf Textmatch baut, wäre grün auf macOS und rot auf Linux —
    /// genau das passierte im ersten CI-Lauf.
    fn classify(&self, store: &Store<State>, reason: &str) -> FormatError {
        FormatError::Failed(failure_message(
            &self.path,
            store,
            self.fuel,
            self.memory_bytes,
            reason,
        ))
    }
}

impl ExportFormatter for WasmFormatter {
    fn format(&self, document: &ExportDocument) -> Result<String, FormatError> {
        let mut store = self
            .build_store(self.fuel, self.memory_bytes)
            .map_err(|reason| FormatError::Failed(format!("{}: {reason}", self.path.display())))?;

        // Die Instanziierung kann selbst an den Grenzen scheitern — ein
        // Speicherlimit unter der Mindestgröße des Moduls fällt hier auf, nicht
        // beim Aufruf. Beide Wege laufen deshalb durch dieselbe Einordnung.
        let instance = match self.instantiate_in(&mut store) {
            Ok(instance) => instance,
            Err(reason) => return Err(self.classify(&store, &reason)),
        };

        let wit_document = to_wit(document);

        match instance.call_format(&mut store, &wit_document) {
            Ok(Ok(text)) => Ok(text),
            Ok(Err(message)) => Err(FormatError::Failed(message)),
            Err(trap) => Err(self.classify(&store, &trap.to_string())),
        }
    }
}

/// Übersetzt das Dokument in die WIT-Form.
fn to_wit(document: &ExportDocument) -> wit::Document {
    wit::Document {
        version: document.version,
        persons: document.persons.iter().map(person_to_wit).collect(),
    }
}

fn person_to_wit(person: &ExportPerson) -> wit::Person {
    wit::Person {
        id: person.id.get(),
        name: person.name.as_str().to_owned(),
        faces: u32::try_from(person.faces).unwrap_or(u32::MAX),
        photos: person.photos.iter().map(photo_to_wit).collect(),
    }
}

fn photo_to_wit(photo: &ExportPhoto) -> wit::Photo {
    wit::Photo {
        id: photo.id.get(),
        paths: photo.paths.clone(),
    }
}

/// Die erste Zeile einer mehrzeiligen Meldung.
///
/// Wasmtime hängt an Fehler gern Kontextzeilen; für eine Meldung an den Nutzer
/// ist die erste Zeile die Aussage.
fn first_line(message: &str) -> String {
    message.lines().next().unwrap_or(message).to_owned()
}

/// Ein geladenes Gruppierungs-Plugin.
///
/// Dieselbe Mechanik wie beim Formatter: Die Komponente wird einmal übersetzt,
/// jeder Aufruf bekommt einen frischen `Store` mit eigener Sandbox und eigenen
/// Grenzen.
pub struct WasmClusterer {
    engine: Engine,
    component: Component,
    path: PathBuf,
    /// Der Name, unter dem die Gruppen gespeichert werden.
    name: String,
    fuel: u64,
    memory_bytes: usize,
}

impl std::fmt::Debug for WasmClusterer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasmClusterer")
            .field("path", &self.path)
            .field("name", &self.name)
            .field("fuel", &self.fuel)
            .field("memory_bytes", &self.memory_bytes)
            .finish_non_exhaustive()
    }
}

impl WasmClusterer {
    /// Lädt eine Komponente aus einer Datei.
    ///
    /// # Errors
    ///
    /// Liefert [`PluginError::Unreadable`], wenn die Datei fehlt oder nicht
    /// lesbar ist, [`PluginError::NotAComponent`], wenn sie kein
    /// Component-Model-Binary ist, und [`PluginError::ForeignInterface`], wenn
    /// sie die Gruppierungs-Schnittstelle nicht anbietet.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, PluginError> {
        Self::with_limits(path, DEFAULT_FUEL, DEFAULT_MEMORY_MB)
    }

    /// Lädt eine Komponente mit eigenen Grenzen.
    ///
    /// # Errors
    ///
    /// Wie [`Self::load`].
    pub fn with_limits(
        path: impl AsRef<Path>,
        fuel: u64,
        memory_mb: u64,
    ) -> Result<Self, PluginError> {
        let path = path.as_ref().to_path_buf();
        let engine = engine().map_err(|reason| PluginError::NotAComponent {
            path: path.clone(),
            reason,
        })?;

        let bytes = std::fs::read(&path).map_err(|error| PluginError::Unreadable {
            path: path.clone(),
            reason: error.to_string(),
        })?;

        let component =
            Component::new(&engine, &bytes).map_err(|error| PluginError::NotAComponent {
                path: path.clone(),
                reason: first_line(&error.to_string()),
            })?;

        // Der Name kommt aus dem Dateinamen: „cluster-demo.wasm" wird zu
        // „cluster-demo". Er landet in `clusters.method` und ist damit die
        // Antwort auf die Frage, womit eine Gruppe entstanden ist.
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .filter(|stem| !stem.is_empty())
            .unwrap_or_else(|| "plugin".to_owned());

        let memory_bytes =
            usize::try_from(memory_mb.saturating_mul(1024 * 1024)).unwrap_or(usize::MAX);

        let probe = Self {
            engine: engine.clone(),
            component: component.clone(),
            path: path.clone(),
            name: name.clone(),
            fuel,
            memory_bytes,
        };
        probe
            .probe()
            .map_err(|reason| PluginError::ForeignInterface {
                path: path.clone(),
                expected: CLUSTERING_ABI,
                reason,
            })?;

        Ok(Self {
            engine,
            component,
            path,
            name,
            fuel,
            memory_bytes,
        })
    }

    /// Der Pfad, aus dem das Plugin geladen wurde.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Instanziiert die Komponente in einen fertigen Store.
    fn instantiate_in(&self, store: &mut Store<State>) -> Result<cluster_wit::Clusterer, String> {
        let mut linker = Linker::<State>::new(&self.engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|error| error.to_string())?;
        cluster_wit::Clusterer::instantiate(store, &self.component, &linker)
            .map_err(|error| first_line(&error.to_string()))
    }

    /// Prüft beim Laden die Schnittstelle — mit eigenen, großzügigen Grenzen.
    fn probe(&self) -> Result<(), String> {
        let mut store = build_store(&self.engine, PROBE_FUEL, usize::MAX)?;
        self.instantiate_in(&mut store).map(|_| ())
    }

    /// Ordnet einen Abbruch ein; wie beim Formatter über den Store-Zustand.
    fn classify(&self, store: &Store<State>, reason: &str) -> ClusteringError {
        ClusteringError::Failed(failure_message(
            &self.path,
            store,
            self.fuel,
            self.memory_bytes,
            reason,
        ))
    }

    /// Was der Aufruf im Gast schätzungsweise braucht.
    ///
    /// Grob, aber bewusst großzügig: Vektoren, Kennungen und Rahmen. Der Wert
    /// entscheidet, ob das Plugin überhaupt aufgerufen wird; er ist keine
    /// Laufzeitzusage.
    fn estimated_bytes(points: usize) -> usize {
        let per_point = EMBEDDING_DIMENSIONS.saturating_mul(4).saturating_add(16);
        points.saturating_mul(per_point)
    }
}

impl Clusterer for WasmClusterer {
    fn method_name(&self) -> &str {
        &self.name
    }

    fn cluster(&self, request: ClusteringRequest<'_>) -> Result<Labels, ClusteringError> {
        // Vor dem Aufruf, nicht danach: Ein Bestand, der nicht hineinpasst,
        // soll eine Meldung mit beiden Zahlen ergeben — nicht einen Abbruch
        // mitten im Gast, dessen Ursache man am Fehlertext raten müsste.
        let needed = Self::estimated_bytes(request.points.len());
        if needed > self.memory_bytes {
            return Err(ClusteringError::Failed(format!(
                "{}: {} gesichter brauchen geschätzt {} Bytes, erlaubt sind {} — \
                 [plugins] memory_mb erhöhen",
                self.path.display(),
                request.points.len(),
                needed,
                self.memory_bytes
            )));
        }

        let faces: Vec<FaceId> = request.points.iter().map(|(face, _)| *face).collect();
        let points: Vec<cluster_types::Point> = request
            .points
            .iter()
            .map(|(face, embedding)| cluster_types::Point {
                face: face.get(),
                values: embedding.values().to_vec(),
            })
            .collect();

        let method = match request.method {
            Method::Dbscan => cluster_types::Method::Dbscan,
            Method::Hdbscan => cluster_types::Method::Hdbscan,
        };
        let settings = cluster_types::Settings {
            min_points: u32::try_from(request.settings.min_points).unwrap_or(u32::MAX),
            min_cluster_size: u32::try_from(request.settings.min_cluster_size).unwrap_or(u32::MAX),
            threshold: request.threshold,
        };

        let mut store =
            build_store(&self.engine, self.fuel, self.memory_bytes).map_err(|reason| {
                ClusteringError::Failed(format!("{}: {reason}", self.path.display()))
            })?;

        let instance = match self.instantiate_in(&mut store) {
            Ok(instance) => instance,
            Err(reason) => return Err(self.classify(&store, &reason)),
        };

        match instance.call_cluster(&mut store, method, settings, &points) {
            Ok(Ok(answers)) => {
                // Zuordnung über die Kennung, nicht über die Position.
                let answers: Vec<(FaceId, Option<u32>)> = answers
                    .iter()
                    .map(|answer| (FaceId::new(answer.face), answer.group))
                    .collect();
                Labels::from_answers(&faces, &answers)
            }
            Ok(Err(message)) => Err(ClusteringError::Failed(format!(
                "{}: {message}",
                self.path.display()
            ))),
            Err(trap) => Err(self.classify(&store, &trap.to_string())),
        }
    }
}

/// Ein geladenes Embedding-Plugin samt Modell.
///
/// **Anders als Formatter und Gruppierung hält dieser Adapter Zustand.** Die
/// Gewichte eines Modells sind hunderte Megabyte; sie je Aufruf zu laden wäre
/// kein Plugin, sondern ein Bremsklotz. Der Gast wird deshalb einmal
/// instanziiert und behält seine Sandbox — mit denselben Grenzen, aber über die
/// Lebensdauer des Adapters.
struct Ready {
    store: Store<State>,
    instance: embed_wit::Embedder,
}

/// Ein Embedding-Verfahren als Komponente.
///
/// Erfüllt denselben Port wie [`ArcFaceEmbedder`]: Dekodieren und Ausrichten
/// bleiben hier, nur die Rechnung wandert in den Gast.
///
/// [`ArcFaceEmbedder`]: photopersons_adapter_vision::ArcFaceEmbedder
pub struct WasmEmbedder {
    path: PathBuf,
    model: ModelName,
    size: u32,
    dimensions: usize,
    fuel: u64,
    memory_bytes: usize,
    ready: std::sync::Mutex<Ready>,
}

impl std::fmt::Debug for WasmEmbedder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasmEmbedder")
            .field("path", &self.path)
            .field("model", &self.model)
            .field("size", &self.size)
            .field("dimensions", &self.dimensions)
            .field("fuel", &self.fuel)
            .field("memory_bytes", &self.memory_bytes)
            .finish_non_exhaustive()
    }
}

impl WasmEmbedder {
    /// Lädt eine Komponente und übergibt ihr die Gewichte.
    ///
    /// `model_bytes` darf leer sein, wenn das Plugin keine Gewichte braucht.
    /// Zurückgemeldete Dimension und `dimensions` müssen übereinstimmen; sonst
    /// bricht das Laden ab, statt später einen Vektor falscher Länge zu
    /// erzeugen (AC-7: ein Fehler beim Start, nicht je Gesicht).
    ///
    /// # Errors
    ///
    /// Liefert [`PluginError::Unreadable`], wenn die Datei fehlt,
    /// [`PluginError::NotAComponent`], wenn sie keine Komponente ist,
    /// [`PluginError::ForeignInterface`], wenn sie die Embedding-Schnittstelle
    /// nicht anbietet, und [`PluginError::NotReady`], wenn `load` im Gast
    /// scheitert.
    pub fn load(
        path: impl AsRef<Path>,
        model_bytes: &[u8],
        model_label: &str,
        settings: EmbedSettings,
    ) -> Result<Self, PluginError> {
        let path = path.as_ref().to_path_buf();
        let (engine, component) = compile(&path)?;

        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .filter(|stem| !stem.is_empty())
            .unwrap_or_else(|| "embedding-plugin".to_owned());
        // Der Modellname landet an jedem gespeicherten Vektor. Zwei Plugins mit
        // demselben Dateinamen, aber verschiedenen Gewichten dürfen nicht
        // dieselben Vektoren erzeugen und sich für gleich halten.
        let name = if model_label.is_empty() {
            stem
        } else {
            format!("{stem}+{model_label}")
        };
        let model = ModelName::new(name).map_err(|error| PluginError::NotAComponent {
            path: path.clone(),
            reason: error.to_string(),
        })?;

        let (mut store, instance) = instantiate(&engine, &component, &path, settings)?;

        let wit_settings = embed_types::Settings {
            size: settings.size,
            dimensions: u32::try_from(settings.dimensions).unwrap_or(u32::MAX),
        };
        let reported = match instance.call_load(&mut store, model_bytes, wit_settings) {
            Ok(Ok(dimension)) => dimension,
            Ok(Err(message)) => {
                return Err(PluginError::NotReady {
                    path: path.clone(),
                    reason: format!("load: {message}"),
                });
            }
            Err(trap) => {
                return Err(PluginError::NotReady {
                    path: path.clone(),
                    reason: limit_reason(&store, settings.fuel, settings.memory_bytes)
                        .unwrap_or_else(|| first_line(&trap.to_string())),
                });
            }
        };

        if usize::try_from(reported).ok() != Some(settings.dimensions) {
            return Err(PluginError::NotReady {
                path: path.clone(),
                reason: format!(
                    "das Modell erzeugt {reported} Werte, erwartet sind {}",
                    settings.dimensions
                ),
            });
        }

        Ok(Self {
            path,
            model,
            size: settings.size,
            dimensions: settings.dimensions,
            fuel: settings.fuel,
            memory_bytes: settings.memory_bytes,
            ready: std::sync::Mutex::new(Ready { store, instance }),
        })
    }

    /// Der Pfad, aus dem das Plugin geladen wurde.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Prüft die Antwort des Gasts und macht daraus ein [`Embedding`].
    ///
    /// Geprüft wird, statt geglaubt: Länge, Endlichkeit und Nullvektor sind
    /// Zusagen des Kerns, nicht des Gasts.
    fn accept(&self, values: &[f32]) -> Result<Embedding, VisionError> {
        if values.len() != self.dimensions {
            return Err(VisionError::Inference(format!(
                "{} lieferte {} Werte, erwartet sind {}",
                self.path.display(),
                values.len(),
                self.dimensions
            )));
        }
        if values.iter().any(|value| !value.is_finite()) {
            return Err(VisionError::Inference(format!(
                "{} lieferte einen Vektor mit NaN oder unendlich",
                self.path.display()
            )));
        }
        let norm = values.iter().map(|value| value * value).sum::<f32>().sqrt();
        if !norm.is_finite() || norm <= 0.0 {
            return Err(VisionError::Inference(format!(
                "{} lieferte den Nullvektor; daraus lässt sich kein Winkel bilden",
                self.path.display()
            )));
        }

        // Normieren ist Aufgabe des Kerns: „Gesichter werden über den Winkel
        // verglichen" ist eine Domain-Zusage, kein Plugin-Vertrag.
        let normalized: Vec<f32> = values.iter().map(|value| value / norm).collect();
        Embedding::new(normalized, self.model.clone())
            .map_err(|error| VisionError::Inference(format!("{}: {error}", self.path.display())))
    }
}

/// Liest eine Komponente und übersetzt sie.
fn compile(path: &Path) -> Result<(Engine, Component), PluginError> {
    let engine = engine().map_err(|reason| PluginError::NotAComponent {
        path: path.to_path_buf(),
        reason,
    })?;
    let bytes = std::fs::read(path).map_err(|error| PluginError::Unreadable {
        path: path.to_path_buf(),
        reason: error.to_string(),
    })?;
    let component =
        Component::new(&engine, &bytes).map_err(|error| PluginError::NotAComponent {
            path: path.to_path_buf(),
            reason: first_line(&error.to_string()),
        })?;
    Ok((engine, component))
}

/// Baut den Store des Gasts und instanziiert ihn.
///
/// Zwei Ursachen sind möglich, und sie brauchen verschiedene Meldungen: eine
/// fremde Schnittstelle oder eine gerissene Grenze. Der Fehlertext verrät die
/// Grenze nicht (er unterscheidet sich je Plattform), deshalb entscheidet der
/// Store-Zustand — wie beim Formatter.
fn instantiate(
    engine: &Engine,
    component: &Component,
    path: &Path,
    settings: EmbedSettings,
) -> Result<(Store<State>, embed_wit::Embedder), PluginError> {
    let mut store =
        build_store(engine, settings.fuel, settings.memory_bytes).map_err(|reason| {
            PluginError::NotAComponent {
                path: path.to_path_buf(),
                reason,
            }
        })?;
    let mut linker = Linker::<State>::new(engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
        .map_err(|error| error.to_string())
        .map_err(|reason| PluginError::NotAComponent {
            path: path.to_path_buf(),
            reason,
        })?;

    match embed_wit::Embedder::instantiate(&mut store, component, &linker) {
        Ok(instance) => Ok((store, instance)),
        Err(error) => Err(
            match limit_reason(&store, settings.fuel, settings.memory_bytes) {
                Some(reason) => PluginError::NotReady {
                    path: path.to_path_buf(),
                    reason,
                },
                None => PluginError::ForeignInterface {
                    path: path.to_path_buf(),
                    expected: EMBEDDING_ABI,
                    reason: first_line(&error.to_string()),
                },
            },
        ),
    }
}

/// Grenzen und Form, die der Host dem Gast mitteilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmbedSettings {
    /// Kantenlänge des Ausschnitts.
    pub size: u32,
    /// Erwartete Dimension des Vektors.
    pub dimensions: usize,
    /// Rechenzeitgrenze je Aufruf.
    pub fuel: u64,
    /// Speichergrenze des Gasts in Bytes.
    pub memory_bytes: usize,
}

impl FaceEmbedder for WasmEmbedder {
    fn embed(&self, image: ImageRef<'_>, face: &DetectedFace) -> Result<Embedding, VisionError> {
        let Some(landmarks) = face.landmarks() else {
            return Err(VisionError::Inference(
                "Dem Gesicht fehlen die Landmarken; ohne sie lässt es sich nicht ausrichten."
                    .to_owned(),
            ));
        };

        // Dekodieren und ausrichten mit demselben Code wie der eingebaute Weg.
        let decoded = decode(image.bytes(), image.format())?;
        let transform = Similarity::to_template(landmarks)?;
        let crop = crop_aligned(&decoded, transform, self.size)?;

        let mut guard = self
            .ready
            .lock()
            .map_err(|_| VisionError::Inference("Plugin-Sperre vergiftet".to_owned()))?;
        let ready = &mut *guard;

        // Fuel wird je Aufruf neu gesetzt; ein Lauf verbraucht es.
        ready
            .store
            .set_fuel(self.fuel)
            .map_err(|error| VisionError::Inference(error.to_string()))?;

        match ready.instance.call_embed(&mut ready.store, crop.pixels()) {
            Ok(Ok(values)) => self.accept(&values),
            Ok(Err(message)) => Err(VisionError::Inference(format!(
                "{}: {message}",
                self.path.display()
            ))),
            Err(trap) => Err(VisionError::ModelUnavailable(failure_message(
                &self.path,
                &ready.store,
                self.fuel,
                self.memory_bytes,
                &trap.to_string(),
            ))),
        }
    }

    fn model_name(&self) -> &ModelName {
        &self.model
    }
}
