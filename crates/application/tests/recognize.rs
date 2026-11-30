//! Tests des Anwendungsfalls „zuordnen“.
//!
//! Bestand ist ein Testdoppel. Geprüft wird, was der Dienst aus den
//! Entscheidungen macht: was geschrieben wird, was gezählt wird und was
//! unangetastet bleibt.

use std::sync::Mutex;

use photopersons_application::RecognizeService;
use photopersons_domain::{
    Embedding, FaceId, ModelName, PersonId, RecognitionSettings, RecognitionStore, Reference,
    ReferenceScope, StorageError, UnassignedFaces,
};

const DIMENSIONS: usize = photopersons_domain::EMBEDDING_DIMENSIONS;

fn model() -> ModelName {
    ModelName::new("arcface.onnx").expect("Modell")
}

/// Vektor im Winkel `angle` (Radiant) zur Achse `e0`, in der Ebene `e0`/`e1`.
fn at(angle: f32) -> Embedding {
    let mut values = vec![0.0_f32; DIMENSIONS];
    values[0] = angle.cos();
    values[1] = angle.sin();
    Embedding::normalized(values, model()).expect("Vektor")
}

/// Der Winkel, dessen Kosinusabstand zur Achse `distance` beträgt.
///
/// Der Abstand ist `1 − cos φ`, also nicht linear im Winkel. Ohne diese
/// Umkehrung wäre „0,4" in Wahrheit 0,079 — und ein Test, der Abstände
/// hinschreibt, die nicht stimmen, prüft nichts.
fn angle_for(distance: f32) -> f32 {
    (1.0 - distance).clamp(-1.0, 1.0).acos()
}

/// Der Winkel, der von `base` den Kosinusabstand `distance` hat.
fn away(base: f32, distance: f32) -> f32 {
    base - angle_for(distance)
}

/// Ein Prüfling im Winkel 0,8 rad; die Referenzen liegen relativ zu ihm.
const PROBE: f32 = 0.8;

#[derive(Debug, Default)]
struct FakeRecognitionStore {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    unassigned: Vec<(FaceId, Embedding)>,
    without_embedding: u64,
    /// Gesichter, die ausdrücklich zugeordnet wurden.
    references: Vec<Reference>,
    /// Gesichter, die durch Erkennung zugeordnet wurden.
    recognized: Vec<Reference>,
    /// Geschriebene Zuordnungen: (Gesicht, Person, Referenz, Abstand).
    written: Vec<(FaceId, PersonId, FaceId, f32)>,
}

impl RecognitionStore for FakeRecognitionStore {
    fn unassigned_faces(&self, _model: &ModelName) -> Result<UnassignedFaces, StorageError> {
        let inner = self.inner.lock().expect("Sperre");
        Ok(UnassignedFaces {
            with_embedding: inner.unassigned.clone(),
            without_embedding: inner.without_embedding,
        })
    }

    fn person_references(
        &self,
        _model: &ModelName,
        scope: ReferenceScope,
    ) -> Result<Vec<Reference>, StorageError> {
        let inner = self.inner.lock().expect("Sperre");
        let mut references = inner.references.clone();
        if scope == ReferenceScope::All {
            references.extend(inner.recognized.clone());
        }
        Ok(references)
    }

    fn record_recognition(
        &self,
        face: FaceId,
        person: PersonId,
        reference: FaceId,
        distance: f32,
    ) -> Result<bool, StorageError> {
        let mut inner = self.inner.lock().expect("Sperre");
        // Wie der Adapter: schon vergeben heißt nicht überschreiben.
        if inner.written.iter().any(|(known, ..)| *known == face) {
            return Ok(false);
        }
        inner.written.push((face, person, reference, distance));
        Ok(true)
    }
}

fn reference(person: u64, face: u64, embedding: Embedding) -> Reference {
    Reference {
        person: PersonId::new(person),
        face: FaceId::new(face),
        embedding,
    }
}

