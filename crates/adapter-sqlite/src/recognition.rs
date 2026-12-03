//! Implementierung von [`RecognitionStore`] auf SQLite.

use photopersons_domain::{
    FaceId, ModelName, PersonId, RecognitionStore, Reference, ReferenceScope, StorageError,
    UnassignedFaces,
};
use rusqlite::params;

use crate::{
    SqlitePhotoRepository, embeddings::unpack_embedding, face_id, person_id, to_sql_id, unavailable,
};

impl RecognitionStore for SqlitePhotoRepository {
    fn unassigned_faces(&self, model: &ModelName) -> Result<UnassignedFaces, StorageError> {
        let connection = self.lock()?;

        // Bewertbar: Vektor vorhanden, noch keiner Person zugeordnet.
        let mut ready = Vec::new();
        {
            let mut statement = connection
                .prepare(
                    "SELECT f.id, e.vector
                       FROM faces f
                       JOIN embeddings e ON e.face_id = f.id AND e.model = ?1
                      WHERE NOT EXISTS (
                          SELECT 1 FROM person_faces pf WHERE pf.face_id = f.id
                      )
                      ORDER BY f.id",
                )
                .map_err(|error| unavailable(&error))?;
            let rows = statement
                .query_map(params![model.as_str()], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
                })
                .map_err(|error| unavailable(&error))?;
            for row in rows {
                let (face, bytes) = row.map_err(|error| unavailable(&error))?;
                ready.push((face_id(face)?, unpack_embedding(&bytes, model)?));
            }
        }

        // Nicht bewertbar: offen, aber ohne Vektor. Getrennt gezählt, damit
        // eine fehlende Vorstufe nicht als „unbekannt" erscheint.
        let without_embedding: i64 = connection
            .query_row(
                "SELECT COUNT(*)
                   FROM faces f
                  WHERE NOT EXISTS (
                      SELECT 1 FROM embeddings e WHERE e.face_id = f.id AND e.model = ?1
                  )
                    AND NOT EXISTS (
                      SELECT 1 FROM person_faces pf WHERE pf.face_id = f.id
                  )",
                params![model.as_str()],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;

        Ok(UnassignedFaces {
            with_embedding: ready,
            without_embedding: u64::try_from(without_embedding).unwrap_or(0),
        })
    }

    fn person_references(
        &self,
        model: &ModelName,
        scope: ReferenceScope,
    ) -> Result<Vec<Reference>, StorageError> {
        let connection = self.lock()?;
        // Die strenge Variante filtert in SQL statt in der Anwendung: Weniger
        // Zeilen zu lesen ist der billigere Weg, und die Bedingung steht dort,
        // wo `origin` herkommt.
        let sql = match scope {
            ReferenceScope::Assigned => {
                "SELECT pf.person_id, pf.face_id, e.vector
                   FROM person_faces pf
                   JOIN embeddings e ON e.face_id = pf.face_id AND e.model = ?1
                  WHERE pf.origin = 'assigned'
                  ORDER BY pf.person_id, pf.face_id"
            }
            ReferenceScope::All => {
                "SELECT pf.person_id, pf.face_id, e.vector
                   FROM person_faces pf
                   JOIN embeddings e ON e.face_id = pf.face_id AND e.model = ?1
                  ORDER BY pf.person_id, pf.face_id"
            }
        };
        let mut statement = connection
            .prepare(sql)
            .map_err(|error| unavailable(&error))?;
        let rows = statement
            .query_map(params![model.as_str()], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            })
            .map_err(|error| unavailable(&error))?;

        let mut references = Vec::new();
        for row in rows {
            let (person, face, bytes) = row.map_err(|error| unavailable(&error))?;
            references.push(Reference {
                person: person_id(person)?,
                face: face_id(face)?,
                embedding: unpack_embedding(&bytes, model)?,
            });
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
        let person_value = to_sql_id(person.get())?;
        let face_value = to_sql_id(face.get())?;
        let reference_value = to_sql_id(reference.get())?;
        let connection = self.lock()?;
        let written = connection
            .execute(
                "INSERT INTO person_faces (person_id, face_id, origin, distance, reference_face_id)
                 VALUES (?1, ?2, 'recognized', ?3, ?4)
                 ON CONFLICT(face_id) DO NOTHING",
                params![
                    person_value,
                    face_value,
                    f64::from(distance),
                    reference_value
                ],
            )
            .map_err(|error| unavailable(&error))?;
        Ok(written > 0)
    }
}

