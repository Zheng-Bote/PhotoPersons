//! Tests des Anwendungsfalls „Personen benennen“.
//!
//! Bestand ist ein Testdoppel. Geprüft wird, was der Dienst entscheidet: ob eine
//! Person entsteht oder wiederverwendet wird, welcher Fehler bei welcher
//! Eingabe kommt, und ob ein Clustering-Lauf verlorene Personen meldet.
//!
//! Die Datenregeln selbst (Eindeutigkeit, Zusammenführen, Zähler) prüft der
//! SQLite-Adapter gegen eine echte Datenbank — dort liegt das SQL, hier die
//! Entscheidung.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use photopersons_application::{ClusterService, PersonError, PersonService};
use photopersons_domain::{
    ClusterId, ClusterSettings, ClusterStore, Embedding, FaceId, Method, ModelName, PersonId,
    PersonName, PersonStore, StorageError, StoredCluster, StoredPerson,
};

/// Bestand im Speicher, so ehrlich wie nötig.
#[derive(Debug, Default)]
struct FakePersonStore {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    persons: BTreeMap<u64, String>,
    faces: BTreeMap<u64, BTreeSet<u64>>,
    clusters: BTreeMap<u64, Vec<u64>>,
    cluster_person: HashMap<u64, u64>,
    next_person: u64,
}

impl FakePersonStore {
    fn name_of(&self, person: PersonId) -> Option<String> {
        let inner = self.inner.lock().expect("Sperre");
        inner.persons.get(&person.get()).cloned()
    }

    fn person_count(&self) -> usize {
        self.inner.lock().expect("Sperre").persons.len()
    }

    fn add_cluster(&self, id: u64, faces: &[u64]) {
        let mut inner = self.inner.lock().expect("Sperre");
        inner.clusters.insert(id, faces.to_vec());
    }
}

impl PersonStore for FakePersonStore {
    fn person_by_name(&self, name: &PersonName) -> Result<Option<PersonId>, StorageError> {
        let inner = self.inner.lock().expect("Sperre");
        Ok(inner
            .persons
            .iter()
            .find(|(_, known)| known.as_str() == name.as_str())
            .map(|(id, _)| PersonId::new(*id)))
    }

    fn create_person(&self, name: &PersonName) -> Result<PersonId, StorageError> {
        let mut inner = self.inner.lock().expect("Sperre");
        if inner
            .persons
            .values()
            .any(|known| known.as_str() == name.as_str())
        {
            return Err(StorageError::Conflict);
        }
        inner.next_person += 1;
        let id = inner.next_person;
        inner.persons.insert(id, name.as_str().to_owned());
        Ok(PersonId::new(id))
    }

    fn rename_person(&self, person: PersonId, name: &PersonName) -> Result<(), StorageError> {
        let mut inner = self.inner.lock().expect("Sperre");
        if !inner.persons.contains_key(&person.get()) {
            return Err(StorageError::NotFound(format!(
                "Die Person {person} gibt es nicht."
            )));
        }
        if inner
            .persons
            .values()
            .any(|known| known.as_str() == name.as_str())
        {
            return Err(StorageError::Conflict);
        }
        inner.persons.insert(person.get(), name.as_str().to_owned());
        Ok(())
    }

    fn cluster_faces(&self, cluster: ClusterId) -> Result<Vec<FaceId>, StorageError> {
        let inner = self.inner.lock().expect("Sperre");
        Ok(inner
            .clusters
            .get(&cluster.get())
            .map(|faces| faces.iter().map(|face| FaceId::new(*face)).collect())
            .unwrap_or_default())
    }

    fn has_cluster(&self, cluster: ClusterId) -> Result<bool, StorageError> {
        let inner = self.inner.lock().expect("Sperre");
        Ok(inner.clusters.contains_key(&cluster.get()))
    }