// face-recognition AC-2: Ein Gesicht innerhalb der Schwelle wird zugeordnet,
// und der Bestand bekommt Abstand und Referenzgesicht.
#[test]
fn assigns_inside_threshold_and_records_reason() {
    let store = FakeRecognitionStore::default();
    {
        let mut inner = store.inner.lock().expect("Sperre");
        inner.references = vec![reference(1, 10, at(away(PROBE, 0.40)))];
        inner.unassigned = vec![(FaceId::new(5), at(PROBE))];
    }

    let summary = RecognizeService::new(&store, &model(), RecognitionSettings::default())
        .run()
        .expect("Lauf");

    assert_eq!(summary.assigned, 1);
    assert_eq!(summary.examined, 1);
    assert!(summary.is_consistent());

    let inner = store.inner.lock().expect("Sperre");
    assert_eq!(inner.written.len(), 1);
    let (face, person, reference, distance) = inner.written[0];
    assert_eq!(face, FaceId::new(5));
    assert_eq!(person, PersonId::new(1));
    assert_eq!(reference, FaceId::new(10));
    assert!((distance - 0.4).abs() < 0.01, "Abstand {distance}");
}

// face-recognition AC-3: Über der Schwelle wird nichts geschrieben, und es
// entsteht keine Person.
#[test]
fn unknown_face_stays_unassigned() {
    let store = FakeRecognitionStore::default();
    {
        let mut inner = store.inner.lock().expect("Sperre");
        // Die Referenz sitzt bei 0,40; das Gesicht 0,9 davon entfernt. Der
        // Abstand wird relativ zur Referenz gebaut, nicht zur Achse: Der
        // Kosinusabstand ist nicht additiv.
        let anchor = away(PROBE, 0.40);
        inner.references = vec![reference(1, 10, at(anchor))];
        inner.unassigned = vec![(FaceId::new(5), at(away(anchor, 0.9)))];
    }

    let summary = RecognizeService::new(&store, &model(), RecognitionSettings::default())
        .run()
        .expect("Lauf");

    assert_eq!(summary.unknown, 1);
    assert_eq!(summary.assigned, 0);
    assert_eq!(
        store.inner.lock().expect("Sperre").written.len(),
        0,
        "nichts geschrieben"
    );
}

// face-recognition AC-4: Ein mehrdeutiges Gesicht wird gezählt, nicht
// zugeordnet.
#[test]
fn ambiguous_face_is_reported_not_assigned() {
    let store = FakeRecognitionStore::default();
    {
        let mut inner = store.inner.lock().expect("Sperre");
        inner.references = vec![
            reference(1, 10, at(away(PROBE, 0.40))),
            reference(2, 20, at(away(PROBE, 0.401))),
        ];
        inner.unassigned = vec![(FaceId::new(5), at(PROBE))];
    }

    let summary = RecognizeService::new(&store, &model(), RecognitionSettings::default())
        .run()
        .expect("Lauf");

    assert_eq!(summary.ambiguous, 1);
    assert_eq!(summary.assigned, 0);
    assert_eq!(
        store.inner.lock().expect("Sperre").written.len(),
        0,
        "nichts geschrieben"
    );
}

// face-recognition AC-7: Ein Gesicht ohne Vektor wird als übersprungen gezählt
// und nicht als unbekannt gemeldet.
#[test]
fn face_without_embedding_is_skipped() {
    let store = FakeRecognitionStore::default();
    {
        let mut inner = store.inner.lock().expect("Sperre");
        inner.references = vec![reference(1, 10, at(away(PROBE, 0.40)))];
        inner.without_embedding = 3;
    }

    let summary = RecognizeService::new(&store, &model(), RecognitionSettings::default())
        .run()
        .expect("Lauf");

    assert_eq!(summary.skipped, 3);
    assert_eq!(summary.unknown, 0, "nicht als unbekannt gezählt");
    assert_eq!(summary.examined, 0);
}

