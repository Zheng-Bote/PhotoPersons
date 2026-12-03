//! Tests des Anwendungsfalls „gruppieren“.
//!
//! Bestand ist ein Testdoppel: Der Test prüft, was der Dienst mit den Vektoren
//! tut — welche Verfahren er wählt, was er speichert und wie er zählt. Die
//! Verfahren selbst sind im Kern gegen synthetische Daten geprüft.

use std::sync::Mutex;

use photopersons_application::ClusterService;
use photopersons_domain::{
    ClusterId, ClusterSettings, ClusterStore, Embedding, FaceId, Method, ModelName, StorageError,
    StoredCluster,
};

/// Bestand mit vorgegebenen Vektoren; merkt sich die gespeicherten Gruppen.
#[derive(Debug, Default)]
struct FakeStore {
    vectors: Vec<(FaceId, Embedding)>,
    stored: Mutex<Vec<(String, Vec<Vec<FaceId>>)>>,
}

impl FakeStore {
    fn with_clusters(clusters: Vec<Vec<Vec<f32>>>) -> Self {
        let model = ModelName::new("arcface.onnx").expect("Modell");
        let mut vectors = Vec::new();
        let mut face = 0_u64;
        for cluster in clusters {
            for values in cluster {
                face += 1;
                let mut full = values;
                full.resize(photopersons_domain::EMBEDDING_DIMENSIONS, 0.0);
                let embedding = Embedding::normalized(full, model.clone()).expect("Vektor");
                vectors.push((FaceId::new(face), embedding));
            }
        }
        Self {
            vectors,
            stored: Mutex::new(Vec::new()),
        }
    }
}

impl ClusterStore for FakeStore {
    fn embeddings_for_clustering(
        &self,
        _model: &ModelName,
    ) -> Result<Vec<(FaceId, Embedding)>, StorageError> {
        Ok(self.vectors.clone())
    }

    fn replace_clusters(
        &self,
        _model: &ModelName,
        method: &str,
        clusters: &[Vec<FaceId>],
    ) -> Result<(), StorageError> {
        let mut stored = self.stored.lock().expect("Sperre");
        stored.clear();
        stored.push((method.to_owned(), clusters.to_vec()));
        Ok(())
    }