    fn assign_cluster(&self, cluster: ClusterId, person: PersonId) -> Result<usize, StorageError> {
        let mut inner = self.inner.lock().expect("Sperre");
        let faces = inner
            .clusters
            .get(&cluster.get())
            .cloned()
            .ok_or_else(|| StorageError::Unavailable("unbekannte Gruppe".to_owned()))?;
        inner.cluster_person.insert(cluster.get(), person.get());
        let taken = inner.faces.entry(person.get()).or_default();
        for face in &faces {
            taken.insert(*face);
        }
        Ok(faces.len())
    }

    fn add_faces(&self, person: PersonId, faces: &[FaceId]) -> Result<usize, StorageError> {
        let mut inner = self.inner.lock().expect("Sperre");
        let taken = inner.faces.entry(person.get()).or_default();
        Ok(faces.iter().filter(|face| taken.insert(face.get())).count())
    }

    fn merge_persons(&self, target: PersonId, source: PersonId) -> Result<usize, StorageError> {
        let mut inner = self.inner.lock().expect("Sperre");
        if !inner.persons.contains_key(&target.get()) {
            return Err(StorageError::NotFound(format!(
                "Die Person {target} gibt es nicht."
            )));
        }
        if !inner.persons.contains_key(&source.get()) {
            return Err(StorageError::NotFound(format!(
                "Die Person {source} gibt es nicht."
            )));
        }
        let faces = inner.faces.remove(&source.get()).unwrap_or_default();
        let moved = faces.len();
        inner.faces.entry(target.get()).or_default().extend(faces);
        inner.persons.remove(&source.get());
        Ok(moved)
    }

    fn persons(&self) -> Result<Vec<StoredPerson>, StorageError> {
        let inner = self.inner.lock().expect("Sperre");
        let mut persons: Vec<StoredPerson> = inner
            .persons
            .iter()
            .map(|(id, name)| StoredPerson {
                id: PersonId::new(*id),
                name: PersonName::parse(name).expect("Name"),
                faces: inner
                    .faces
                    .get(id)
                    .map(|faces| faces.iter().map(|face| FaceId::new(*face)).collect())
                    .unwrap_or_default(),
                photos: 0,
            })
            .collect();
        persons.sort_by_key(|person| std::cmp::Reverse(person.faces.len()));
        Ok(persons)
    }

    fn persons_without_cluster(
        &self,
        _model: &ModelName,
    ) -> Result<Vec<StoredPerson>, StorageError> {
        let inner = self.inner.lock().expect("Sperre");
        let clustered: BTreeSet<u64> = inner.clusters.values().flatten().copied().collect();
        let mut persons: Vec<StoredPerson> = inner
            .persons
            .iter()
            .filter(|(id, _)| {
                let own = inner.faces.get(id).cloned().unwrap_or_default();
                !own.is_empty() && own.is_disjoint(&clustered)
            })
            .map(|(id, name)| StoredPerson {
                id: PersonId::new(*id),
                name: PersonName::parse(name).expect("Name"),
                faces: Vec::new(),
                photos: 0,
            })
            .collect();
        persons.sort_by_key(|person| person.id);
        Ok(persons)
    }
}

/// Bestand mit Vektoren für den Clustering-Lauf.
#[derive(Debug, Default)]
struct FakeClusterStore {
    vectors: Vec<(FaceId, Embedding)>,
}

impl ClusterStore for FakeClusterStore {
    fn embeddings_for_clustering(
        &self,
        _model: &ModelName,
    ) -> Result<Vec<(FaceId, Embedding)>, StorageError> {
        Ok(self.vectors.clone())
    }

    fn replace_clusters(
        &self,
        _model: &ModelName,
        _method: &str,
        _clusters: &[Vec<FaceId>],
    ) -> Result<(), StorageError> {
        Ok(())
    }

    fn clusters(&self, _model: &ModelName) -> Result<Vec<StoredCluster>, StorageError> {
        Ok(Vec::new())
    }
}

fn model() -> ModelName {
    ModelName::new("arcface.onnx").expect("Modell")
}

