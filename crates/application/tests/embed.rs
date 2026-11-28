//! Tests des Anwendungsfalls „Embeddings berechnen“.
//!
//! Bestand und Embedder sind Testdoppel: Der Test prüft, wie der Dienst
//! entscheidet — welche Gesichter in den Vorrat kommen, wie oft ein Foto
//! gelesen wird und was die Zusammenfassung zählt.

use std::sync::Mutex;

use photopersons_adapter_persistence::InMemoryPhotoRepository;
use photopersons_application::EmbedService;
use photopersons_domain::{
    DetectedFace, Embedding, EmbeddingStore, FaceBox, FaceEmbedder, FaceId, FaceStore, ImageRef,
    Landmark, Landmarks, ModelName, PhotoId, PhotoRepository, ScanError, Sha256Digest, StoredFile,
    VisionError,
};

/// Merkt sich, welche Pfade gelesen wurden, und liefert ein festes Bild.
#[derive(Debug, Default)]
struct CountingLoader {
    reads: Mutex<Vec<String>>,
}

impl photopersons_domain::ImageLoader for CountingLoader {
    fn load(&self, path: &str) -> Result<Vec<u8>, ScanError> {
        self.reads.lock().expect("Sperre").push(path.to_owned());
        Ok(vec![0_u8; 16])
    }
}

/// Liefert einen festen Vektor und zählt die Aufrufe.
#[derive(Debug)]
struct StubEmbedder {
    model: ModelName,
    calls: Mutex<usize>,
}

impl StubEmbedder {
    fn new() -> Self {
        Self {
            model: ModelName::new("arcface-stub.onnx").expect("Modellname"),
            calls: Mutex::new(0),
        }
    }
}

impl FaceEmbedder for StubEmbedder {
    fn embed(&self, _image: ImageRef<'_>, _face: &DetectedFace) -> Result<Embedding, VisionError> {
        *self.calls.lock().expect("Sperre") += 1;
        let mut values = vec![0.0_f32; photopersons_domain::EMBEDDING_DIMENSIONS];
        values[0] = 1.0;
        Embedding::normalized(values, self.model.clone())
            .map_err(|error| VisionError::Inference(error.to_string()))
    }

    fn model_name(&self) -> &ModelName {
        &self.model
    }
}

fn digest(byte: u8) -> Sha256Digest {
    Sha256Digest::from_hex(&format!("{byte:02x}").repeat(32)).expect("Prüfsumme")
}

fn landmarks() -> Landmarks {
    Landmarks::new([
        Landmark::new(10.0, 10.0),
        Landmark::new(20.0, 10.0),
        Landmark::new(15.0, 16.0),
        Landmark::new(11.0, 22.0),
        Landmark::new(19.0, 22.0),
    ])
}

/// Legt ein Foto mit `count` Gesichtern an; `with_landmarks` steuert, ob sie
/// ausrichtbar sind.
fn photo_with_faces(
    repository: &InMemoryPhotoRepository,
    seed: u8,
    path: &str,
    count: usize,
    with_landmarks: bool,
) -> PhotoId {
    let photo = repository
        .upsert_photo(&digest(seed), 1024)
        .expect("Bild anlegen");
    repository
        .save_file(&StoredFile::new(path.to_owned(), photo, 1024, 1))
        .expect("Fundstelle");
    let faces: Vec<DetectedFace> = (0..count)
        .map(|index| {
            let face = DetectedFace::new(
                FaceBox::new(5, 5, u32::try_from(index).expect("klein") + 20, 20).expect("Box"),
                0.9,
            );
            if with_landmarks {
                face.with_landmarks(landmarks())
            } else {
                face
            }
        })
        .collect();
    repository
        .save_faces(
            photo,
            &ModelName::new("detector.onnx").expect("Modell"),
            &faces,
        )
        .expect("Gesichter speichern");
    photo
}

// face-embedding AC-6: Ein zweiter Lauf berechnet nichts erneut und legt keine
// Duplikate an.
#[test]
fn second_run_skips_computed_faces() {
    let repository = InMemoryPhotoRepository::new();
    photo_with_faces(&repository, 0x01, "/bilder/eins.jpg", 2, true);

    let embedder = StubEmbedder::new();
    let loader = CountingLoader::default();
    let service = EmbedService::new(&embedder, &repository, &loader);

    let first = service.run().expect("erster Lauf");
    assert_eq!(first.stored, 2);
    assert_eq!(first.skipped, 0);
    assert_eq!(first.failed, 0);

    let second = service.run().expect("zweiter Lauf");
    assert_eq!(second.stored, 0);
    assert_eq!(second.skipped, 2);
    assert_eq!(*embedder.calls.lock().expect("Sperre"), 2);
}

// face-embedding AC-7: Gesichter ohne Landmarken werden gezählt und
// übersprungen; der Lauf bricht nicht ab.
#[test]
fn faces_without_landmarks_are_counted() {
    let repository = InMemoryPhotoRepository::new();
    photo_with_faces(&repository, 0x02, "/bilder/ohne.jpg", 1, false);
    photo_with_faces(&repository, 0x03, "/bilder/mit.jpg", 2, true);

    let embedder = StubEmbedder::new();
    let loader = CountingLoader::default();
    let summary = EmbedService::new(&embedder, &repository, &loader)
        .run()
        .expect("Lauf");

    assert_eq!(summary.stored, 2);
    assert_eq!(summary.no_landmarks, 1);
    assert_eq!(summary.failed, 0);
    assert_eq!(*embedder.calls.lock().expect("Sperre"), 2);
}