#[cfg(test)]
mod tests {
    use photopersons_domain::{
        DetectedFace, Embedding, EmbeddingStore, FaceBox, FaceId, FaceStore, ModelName, PersonId,
        PersonName, PersonStore, PhotoRepository, RecognitionStore, ReferenceScope, Sha256Digest,
    };
    use rusqlite::params;

    use crate::{SqlitePhotoRepository, to_sql_id};

    const DIMENSIONS: usize = photopersons_domain::EMBEDDING_DIMENSIONS;

    fn repo() -> SqlitePhotoRepository {
        SqlitePhotoRepository::open_in_memory().expect("Bestand")
    }

    fn model() -> ModelName {
        ModelName::new("arcface.onnx").expect("Modell")
    }

    fn vector(seed: u8) -> Embedding {
        let mut values = vec![0.0_f32; DIMENSIONS];
        values[0] = f32::from(seed);
        values[1] = 1.0;
        Embedding::normalized(values, model()).expect("Vektor")
    }

    /// Ein Foto mit `count` Gesichtern; alle bekommen einen Vektor.
    fn face_set(repo: &SqlitePhotoRepository, seed: u8, count: usize) -> Vec<FaceId> {
        let digest = format!("{seed:02x}").repeat(32);
        let photo = repo
            .upsert_photo(&Sha256Digest::from_hex(&digest).expect("Prüfsumme"), 1024)
            .expect("Foto");
        let area = FaceBox::new(0, 0, 10, 10).expect("Bereich");
        let detected: Vec<DetectedFace> =
            (0..count).map(|_| DetectedFace::new(area, 0.9)).collect();
        repo.save_faces(photo, &model(), &detected)
            .expect("Gesichter");
        let faces: Vec<FaceId> = repo
            .faces_of(photo, &model())
            .expect("Gesichter")
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        for face in &faces {
            repo.save_embedding(*face, &model(), &vector(seed))
                .expect("Vektor");
        }
        faces
    }

    fn person(repo: &SqlitePhotoRepository, name: &str) -> PersonId {
        repo.create_person(&PersonName::parse(name).expect("Name"))
            .expect("Person")
    }

    // face-recognition AC-2: Eine erkannte Zuordnung trägt Abstand und
    // Referenzgesicht; die Personenzählung stimmt danach.
    #[test]
    fn recognition_records_distance_and_reference() {
        let repository = repo();
        let faces = face_set(&repository, 1, 2);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &[faces[0]]).expect("Referenz");

        assert!(
            repository
                .record_recognition(faces[1], anna, faces[0], 0.42)
                .expect("schreiben")
        );

        let persons = repository.persons().expect("Personen");
        assert_eq!(persons[0].face_count(), 2);

        let (origin, distance, reference): (String, f64, i64) = {
            let connection = repository.lock().expect("Sperre");
            connection
                .query_row(
                    "SELECT origin, distance, reference_face_id FROM person_faces
                      WHERE face_id = ?1",
                    params![to_sql_id(faces[1].get()).expect("id")],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .expect("Herkunft")
        };
        assert_eq!(origin, "recognized");
        assert!((distance - 0.42).abs() < 1e-6, "Abstand {distance}");
        assert_eq!(
            reference,
            to_sql_id(faces[0].get()).expect("id"),
            "Referenzgesicht"
        );
    }