fn vector(values: [f32; 4]) -> Embedding {
    let mut full = vec![0.0_f32; photopersons_domain::EMBEDDING_DIMENSIONS];
    full[..4].copy_from_slice(&values);
    Embedding::normalized(full, model()).expect("Vektor")
}

// person-assignment AC-2: Eine unbekannte Gruppenkennung wird mit der Kennung
// im Text abgelehnt — und hinterlässt keine Person, die auf nichts verweist.
#[test]
fn assign_unknown_cluster_names_the_id() {
    let store = FakePersonStore::default();
    let service = PersonService::new(&store);

    let error = service
        .assign_cluster(ClusterId::new(7), "Anna")
        .expect_err("unbekannte Gruppe");

    assert!(matches!(error, PersonError::UnknownCluster(id) if id == ClusterId::new(7)));
    assert_eq!(
        error.to_string(),
        "Die Gruppe 7 gibt es nicht.",
        "die Kennung steht im Text"
    );
    assert_eq!(store.person_count(), 0, "keine Person angelegt");
}

// person-assignment AC-2: Ein leerer Name wird abgelehnt, bevor der Bestand
// überhaupt berührt wird.
#[test]
fn assign_blank_name_is_rejected() {
    let store = FakePersonStore::default();
    store.add_cluster(1, &[10, 11]);
    let service = PersonService::new(&store);

    let error = service
        .assign_cluster(ClusterId::new(1), "   ")
        .expect_err("leerer Name");
    assert!(matches!(error, PersonError::Domain(_)));
    assert_eq!(store.person_count(), 0);
}

// person-assignment AC-3: Ein bereits vergebener Name hängt die Gruppe an die
// bestehende Person, statt eine zweite mit demselben Namen anzulegen.
#[test]
fn assigning_existing_name_reuses_person() {
    let store = FakePersonStore::default();
    store.add_cluster(1, &[10, 11]);
    store.add_cluster(2, &[12]);
    let service = PersonService::new(&store);

    let first = service
        .assign_cluster(ClusterId::new(1), "Anna")
        .expect("erste Gruppe");
    assert!(first.created);

    let second = service
        .assign_cluster(ClusterId::new(2), "Anna")
        .expect("zweite Gruppe");

    assert!(!second.created, "Person wurde wiederverwendet");
    assert_eq!(second.person, first.person);
    assert_eq!(store.person_count(), 1);
    assert_eq!(second.faces, 1, "Gesichter der zweiten Gruppe");
}

// person-assignment AC-4: Ein Name, der einer anderen Person gehört, wird mit
// beiden Kennungen abgelehnt; der alte Name bleibt gültig.
#[test]
fn rename_to_taken_name_is_rejected_and_old_name_kept() {
    let store = FakePersonStore::default();
    store.add_cluster(1, &[10]);
    store.add_cluster(2, &[11]);
    let service = PersonService::new(&store);

    let anna = service
        .assign_cluster(ClusterId::new(1), "Anna")
        .expect("Anna")
        .person;
    let bernd = service
        .assign_cluster(ClusterId::new(2), "Bernd")
        .expect("Bernd")
        .person;

    let error = service.rename(bernd, "Anna").expect_err("Name vergeben");

    match error {
        PersonError::NameTakenBy { renamed, holder } => {
            assert_eq!(renamed, bernd);
            assert_eq!(holder, anna);
        }
        other => panic!("falscher Fehler: {other}"),
    }
    assert_eq!(
        store.name_of(bernd).as_deref(),
        Some("Bernd"),
        "der alte Name gilt weiter"
    );
}