    fn clusters(&self, _model: &ModelName) -> Result<Vec<StoredCluster>, StorageError> {
        Ok(self
            .stored
            .lock()
            .expect("Sperre")
            .first()
            .map(|(_, clusters)| {
                clusters
                    .iter()
                    .enumerate()
                    .map(|(index, faces)| StoredCluster {
                        id: ClusterId::new(index as u64 + 1),
                        faces: faces.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }
}

fn model() -> ModelName {
    ModelName::new("arcface.onnx").expect("Modell")
}

/// Zwei klar getrennte Gruppen zu je drei Punkten.
fn two_groups() -> FakeStore {
    FakeStore::with_clusters(vec![
        vec![vec![1.0, 0.0], vec![1.0, 0.05], vec![1.0, 0.10]],
        vec![vec![0.0, 1.0], vec![0.05, 1.0], vec![0.10, 1.0]],
    ])
}

// face-clustering AC-7: Der Lauf speichert die Gruppen; ein zweiter Lauf
// ersetzt sie, statt Einträge anzuhängen.
#[test]
fn run_stores_groups_and_replaces_on_second_run() {
    let model = model();
    let store = two_groups();
    let service = ClusterService::new(
        &store,
        &model,
        Method::Dbscan,
        0.10,
        ClusterSettings::default(),
    );

    let first = service.run().expect("erster Lauf");
    assert_eq!(first.faces, 6);
    assert_eq!(first.groups, 2);
    assert_eq!(first.largest, 3);
    assert_eq!(first.noise, 0);
    assert!(first.is_consistent());

    // Zweiter Lauf: Es bleibt bei einem gespeicherten Ergebnis.
    let second = service.run().expect("zweiter Lauf");
    assert_eq!(second.groups, 2);
    let stored = store.stored.lock().expect("Sperre");
    assert_eq!(stored.len(), 1, "ein Lauf ersetzt, er hängt nicht an");
    assert_eq!(stored[0].0, "dbscan");
    assert_eq!(stored[0].1.len(), 2);
}

// face-clustering AC-7: Die gespeicherten Gruppen tragen die Kennungen der
// Gesichter, nicht ihre Position im Vektorarray — sonst zeigte die Gruppe nach
// einer Änderung am Bestand auf die falschen Gesichter.
#[test]
fn stored_groups_carry_face_ids() {
    let model = model();
    let store = two_groups();
    ClusterService::new(
        &store,
        &model,
        Method::Dbscan,
        0.2,
        ClusterSettings::default(),
    )
    .run()
    .expect("Lauf");

    let clusters = store.clusters(&model).expect("Gruppen");
    assert_eq!(clusters.len(), 2);
    let mut all: Vec<FaceId> = clusters.iter().flat_map(|c| c.faces.clone()).collect();
    all.sort_unstable();
    assert_eq!(
        all,
        vec![
            FaceId::new(1),
            FaceId::new(2),
            FaceId::new(3),
            FaceId::new(4),
            FaceId::new(5),
            FaceId::new(6),
        ]
    );
}

// face-clustering AC-7: Die größte Gruppe wird zuerst gespeichert — beim
// Ansehen steht sie damit vorn.
#[test]
fn largest_group_comes_first() {
    let model = model();
    let store = FakeStore::with_clusters(vec![
        // Kleine Gruppe zuerst, große danach.
        vec![vec![0.0, 1.0], vec![0.05, 1.0], vec![0.10, 1.0]],
        vec![
            vec![1.0, 0.0],
            vec![1.0, 0.04],
            vec![1.0, 0.08],
            vec![1.0, 0.12],
        ],
    ]);
    ClusterService::new(
        &store,
        &model,
        Method::Dbscan,
        0.10,
        ClusterSettings::default(),
    )
    .run()
    .expect("Lauf");

    let clusters = store.clusters(&model).expect("Gruppen");
    assert_eq!(clusters.first().map(StoredCluster::size), Some(4));
}

// face-clustering AC-8: Die Zusammenfassung nennt Gesichter, Gruppen, größte
// Gruppe und Rauschen; Rauschen wird nicht in eine Gruppe gedrückt.
#[test]
fn summary_counts_noise_separately() {
    let model = model();
    let store = FakeStore::with_clusters(vec![
        vec![vec![1.0, 0.0], vec![1.0, 0.04], vec![1.0, 0.08]],
        // Ein einzelner Punkt weit weg.
        vec![vec![0.0, 0.0, 1.0]],
    ]);
    let summary = ClusterService::new(
        &store,
        &model,
        Method::Dbscan,
        0.10,
        ClusterSettings::default(),
    )
    .run()
    .expect("Lauf");

    assert_eq!(summary.faces, 4);
    assert_eq!(summary.groups, 1);
    assert_eq!(summary.largest, 3);
    assert_eq!(summary.noise, 1);
}

// face-clustering AC-8: Ohne Vektoren meldet der Lauf Nullen und speichert
// nichts — kein Fehler, keine leere Gruppe.
#[test]
fn empty_store_yields_empty_summary() {
    let model = model();
    let store = FakeStore::default();
    let summary = ClusterService::new(
        &store,
        &model,
        Method::Dbscan,
        0.10,
        ClusterSettings::default(),
    )
    .run()
    .expect("Lauf");

    assert_eq!(summary.faces, 0);
    assert_eq!(summary.groups, 0);
    assert_eq!(summary.noise, 0);
    assert_eq!(summary.requested, Method::Dbscan);
    assert!(store.stored.lock().expect("Sperre").is_empty());
}

// face-clustering AC-6: Ein unbrauchbarer Schwellwert wird gemeldet, statt
// stillschweigend alles in eine Gruppe zu legen.
#[test]
fn invalid_threshold_is_reported() {
    let model = model();
    let store = two_groups();
    let error = ClusterService::new(
        &store,
        &model,
        Method::Dbscan,
        0.0,
        ClusterSettings::default(),
    )
    .run()
    .expect_err("Radius null");

    assert!(error.to_string().contains("Radius"), "{error}");
}

// face-clustering AC-6: Das gewählte Verfahren wird gespeichert, und HDBSCAN
// läuft ohne Schwellwert — es leitet die Dichte aus den Daten ab.
#[test]
fn hdbscan_runs_without_threshold() {
    let model = model();
    // Ungleichmäßige Abstände innerhalb der Gruppen, damit die Hierarchie
    // Stufen hat; gleichmäßige Abstände sind für HDBSCAN ein Sonderfall.
    let steps = [0.0_f32, 0.02, 0.05, 0.09, 0.14, 0.20];
    let mut clusters = Vec::new();
    for center in [0.0_f32, std::f32::consts::PI] {
        let group: Vec<Vec<f32>> = steps
            .iter()
            .map(|step| {
                let angle = center + step;
                vec![angle.cos(), angle.sin()]
            })
            .collect();
        clusters.push(group);
    }
    let store = FakeStore::with_clusters(clusters);

    let summary = ClusterService::new(
        &store,
        &model,
        Method::Hdbscan,
        // Der Schwellwert wird von HDBSCAN nicht benutzt; ein Wert außerhalb
        // des gültigen Bereichs wäre trotzdem ein Konfigurationsfehler.
        0.45,
        ClusterSettings::default(),
    )
    .run()
    .expect("Lauf");

    assert_eq!(summary.faces, 12);
    assert_eq!(summary.groups, 2, "HDBSCAN muss beide Gruppen finden");
    assert_eq!(summary.noise, 0);
    assert_eq!(
        store.stored.lock().expect("Sperre")[0].0,
        "hdbscan",
        "das Verfahren wird mitgespeichert"
    );
}

// clustering-fallback AC-1: Unterhalb der Mindestzahl läuft DBSCAN, obwohl
// HDBSCAN angefordert war — und genau das steht in der Zusammenfassung.
#[test]
fn fallback_switches_to_dbscan_on_small_bestand() {
    let model = model();
    let store = two_groups();
    let summary = ClusterService::new(
        &store,
        &model,
        Method::Hdbscan,
        0.10,
        ClusterSettings::default(),
    )
    .with_hdbscan_min_faces(200)
    .run()
    .expect("Lauf");

    assert_eq!(summary.requested, Method::Hdbscan);
    assert_eq!(summary.method, Method::Dbscan);
    assert!(summary.fell_back());
    assert_eq!(summary.groups, 2, "DBSCAN findet die beiden Gruppen");
    assert_eq!(
        store.stored.lock().expect("Sperre")[0].0,
        "dbscan",
        "gespeichert wird das ausgeführte Verfahren"
    );
}

// clustering-fallback AC-1: Ab der Mindestzahl bleibt es bei HDBSCAN.
#[test]
fn hdbscan_runs_above_the_minimum() {
    let model = model();
    // Ungleichmäßige Abstände, damit die Hierarchie Stufen hat.
    let steps = [0.0_f32, 0.02, 0.05, 0.09, 0.14, 0.20];
    let mut clusters = Vec::new();
    for center in [0.0_f32, std::f32::consts::PI] {
        clusters.push(
            steps
                .iter()
                .map(|step| {
                    let angle = center + step;
                    vec![angle.cos(), angle.sin()]
                })
                .collect::<Vec<Vec<f32>>>(),
        );
    }
    let store = FakeStore::with_clusters(clusters);

    let summary = ClusterService::new(
        &store,
        &model,
        Method::Hdbscan,
        0.45,
        ClusterSettings::default(),
    )
    .with_hdbscan_min_faces(12)
    .run()
    .expect("Lauf");

    assert_eq!(summary.faces, 12);
    assert_eq!(summary.requested, Method::Hdbscan);
    assert_eq!(summary.method, Method::Hdbscan);
    assert!(!summary.fell_back());
    assert_eq!(store.stored.lock().expect("Sperre")[0].0, "hdbscan");
}

// clustering-fallback AC-2: Mit Mindestzahl 0 läuft HDBSCAN auch bei zwei
// Gesichtern — der Rückfall ist dann bewusst abgeschaltet.
#[test]
fn zero_minimum_keeps_hdbscan() {
    let model = model();
    let store = two_groups();
    let summary = ClusterService::new(
        &store,
        &model,
        Method::Hdbscan,
        0.45,
        ClusterSettings::default(),
    )
    .with_hdbscan_min_faces(0)
    .run()
    .expect("Lauf");

    assert_eq!(summary.method, Method::Hdbscan);
    assert!(!summary.fell_back());
}

// clustering-fallback AC-4: Ein angefordertes DBSCAN wird nicht umgeleitet,
// auch nicht bei einem Gesicht.
#[test]
fn requested_dbscan_is_untouched() {
    let model = model();
    let store = FakeStore::with_clusters(vec![vec![vec![1.0, 0.0]]]);
    let summary = ClusterService::new(
        &store,
        &model,
        Method::Dbscan,
        0.10,
        ClusterSettings::default(),
    )
    .with_hdbscan_min_faces(200)
    .run()
    .expect("Lauf");

    assert_eq!(summary.requested, Method::Dbscan);
    assert_eq!(summary.method, Method::Dbscan);
    assert!(!summary.fell_back());
}

// clustering-fallback AC-3: Der Rückfall hinterlässt eine Spur im Log — mit
// angefordertem und ausgeführtem Verfahren und der Zahl der Gesichter.
// notes-path-fix AC-2: Derselbe Test deckt den Flake ab: Er war etwa jeden
// fünften Lauf rot, weil je Aufruf ein Subscriber gesetzt und entfernt wurde.
#[test]
fn fallback_is_logged() {
    let model = model();
    let store = two_groups();

    let messages = capture_logs(|| {
        ClusterService::new(
            &store,
            &model,
            Method::Hdbscan,
            0.10,
            ClusterSettings::default(),
        )
        .with_hdbscan_min_faces(200)
        .run()
        .expect("Lauf");
    });

    assert!(
        messages.iter().any(|line| line.contains("hdbscan")
            && line.contains("dbscan")
            && line.contains("zurück")),
        "Rückfall nicht protokolliert: {messages:?}"
    );
}

/// Puffer für die Log-Ausgabe der Anwendungsschicht.
///
/// **Einmal global gesetzt, nicht je Test.** Die naheliegende Fassung rief
/// `with_default` je Aufruf auf; der Test `fallback_is_logged` wurde damit etwa
/// jeden fünften Lauf rot, weil tracing beim Setzen und Entfernen eines
/// Subscribers den Interest-Cache aller Callsites neu berechnet — und ein Ereignis,
/// das genau in dieses Fenster fällt, verloren geht. Ein globaler Subscriber,
/// einmal installiert, hat dieses Fenster nicht.
///
/// Der Preis: Ereignisse anderer Tests landen ebenfalls im Puffer. Die
/// Behauptungen fragen nach *einer* passenden Zeile, nicht nach allen, und die
/// Prüfungen sind eindeutig genug („hdbscan" und „dbscan" und „zurück" in einer
/// Zeile gibt es nur beim Rückfall).
static SINK: std::sync::OnceLock<std::sync::Arc<std::sync::Mutex<Vec<u8>>>> =
    std::sync::OnceLock::new();

/// Serialisiert das Leeren und Lesen des Puffers.
///
/// Ohne diese Sperre könnten zwei Tests einander die Zeilen wegnehmen; mit ihr
/// ist jeder Abschnitt für sich lesbar. Die Ereignisse selbst laufen weiter
/// parallel, nur das Ablesen ist geordnet.
static READING: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Default)]
struct Buffer(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("Sperre").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Buffer {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Liefert den Puffer und setzt beim ersten Aufruf den globalen Subscriber.
fn sink() -> Buffer {
    SINK.get_or_init(|| {
        let buffer = Buffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buffer.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .finish();
        // Im Testbinary setzt niemand sonst einen globalen Subscriber; schlägt
        // es dennoch fehl, bleibt der Puffer leer, und der Test sagt das.
        let _ = tracing::subscriber::set_global_default(subscriber);
        buffer.0
    });
    Buffer(SINK.get().expect("Puffer gesetzt").clone())
}

/// Fängt die Log-Ausgabe der Anwendungsschicht auf.
fn capture_logs(body: impl FnOnce()) -> Vec<String> {
    let _guard = READING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let buffer = sink();
    buffer.0.lock().expect("Sperre").clear();

    body();

    String::from_utf8_lossy(&buffer.0.lock().expect("Sperre").clone())
        .lines()
        .map(str::to_owned)
        .collect()
}
/// Ein Verfahren, das eine feste Antwort gibt und mitzählt, ob es gefragt wurde.
struct FixedClusterer {
    answers: Vec<(FaceId, Option<u32>)>,
    name: String,
    called: std::sync::atomic::AtomicUsize,
}

impl FixedClusterer {
    fn new(answers: Vec<(FaceId, Option<u32>)>) -> Self {
        Self {
            answers,
            name: "fest".to_owned(),
            called: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.called.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl photopersons_domain::Clusterer for FixedClusterer {
    fn method_name(&self) -> &str {
        self.name.as_str()
    }

    fn cluster(
        &self,
        request: photopersons_domain::ClusteringRequest<'_>,
    ) -> Result<photopersons_domain::Labels, photopersons_domain::ClusteringError> {
        self.called
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let faces: Vec<FaceId> = request.points.iter().map(|(face, _)| *face).collect();
        photopersons_domain::Labels::from_answers(&faces, &self.answers)
    }
}

/// Ein Verfahren, das nicht liefert.
struct FailingClusterer {
    name: String,
}

impl photopersons_domain::Clusterer for FailingClusterer {
    fn method_name(&self) -> &str {
        self.name.as_str()
    }

    fn cluster(
        &self,
        _request: photopersons_domain::ClusteringRequest<'_>,
    ) -> Result<photopersons_domain::Labels, photopersons_domain::ClusteringError> {
        Err(photopersons_domain::ClusteringError::Failed(
            "das verfahren ist abgebrochen".to_owned(),
        ))
    }
}

// clustering-plugin AC-2: Ist ein Verfahren gesetzt, rechnet es — und sein Name
// steht mit den Gruppen im Bestand, nicht der des eingebauten Wegs.
#[test]
fn plugin_answers_are_used_and_named() {
    let model = model();
    let store = two_groups();
    let answers = (1..=6).map(|face| (FaceId::new(face), Some(0))).collect();
    let clusterer = FixedClusterer::new(answers);

    let summary = ClusterService::new(
        &store,
        &model,
        Method::Dbscan,
        0.10,
        ClusterSettings::default(),
    )
    .with_clusterer(&clusterer)
    .run()
    .expect("Lauf");

    assert_eq!(clusterer.calls(), 1, "genau ein Aufruf je Lauf");
    assert_eq!(summary.faces, 6);
    assert_eq!(summary.groups, 1, "die Antwort des Verfahrens gilt");
    assert_eq!(summary.largest, 6);

    let stored = store.stored.lock().expect("Sperre");
    assert_eq!(
        stored[0].0, "fest",
        "der Name des Verfahrens wird gespeichert"
    );
}

// clustering-plugin AC-3: Scheitert das Verfahren, wird nichts gespeichert —
// ein halber Lauf wäre schlimmer als keiner, weil die alten Gruppen weg wären.
#[test]
fn failed_clusterer_persists_nothing() {
    let model = model();
    let store = two_groups();

    let error = ClusterService::new(
        &store,
        &model,
        Method::Dbscan,
        0.10,
        ClusterSettings::default(),
    )
    .with_clusterer(&FailingClusterer {
        name: "kaputt".to_owned(),
    })
    .run()
    .expect_err("das verfahren scheitert");

    assert!(error.to_string().contains("abgebrochen"), "{error}");
    assert!(
        store.stored.lock().expect("Sperre").is_empty(),
        "es wurde trotzdem gespeichert"
    );
}

// clustering-plugin AC-5: Ohne gesetztes Verfahren läuft der eingebaute Weg
// unverändert — dieselben Gruppen und derselbe Name wie vor diesem Feature.
#[test]
fn without_plugin_the_builtin_runs() {
    let model = model();
    let store = two_groups();

    let summary = ClusterService::new(
        &store,
        &model,
        Method::Dbscan,
        0.10,
        ClusterSettings::default(),
    )
    .run()
    .expect("Lauf");

    assert_eq!(summary.groups, 2, "zwei Gruppen wie bisher");
    assert_eq!(summary.faces, 6);
    assert!(!summary.fell_back(), "kein Rückfall ohne Grund");

    let stored = store.stored.lock().expect("Sperre");
    assert_eq!(stored[0].0, "dbscan");
    assert_eq!(stored[0].1.len(), 2);
}

/// Testdoppel für `PersonStore`, das eine verwaiste Person mit bekanntem Namen
/// meldet — prüft den Datenschutz der Warnmeldung.
struct OrphanPersonStore {
    orphans: Vec<photopersons_domain::StoredPerson>,
}

impl photopersons_domain::PersonStore for OrphanPersonStore {
    fn person_by_name(
        &self,
        _name: &photopersons_domain::PersonName,
    ) -> Result<Option<photopersons_domain::PersonId>, StorageError> {
        Ok(None)
    }

    fn create_person(
        &self,
        _name: &photopersons_domain::PersonName,
    ) -> Result<photopersons_domain::PersonId, StorageError> {
        Ok(photopersons_domain::PersonId::new(1))
    }

    fn rename_person(
        &self,
        _person: photopersons_domain::PersonId,
        _name: &photopersons_domain::PersonName,
    ) -> Result<(), StorageError> {
        Ok(())
    }

    fn cluster_faces(&self, _cluster: ClusterId) -> Result<Vec<FaceId>, StorageError> {
        Ok(Vec::new())
    }

    fn has_cluster(&self, _cluster: ClusterId) -> Result<bool, StorageError> {
        Ok(false)
    }

    fn assign_cluster(
        &self,
        _cluster: ClusterId,
        _person: photopersons_domain::PersonId,
    ) -> Result<usize, StorageError> {
        Ok(0)
    }

    fn add_faces(
        &self,
        _person: photopersons_domain::PersonId,
        _faces: &[FaceId],
    ) -> Result<usize, StorageError> {
        Ok(0)
    }

    fn merge_persons(
        &self,
        _target: photopersons_domain::PersonId,
        _source: photopersons_domain::PersonId,
    ) -> Result<usize, StorageError> {
        Ok(0)
    }

    fn persons(&self) -> Result<Vec<photopersons_domain::StoredPerson>, StorageError> {
        Ok(self.orphans.clone())
    }

    fn persons_without_cluster(
        &self,
        _model: &ModelName,
    ) -> Result<Vec<photopersons_domain::StoredPerson>, StorageError> {
        Ok(self.orphans.clone())
    }
}

// cli-security-hardening AC-2: Warnungen über verwaiste Personen nennen nur
// Kennung und Gesichtszahl, nie den Personennamen.
#[test]
fn orphan_warning_omits_person_name() {
    let model = model();
    let store = two_groups();
    let secret_name = "GeheimerTestPersonenname42";
    let persons = OrphanPersonStore {
        orphans: vec![photopersons_domain::StoredPerson {
            id: photopersons_domain::PersonId::new(77),
            name: photopersons_domain::PersonName::parse(secret_name).expect("Name"),
            faces: vec![FaceId::new(1), FaceId::new(2)],
            photos: 1,
        }],
    };

    let messages = capture_logs(|| {
        let summary = ClusterService::new(
            &store,
            &model,
            Method::Dbscan,
            0.10,
            ClusterSettings::default(),
        )
        .with_persons(&persons)
        .run()
        .expect("Lauf");
        assert_eq!(summary.orphaned, 1);
    });

    let orphan_lines: Vec<&String> = messages
        .iter()
        .filter(|line| line.contains("person hat keine gruppe mehr"))
        .collect();
    assert!(!orphan_lines.is_empty(), "Warnung fehlt: {messages:?}");
    for line in orphan_lines {
        assert!(line.contains("77"), "Personenkennung fehlt: {line}");
        assert!(
            !line.contains(secret_name),
            "Personenname darf nicht im WARN-Log stehen: {line}"
        );
    }
}