// face-recognition AC-8: Die drei Entscheidungen summieren sich auf die Zahl
// der betrachteten Gesichter; übersprungene stehen daneben.
#[test]
fn counts_add_up() {
    let store = FakeRecognitionStore::default();
    {
        let mut inner = store.inner.lock().expect("Sperre");
        // Zwei Personen fast gleich nah am Prüfling, eine dritte weit weg an
        // einem eigenen Prüfling.
        inner.references = vec![
            reference(1, 10, at(away(PROBE, 0.40))),
            reference(2, 20, at(away(PROBE, 0.401))),
            reference(3, 30, at(PROBE + 2.0)),
        ];
        inner.unassigned = vec![
            (FaceId::new(1), at(PROBE)),       // mehrdeutig
            (FaceId::new(2), at(PROBE + 2.0)), // zugeordnet an Person 3
            (FaceId::new(3), at(PROBE + 1.0)), // unbekannt
        ];
        inner.without_embedding = 2;
    }

    let summary = RecognizeService::new(&store, &model(), RecognitionSettings::default())
        .run()
        .expect("Lauf");

    assert_eq!(summary.examined, 3);
    assert_eq!(summary.assigned + summary.ambiguous + summary.unknown, 3);
    assert_eq!(summary.skipped, 2);
    assert!(summary.is_consistent());
}

// face-recognition AC-6: Ohne Referenzen bleibt alles unbekannt — und der Lauf
// stürzt nicht ab.
#[test]
fn without_references_everything_is_unknown() {
    let store = FakeRecognitionStore::default();
    {
        let mut inner = store.inner.lock().expect("Sperre");
        inner.unassigned = vec![
            (FaceId::new(1), at(PROBE)),
            (FaceId::new(2), at(away(PROBE, 0.4))),
        ];
    }

    let summary = RecognizeService::new(&store, &model(), RecognitionSettings::default())
        .run()
        .expect("Lauf");

    assert_eq!(summary.unknown, 2);
    assert_eq!(summary.assigned, 0);
    assert_eq!(
        store.inner.lock().expect("Sperre").written.len(),
        0,
        "nichts geschrieben"
    );
}

// face-recognition AC-1: Die Schwelle aus der Konfiguration wirkt — derselbe
// Bestand ergibt bei 0,3 eine andere Entscheidung als bei 0,68.
#[test]
fn threshold_from_settings_changes_the_outcome() {
    let store = FakeRecognitionStore::default();
    {
        let mut inner = store.inner.lock().expect("Sperre");
        // Eine Referenz, das Gesicht 0,5 davon entfernt.
        let anchor = away(PROBE, 0.40);
        inner.references = vec![reference(1, 10, at(anchor))];
        inner.unassigned = vec![(FaceId::new(5), at(away(anchor, 0.5)))];
    }

    let strict = RecognizeService::new(
        &store,
        &model(),
        RecognitionSettings {
            threshold: 0.3,
            ambiguity_margin: 0.02,
        },
    )
    .run()
    .expect("Lauf");
    assert_eq!(strict.unknown, 1);

    let loose = RecognizeService::new(
        &store,
        &model(),
        RecognitionSettings {
            threshold: 0.68,
            ambiguity_margin: 0.02,
        },
    )
    .run()
    .expect("Lauf");
    assert_eq!(loose.assigned, 1);
}

// face-recognition AC-9: Erkannte Gesichter sind in der Vorgabe keine Referenz.
// Sonst zöge eine Zuordnung weitere nach sich — gemessen im Betrieb: Ein
// Gesicht, das im ersten Lauf unbekannt war, wurde im zweiten zugeordnet, weil
// das Ergebnis des ersten Laufs zur Referenz geworden war.
#[test]
fn recognized_faces_are_not_references_by_default() {
    let store = FakeRecognitionStore::default();
    {
        let mut inner = store.inner.lock().expect("Sperre");
        // Von Hand zugeordnet: weit weg.
        inner.references = vec![reference(1, 10, at(away(PROBE, 0.9)))];
        // Durch Erkennung zugeordnet: sehr nah.
        inner.recognized = vec![reference(2, 20, at(away(PROBE, 0.1)))];
        inner.unassigned = vec![(FaceId::new(5), at(PROBE))];
    }

    let strict = RecognizeService::new(&store, &model(), RecognitionSettings::default())
        .run()
        .expect("Lauf");
    assert_eq!(strict.unknown, 1, "die erkannte Referenz zählt nicht");
    assert_eq!(strict.assigned, 0);

    let loose = RecognizeService::new(&store, &model(), RecognitionSettings::default())
        .with_scope(ReferenceScope::All)
        .run()
        .expect("Lauf");
    assert_eq!(loose.assigned, 1, "mit 'all' zählt sie");
    let inner = store.inner.lock().expect("Sperre");
    assert_eq!(inner.written[0].1, PersonId::new(2));
}