// person-assignment AC-4: Der fremde Name steht nicht in der Meldung. Wer einen
// Befehl absetzen kann, soll nicht erfahren, welche Personen im Bestand liegen.
#[test]
fn rename_error_does_not_leak_the_other_name() {
    let store = FakePersonStore::default();
    store.add_cluster(1, &[10]);
    store.add_cluster(2, &[11]);
    let service = PersonService::new(&store);

    service
        .assign_cluster(ClusterId::new(1), "Anna")
        .expect("Anna");
    let bernd = service
        .assign_cluster(ClusterId::new(2), "Bernd")
        .expect("Bernd")
        .person;

    let text = service
        .rename(bernd, "Anna")
        .expect_err("Name vergeben")
        .to_string();
    assert!(!text.contains("Anna"), "kein fremder Name: {text}");
    assert!(
        text.contains('1') || text.contains('2'),
        "Kennungen: {text}"
    );
}

// person-assignment AC-5: Quelle und Ziel gleich wird abgelehnt, bevor der
// Bestand angefasst wird.
#[test]
fn merge_with_itself_is_rejected() {
    let store = FakePersonStore::default();
    store.add_cluster(1, &[10]);
    let service = PersonService::new(&store);
    let anna = service
        .assign_cluster(ClusterId::new(1), "Anna")
        .expect("Anna")
        .person;

    let error = service.merge(anna, anna).expect_err("gleiche Person");
    assert!(matches!(error, PersonError::SamePerson(id) if id == anna));
}

// person-assignment AC-7: Ein Clustering-Lauf nennt jede Person, deren Gesichter
// in keiner Gruppe mehr liegen — und löscht weder Person noch Namen.
#[test]
fn cluster_reports_persons_without_groups() {
    let persons = FakePersonStore::default();
    persons.add_cluster(1, &[10, 11]);
    let service = PersonService::new(&persons);
    service
        .assign_cluster(ClusterId::new(1), "Anna")
        .expect("Anna");

    // Nach dem Lauf führt keine Gruppe mehr Annas Gesichter.
    persons
        .inner
        .lock()
        .expect("Sperre")
        .clusters
        .insert(1, vec![99]);

    let store = FakeClusterStore {
        vectors: vec![(FaceId::new(99), vector([1.0, 0.0, 0.0, 0.0]))],
    };
    let summary = ClusterService::new(
        &store,
        &model(),
        Method::Dbscan,
        0.5,
        ClusterSettings::default(),
    )
    .with_persons(&persons)
    .run()
    .expect("Lauf");

    assert_eq!(summary.orphaned, 1, "Anna wird gemeldet");
    assert_eq!(
        persons.name_of(PersonId::new(1)).as_deref(),
        Some("Anna"),
        "der Name bleibt"
    );
}

// person-assignment AC-7: Ohne benannte Personen meldet der Lauf nichts — und
// stürzt nicht ab, wenn kein Personen-Port verdrahtet ist.
#[test]
fn cluster_without_persons_reports_nothing() {
    let store = FakeClusterStore {
        vectors: vec![(FaceId::new(1), vector([1.0, 0.0, 0.0, 0.0]))],
    };
    let summary = ClusterService::new(
        &store,
        &model(),
        Method::Dbscan,
        0.5,
        ClusterSettings::default(),
    )
    .run()
    .expect("Lauf");

    assert_eq!(summary.orphaned, 0);
}

// cli-pipeline-correctness AC-7: Umbenennen und Zusammenführen unbekannter
// Personen liefern `PersonError::UnknownPerson` statt `StorageError::Unavailable`.
#[test]
fn rename_and_merge_unknown_person_return_unknown_person() {
    let store = FakePersonStore::default();
    store.add_cluster(1, &[10]);
    let service = PersonService::new(&store);
    let anna = service
        .assign_cluster(ClusterId::new(1), "Anna")
        .expect("Anna")
        .person;

    let rename_err = service
        .rename(PersonId::new(999), "Neu")
        .expect_err("unbekannte Person");
    assert!(
        matches!(rename_err, PersonError::UnknownPerson(id) if id == PersonId::new(999)),
        "{rename_err:?}"
    );

    let merge_err = service
        .merge(anna, PersonId::new(888))
        .expect_err("unbekannte Quelle");
    assert!(
        matches!(merge_err, PersonError::UnknownPerson(id) if id == PersonId::new(888)),
        "{merge_err:?}"
    );
}