    // face-recognition AC-6: Ein zweiter Lauf überschreibt nichts — auch dann
    // nicht, wenn jemand dieselbe Zugehörigkeit erneut schreiben will.
    #[test]
    fn second_run_changes_nothing() {
        let repository = repo();
        let faces = face_set(&repository, 1, 3);
        let anna = person(&repository, "Anna");
        let bernd = person(&repository, "Bernd");

        assert!(
            repository
                .record_recognition(faces[2], anna, faces[0], 0.3)
                .expect("erste Zuordnung")
        );
        assert!(
            !repository
                .record_recognition(faces[2], bernd, faces[1], 0.2)
                .expect("zweite Zuordnung"),
            "bestehende Zugehörigkeit bleibt"
        );

        let persons = repository.persons().expect("Personen");
        let anna_after = persons.iter().find(|entry| entry.id == anna).expect("Anna");
        assert_eq!(anna_after.face_count(), 1);
        assert!(
            persons
                .iter()
                .all(|entry| entry.id != bernd || entry.face_count() == 0),
            "Bernd bekommt nichts"
        );
    }

    // face-recognition AC-6/AC-7: Offene Gesichter sind die ohne Person; nach
    // einer Zugehörigkeit verschwinden sie aus der Liste.
    #[test]
    fn unassigned_faces_shrink_with_assignments() {
        let repository = repo();
        let faces = face_set(&repository, 1, 3);
        let anna = person(&repository, "Anna");

        let before = repository.unassigned_faces(&model()).expect("offen");
        assert_eq!(before.with_embedding.len(), 3);
        assert_eq!(before.without_embedding, 0);

        repository
            .record_recognition(faces[0], anna, faces[1], 0.3)
            .expect("Zuordnung");

        let after = repository.unassigned_faces(&model()).expect("offen");
        assert_eq!(after.with_embedding.len(), 2);
        assert!(
            after
                .with_embedding
                .iter()
                .all(|(face, _)| *face != faces[0]),
            "das zugeordnete Gesicht ist weg"
        );
    }

    // face-recognition AC-7: Ein Gesicht ohne Vektor wird getrennt gezählt und
    // nicht als unbekannt geführt.
    #[test]
    fn faces_without_embedding_are_counted_separately() {
        let repository = repo();
        let digest = format!("{:02x}", 7_u8).repeat(32);
        let photo = repository
            .upsert_photo(&Sha256Digest::from_hex(&digest).expect("Prüfsumme"), 10)
            .expect("Foto");
        let area = FaceBox::new(0, 0, 5, 5).expect("Bereich");
        repository
            .save_faces(photo, &model(), &[DetectedFace::new(area, 0.9)])
            .expect("Gesicht");

        let unassigned = repository.unassigned_faces(&model()).expect("offen");
        assert_eq!(
            unassigned.with_embedding.len(),
            0,
            "keine bewertbaren Gesichter"
        );
        assert_eq!(unassigned.without_embedding, 1);
    }

    // face-recognition AC-9: Die Vorgabe nimmt nur ausdrücklich zugeordnete
    // Gesichter als Referenz; `all` nimmt auch erkannte.
    #[test]
    fn reference_scope_filters_recognized_faces() {
        let repository = repo();
        let faces = face_set(&repository, 1, 3);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &[faces[0]]).expect("von Hand");
        repository
            .record_recognition(faces[1], anna, faces[0], 0.2)
            .expect("erkannt");

        let strict = repository
            .person_references(&model(), ReferenceScope::Assigned)
            .expect("streng");
        assert_eq!(strict.len(), 1, "nur das benannte Gesicht");

        let all = repository
            .person_references(&model(), ReferenceScope::All)
            .expect("alle");
        assert_eq!(all.len(), 2);
    }

    // face-recognition AC-2: Die Referenzen sind die Gesichter der Personen —
    // und nur die, zu denen ein Vektor des Modells existiert.
    #[test]
    fn references_come_from_person_faces() {
        let repository = repo();
        let faces = face_set(&repository, 1, 2);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &faces).expect("Gesichter");

        let references = repository
            .person_references(&model(), ReferenceScope::All)
            .expect("Referenzen");
        assert_eq!(references.len(), 2);
        assert!(references.iter().all(|entry| entry.person == anna));
    }
}