/// Bestand mit einer Referenz und einem passenden Prüfling.
fn store_with_one_match() -> FakeRecognitionStore {
    let store = FakeRecognitionStore::default();
    {
        let mut inner = store.inner.lock().expect("Sperre");
        inner.references = vec![reference(1, 10, at(away(PROBE, 0.40)))];
        inner.unassigned = vec![(FaceId::new(5), at(PROBE))];
    }
    store
}

// recognize-dry-run AC-1: Der Probelauf zählt dieselben Entscheidungen wie ein
// echter Lauf und schreibt keine Zuordnung.
#[test]
fn dry_run_counts_like_a_real_run_without_writing() {
    let dry_store = store_with_one_match();
    let real_store = store_with_one_match();
    let model = model();

    let dry = RecognizeService::new(&dry_store, &model, RecognitionSettings::default())
        .dry_run()
        .run()
        .expect("Probelauf");
    let real = RecognizeService::new(&real_store, &model, RecognitionSettings::default())
        .run()
        .expect("echter Lauf");

    assert_eq!(dry.examined, real.examined, "betrachtet");
    assert_eq!(dry.assigned, real.assigned, "zugeordnet");
    assert_eq!(dry.ambiguous, real.ambiguous, "mehrdeutig");
    assert_eq!(dry.unknown, real.unknown, "unbekannt");
    assert_eq!(dry.skipped, real.skipped, "übersprungen");
    assert!(dry.is_consistent());

    assert_eq!(
        dry_store.inner.lock().expect("Sperre").written.len(),
        0,
        "der Probelauf hat geschrieben"
    );
    assert_eq!(
        real_store.inner.lock().expect("Sperre").written.len(),
        1,
        "der echte Lauf hat nicht geschrieben"
    );
}

// recognize-dry-run AC-2: Die Zusammenfassung kennzeichnet den Probelauf — auch
// wenn nichts zuzuordnen war. Ein leerer Bestand ist der Fall, in dem sich
// Probelauf und echter Lauf am leichtesten verwechseln lassen.
#[test]
fn dry_run_is_marked_in_the_summary() {
    let store = FakeRecognitionStore::default();
    let model = model();

    let dry = RecognizeService::new(&store, &model, RecognitionSettings::default())
        .dry_run()
        .run()
        .expect("Probelauf");
    let real = RecognizeService::new(&store, &model, RecognitionSettings::default())
        .run()
        .expect("echter Lauf");

    assert!(dry.dry_run, "Probelauf nicht gekennzeichnet");
    assert!(!real.dry_run, "echter Lauf als Probelauf gekennzeichnet");
    assert_eq!(dry.examined, 0);
    assert_eq!(real.examined, 0);
}

// recognize-dry-run AC-3: Nach einem Probelauf findet ein echter Lauf dieselben
// offenen Gesichter vor und ordnet sie zu — der Probelauf hat den Bestand nicht
// verändert.
#[test]
fn real_run_after_dry_run_still_assigns() {
    let store = store_with_one_match();
    let model = model();

    let dry = RecognizeService::new(&store, &model, RecognitionSettings::default())
        .dry_run()
        .run()
        .expect("Probelauf");
    assert_eq!(dry.assigned, 1);
    assert_eq!(store.inner.lock().expect("Sperre").written.len(), 0);

    let real = RecognizeService::new(&store, &model, RecognitionSettings::default())
        .run()
        .expect("echter Lauf");

    assert_eq!(
        real.assigned, 1,
        "der echte Lauf ordnet nach dem Probelauf zu"
    );
    assert_eq!(store.inner.lock().expect("Sperre").written.len(), 1);
}