// face-embedding AC-8: Die Zusammenfassung zählt erschöpfend — jedes Gesicht
// ist berechnet, übersprungen oder ohne Landmarken.
#[test]
fn summary_covers_all_faces() {
    let repository = InMemoryPhotoRepository::new();
    photo_with_faces(&repository, 0x04, "/bilder/a.jpg", 3, true);
    photo_with_faces(&repository, 0x05, "/bilder/b.jpg", 1, false);

    let embedder = StubEmbedder::new();
    let loader = CountingLoader::default();
    let service = EmbedService::new(&embedder, &repository, &loader);

    let first = service.run().expect("erster Lauf");
    assert_eq!(first.stored, 3);
    assert_eq!(first.no_landmarks, 1);
    assert_eq!(first.stored + first.skipped + first.no_landmarks, 4);

    let second = service.run().expect("zweiter Lauf");
    assert_eq!(second.stored, 0);
    assert_eq!(second.skipped, 3);
    assert_eq!(second.no_landmarks, 1);
}

// face-embedding AC-6: Mehrere Gesichter desselben Fotos kosten einen
// Lesevorgang, nicht einen je Gesicht.
#[test]
fn photo_is_read_once_per_run() {
    let repository = InMemoryPhotoRepository::new();
    photo_with_faces(&repository, 0x06, "/bilder/gruppe.jpg", 4, true);

    let embedder = StubEmbedder::new();
    let loader = CountingLoader::default();
    let summary = EmbedService::new(&embedder, &repository, &loader)
        .run()
        .expect("Lauf");

    assert_eq!(summary.stored, 4);
    let reads = loader.reads.lock().expect("Sperre").clone();
    assert_eq!(reads, vec!["/bilder/gruppe.jpg".to_owned()]);
}

// face-embedding AC-6: Der Vektor ist abrufbar und trägt die Modellkennung —
// die Grundlage dafür, dass Vektoren verschiedener Modelle nicht vermischt
// werden.
#[test]
fn stored_embedding_carries_the_model() {
    let repository = InMemoryPhotoRepository::new();
    let photo = photo_with_faces(&repository, 0x07, "/bilder/eins.jpg", 1, true);

    let embedder = StubEmbedder::new();
    let loader = CountingLoader::default();
    EmbedService::new(&embedder, &repository, &loader)
        .run()
        .expect("Lauf");

    let faces = repository
        .faces_of(photo, &ModelName::new("detector.onnx").expect("Modell"))
        .expect("Gesichter");
    let (face_id, _) = faces.first().expect("ein Gesicht");

    let stored = repository
        .embedding_of(*face_id, embedder.model_name())
        .expect("Abfrage")
        .expect("Vektor vorhanden");
    assert_eq!(stored.model().as_str(), "arcface-stub.onnx");
    assert!((stored.length() - 1.0).abs() < 1e-5);

    // Für ein anderes Modell ist nichts gespeichert.
    let other = ModelName::new("anderes.onnx").expect("Modell");
    assert_eq!(repository.embedding_of(*face_id, &other), Ok(None));

    // Und ein Aufruf mit unbekannter Kennung liefert nichts.
    assert_eq!(
        repository.embedding_of(FaceId::new(999), embedder.model_name()),
        Ok(None)
    );
}

// face-embedding AC-6: Ein neuer Gesichtslauf ersetzt die Gesichter; die alten
// Vektoren dürfen nicht auf gelöschte Kennungen zeigen.
#[test]
fn redetection_drops_stale_embeddings() {
    let repository = InMemoryPhotoRepository::new();
    let photo = photo_with_faces(&repository, 0x08, "/bilder/eins.jpg", 1, true);

    let embedder = StubEmbedder::new();
    let loader = CountingLoader::default();
    EmbedService::new(&embedder, &repository, &loader)
        .run()
        .expect("erster Lauf");

    // Detektion erneut ausführen: Die Gesichter bekommen neue Kennungen.
    let detector = ModelName::new("detector.onnx").expect("Modell");
    repository
        .save_faces(
            photo,
            &detector,
            &[
                DetectedFace::new(FaceBox::new(6, 6, 20, 20).expect("Box"), 0.9)
                    .with_landmarks(landmarks()),
            ],
        )
        .expect("neu speichern");

    let faces = repository.faces_of(photo, &detector).expect("Gesichter");
    assert_eq!(faces.len(), 1);
    let (new_id, _) = faces.first().expect("ein Gesicht");
    assert_eq!(
        repository.embedding_of(*new_id, embedder.model_name()),
        Ok(None),
        "der alte Vektor darf nicht am neuen Gesicht hängen"
    );

    let scope = repository
        .embedding_scope(embedder.model_name())
        .expect("Vorrat");
    assert_eq!(scope.skipped, 0);
    assert_eq!(scope.pending.len(), 1);
}
