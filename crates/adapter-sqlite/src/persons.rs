//! Implementierung von [`PersonStore`] auf SQLite.

use std::collections::BTreeSet;

use photopersons_domain::{
    ClusterId, FaceId, ModelName, PersonId, PersonName, PersonStore, StorageError, StoredPerson,
};
use rusqlite::{ErrorCode, OptionalExtension, params};

use crate::{SqlitePhotoRepository, face_id, now, person_id, to_sql_id, unavailable};

/// Verdichtet einen Constraint-Verstoß auf [`StorageError::Conflict`].
///
/// Ein doppelter Name ist ein fachlicher Konflikt, den die Anwendung als
/// solchen behandeln soll — keine technische Störung.
fn conflict_or(error: &rusqlite::Error) -> StorageError {
    if let rusqlite::Error::SqliteFailure(failure, _) = error
        && failure.code == ErrorCode::ConstraintViolation
    {
        return StorageError::Conflict;
    }
    unavailable(error)
}

/// Baut Personen aus Zeilen der Form (person, name, gesicht, foto).
///
/// Personen ohne Gesichter kommen mit leerem `gesicht` an; die Fotos werden
/// über ein Set gezählt, damit ein Gesicht mit zwei Fundstellen nicht doppelt
/// zählt.
fn collect_persons(
    rows: impl Iterator<Item = Result<(i64, String, Option<i64>, Option<i64>), rusqlite::Error>>,
) -> Result<Vec<StoredPerson>, StorageError> {
    let mut persons: Vec<(PersonId, PersonName, Vec<FaceId>, BTreeSet<i64>)> = Vec::new();

    for row in rows {
        let (person, name, face, photo) = row.map_err(|error| unavailable(&error))?;
        let id = person_id(person)?;
        if persons.last().map(|entry| entry.0) != Some(id) {
            let name = PersonName::parse(&name)
                .map_err(|error| StorageError::Unavailable(error.to_string()))?;
            persons.push((id, name, Vec::new(), BTreeSet::new()));
        }
        if let Some(entry) = persons.last_mut() {
            if let Some(face) = face {
                entry.2.push(face_id(face)?);
            }
            if let Some(photo) = photo {
                entry.3.insert(photo);
            }
        }
    }

    let mut stored: Vec<StoredPerson> = persons
        .into_iter()
        .map(|(id, name, faces, photos)| StoredPerson {
            id,
            name,
            faces,
            photos: u64::try_from(photos.len()).unwrap_or(0),
        })
        .collect();
    stored.sort_by(|left, right| {
        right
            .faces
            .len()
            .cmp(&left.faces.len())
            .then(left.id.cmp(&right.id))
    });
    Ok(stored)
}

impl PersonStore for SqlitePhotoRepository {
    fn person_by_name(&self, name: &PersonName) -> Result<Option<PersonId>, StorageError> {
        let connection = self.lock()?;
        let found: Option<i64> = connection
            .query_row(
                "SELECT id FROM persons WHERE name = ?1",
                params![name.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| unavailable(&error))?;
        found.map(person_id).transpose()
    }

    fn create_person(&self, name: &PersonName) -> Result<PersonId, StorageError> {
        let connection = self.lock()?;
        connection
            .execute(
                "INSERT INTO persons (name, created_at) VALUES (?1, ?2)",
                params![name.as_str(), now()],
            )
            .map_err(|error| conflict_or(&error))?;
        person_id(connection.last_insert_rowid())
    }

    fn rename_person(&self, person: PersonId, name: &PersonName) -> Result<(), StorageError> {
        let person_value = to_sql_id(person.get())?;
        let connection = self.lock()?;
        let changed = connection
            .execute(
                "UPDATE persons SET name = ?1 WHERE id = ?2",
                params![name.as_str(), person_value],
            )
            .map_err(|error| conflict_or(&error))?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!(
                "Die Person {person} gibt es nicht."
            )));
        }
        Ok(())
    }

    fn cluster_faces(&self, cluster: ClusterId) -> Result<Vec<FaceId>, StorageError> {
        let cluster_value = to_sql_id(cluster.get())?;
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT face_id FROM cluster_members
                  WHERE cluster_id = ?1
                  ORDER BY face_id",
            )
            .map_err(|error| unavailable(&error))?;
        let rows = statement
            .query_map(params![cluster_value], |row| row.get::<_, i64>(0))
            .map_err(|error| unavailable(&error))?;

        let mut faces = Vec::new();
        for row in rows {
            faces.push(face_id(row.map_err(|error| unavailable(&error))?)?);
        }
        Ok(faces)
    }

    fn has_cluster(&self, cluster: ClusterId) -> Result<bool, StorageError> {
        let cluster_value = to_sql_id(cluster.get())?;
        let connection = self.lock()?;
        let exists: i64 = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM clusters WHERE id = ?1)",
                params![cluster_value],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;
        Ok(exists != 0)
    }

    fn assign_cluster(&self, cluster: ClusterId, person: PersonId) -> Result<usize, StorageError> {
        let cluster_value = to_sql_id(cluster.get())?;
        let person_value = to_sql_id(person.get())?;
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| unavailable(&error))?;

        let exists: i64 = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM persons WHERE id = ?1)",
                params![person_value],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;
        if exists == 0 {
            return Err(StorageError::NotFound(format!(
                "Die Person {person} gibt es nicht."
            )));
        }

        transaction
            .execute(
                "UPDATE clusters SET person_id = ?1 WHERE id = ?2",
                params![person_value, cluster_value],
            )
            .map_err(|error| unavailable(&error))?;

        // `DO NOTHING` statt Überschreiben: Ein Gesicht, das schon zu einer
        // anderen Person gehört, bleibt dort. Die Person, die es führt, wurde
        // ausdrücklich benannt; eine zweite Benennung soll sie nicht aushebeln.
        transaction
            .execute(
                "INSERT INTO person_faces (person_id, face_id)
                 SELECT ?1, cm.face_id FROM cluster_members cm
                  WHERE cm.cluster_id = ?2
                 ON CONFLICT(face_id) DO NOTHING",
                params![person_value, cluster_value],
            )
            .map_err(|error| unavailable(&error))?;

        let taken: i64 = transaction
            .query_row(
                "SELECT COUNT(*) FROM cluster_members cm
                   JOIN person_faces pf ON pf.face_id = cm.face_id
                  WHERE cm.cluster_id = ?1 AND pf.person_id = ?2",
                params![cluster_value, person_value],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;

        transaction.commit().map_err(|error| unavailable(&error))?;
        Ok(usize::try_from(taken).unwrap_or(0))
    }

    fn add_faces(&self, person: PersonId, faces: &[FaceId]) -> Result<usize, StorageError> {
        let person_value = to_sql_id(person.get())?;
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| unavailable(&error))?;

        let mut added = 0_usize;
        {
            let mut insert = transaction
                .prepare(
                    "INSERT INTO person_faces (person_id, face_id) VALUES (?1, ?2)
                     ON CONFLICT(face_id) DO NOTHING",
                )
                .map_err(|error| unavailable(&error))?;
            for face in faces {
                added += insert
                    .execute(params![person_value, to_sql_id(face.get())?])
                    .map_err(|error| unavailable(&error))?;
            }
        }

        transaction.commit().map_err(|error| unavailable(&error))?;
        Ok(added)
    }

    fn merge_persons(&self, target: PersonId, source: PersonId) -> Result<usize, StorageError> {
        if target == source {
            return Err(StorageError::Unavailable(format!(
                "Person {target} lässt sich nicht mit sich selbst zusammenführen."
            )));
        }

        let target_value = to_sql_id(target.get())?;
        let source_value = to_sql_id(source.get())?;
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| unavailable(&error))?;

        let target_exists: i64 = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM persons WHERE id = ?1)",
                params![target_value],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;
        if target_exists == 0 {
            return Err(StorageError::NotFound(format!(
                "Die Person {target} gibt es nicht."
            )));
        }
        let source_exists: i64 = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM persons WHERE id = ?1)",
                params![source_value],
                |row| row.get(0),
            )
            .map_err(|error| unavailable(&error))?;
        if source_exists == 0 {
            return Err(StorageError::NotFound(format!(
                "Die Person {source} gibt es nicht."
            )));
        }

        let moved = transaction
            .execute(
                "UPDATE person_faces SET person_id = ?1 WHERE person_id = ?2",
                params![target_value, source_value],
            )
            .map_err(|error| unavailable(&error))?;

        transaction
            .execute(
                "UPDATE clusters SET person_id = ?1 WHERE person_id = ?2",
                params![target_value, source_value],
            )
            .map_err(|error| unavailable(&error))?;

        transaction
            .execute("DELETE FROM persons WHERE id = ?1", params![source_value])
            .map_err(|error| unavailable(&error))?;

        transaction.commit().map_err(|error| unavailable(&error))?;
        Ok(moved)
    }

    fn persons(&self) -> Result<Vec<StoredPerson>, StorageError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT p.id, p.name, pf.face_id, f.photo_id
                   FROM persons p
                   LEFT JOIN person_faces pf ON pf.person_id = p.id
                   LEFT JOIN faces f ON f.id = pf.face_id
                  ORDER BY p.id, pf.face_id",
            )
            .map_err(|error| unavailable(&error))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                ))
            })
            .map_err(|error| unavailable(&error))?;

        collect_persons(rows)
    }

    fn persons_without_cluster(
        &self,
        model: &ModelName,
    ) -> Result<Vec<StoredPerson>, StorageError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT p.id, p.name, pf.face_id, f.photo_id
                   FROM persons p
                   JOIN person_faces pf ON pf.person_id = p.id
                   LEFT JOIN faces f ON f.id = pf.face_id
                  WHERE NOT EXISTS (
                      SELECT 1 FROM cluster_members cm
                        JOIN clusters c ON c.id = cm.cluster_id
                       WHERE c.model = ?1 AND cm.face_id = pf.face_id
                  )
                  ORDER BY p.id, pf.face_id",
            )
            .map_err(|error| unavailable(&error))?;
        let rows = statement
            .query_map(params![model.as_str()], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                ))
            })
            .map_err(|error| unavailable(&error))?;

        collect_persons(rows)
    }
}

#[cfg(test)]
mod tests {
    use photopersons_domain::{
        ClusterId, ClusterStore, DetectedFace, FaceBox, FaceId, FaceStore, ModelName, PersonName,
        PersonStore, PhotoId, PhotoRepository, Sha256Digest, StorageError,
    };

    use crate::SqlitePhotoRepository;

    fn repo() -> SqlitePhotoRepository {
        SqlitePhotoRepository::open_in_memory().expect("Bestand")
    }

    fn digest(seed: u8) -> Sha256Digest {
        let hex = format!("{seed:02x}").repeat(32);
        Sha256Digest::from_hex(&hex).expect("Prüfsumme")
    }

    fn model() -> ModelName {
        ModelName::new("arcface.onnx").expect("Modell")
    }

    fn photo(repo: &SqlitePhotoRepository, seed: u8) -> PhotoId {
        repo.upsert_photo(&digest(seed), 1024).expect("Foto")
    }

    fn faces(repo: &SqlitePhotoRepository, photo: PhotoId, count: usize) -> Vec<FaceId> {
        let area = FaceBox::new(0, 0, 10, 10).expect("Bereich");
        let detected: Vec<DetectedFace> =
            (0..count).map(|_| DetectedFace::new(area, 0.9)).collect();
        repo.save_faces(photo, &model(), &detected)
            .expect("Gesichter");
        repo.faces_of(photo, &model())
            .expect("Gesichter")
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    fn person_name(value: &str) -> PersonName {
        PersonName::parse(value).expect("Name")
    }

    // person-assignment AC-3: Ein Name ist eindeutig; ein zweiter Versuch mit
    // demselben Namen meldet einen Konflikt statt eine zweite Person anzulegen.
    #[test]
    fn name_is_unique() {
        let repository = repo();
        let anna = repository
            .create_person(&person_name("Anna"))
            .expect("Person");

        assert_eq!(
            repository.person_by_name(&person_name("Anna")),
            Ok(Some(anna))
        );
        assert_eq!(
            repository.create_person(&person_name("Anna")),
            Err(StorageError::Conflict)
        );
        assert_eq!(repository.persons().expect("Personen").len(), 1);
    }

    // person-assignment AC-3: Namen werden exakt verglichen. „anna" ist eine
    // eigene Person, keine Schreibweise von „Anna".
    #[test]
    fn names_are_distinct_by_spelling() {
        let repository = repo();
        repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        repository
            .create_person(&person_name("anna"))
            .expect("Person");
        assert_eq!(repository.persons().expect("Personen").len(), 2);
    }

    // person-assignment AC-4: Ein Name, der einer anderen Person gehört, wird
    // abgelehnt; der alte Name der umzubenennenden Person bleibt gültig.
    #[test]
    fn rename_to_taken_name_keeps_old_name() {
        let repository = repo();
        repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        let bernd = repository
            .create_person(&person_name("Bernd"))
            .expect("Person");

        assert_eq!(
            repository.rename_person(bernd, &person_name("Anna")),
            Err(StorageError::Conflict)
        );
        assert_eq!(
            repository.person_by_name(&person_name("Bernd")),
            Ok(Some(bernd)),
            "der alte Name gilt weiter"
        );
    }

    // person-assignment AC-5: Beim Zusammenführen wandern alle Gesichter ins
    // Ziel, ein doppeltes Gesicht bleibt genau einmal, die Quelle verschwindet.
    #[test]
    fn merge_moves_faces_once_and_removes_source() {
        let repository = repo();
        let first = photo(&repository, 1);
        let second = photo(&repository, 2);
        let a = faces(&repository, first, 2);
        let b = faces(&repository, second, 1);

        let anna = repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        let doppel = repository
            .create_person(&person_name("Doppel"))
            .expect("Person");
        repository.add_faces(anna, &a).expect("Gesichter");
        repository.add_faces(doppel, &b).expect("Gesichter");

        let moved = repository
            .merge_persons(anna, doppel)
            .expect("Zusammenführen");

        assert_eq!(moved, 1, "ein Gesicht wandert");
        assert_eq!(
            repository.person_by_name(&person_name("Doppel")),
            Ok(None),
            "Quelle ist weg"
        );
        let persons = repository.persons().expect("Personen");
        assert_eq!(persons.len(), 1);
        assert_eq!(persons[0].id, anna);
        assert_eq!(persons[0].face_count(), 3, "zwei bleiben, eines kommt dazu");
    }

    // person-assignment AC-5: Personen ohne Gesichter entstehen beim
    // Zusammenführen nicht; ein leeres Ziel nimmt die Gesichter der Quelle auf.
    #[test]
    fn merge_into_empty_person_takes_all_faces() {
        let repository = repo();
        let first = photo(&repository, 1);
        let a = faces(&repository, first, 2);

        let leer = repository
            .create_person(&person_name("Leer"))
            .expect("Person");
        let voll = repository
            .create_person(&person_name("Voll"))
            .expect("Person");
        repository.add_faces(voll, &a).expect("Gesichter");

        assert_eq!(repository.merge_persons(leer, voll), Ok(2));
        let persons = repository.persons().expect("Personen");
        assert_eq!(persons.len(), 1);
        assert_eq!(persons[0].id, leer);
        assert_eq!(persons[0].face_count(), 2);
    }

    // person-assignment AC-6: Personen werden absteigend nach Gesichtern
    // gemeldet, die Fotos werden je Person gezählt, nicht je Gesicht.
    #[test]
    fn persons_lists_counts_descending() {
        let repository = repo();
        let first = photo(&repository, 1);
        let second = photo(&repository, 2);
        let a = faces(&repository, first, 2);
        let b = faces(&repository, second, 1);

        let klein = repository
            .create_person(&person_name("Klein"))
            .expect("Person");
        let gross = repository
            .create_person(&person_name("Groß"))
            .expect("Person");
        repository.add_faces(klein, &b).expect("Gesichter");
        repository.add_faces(gross, &a).expect("Gesichter");

        let persons = repository.persons().expect("Personen");
        assert_eq!(persons.len(), 2);
        assert_eq!(persons[0].name.as_str(), "Groß", "größte zuerst");
        assert_eq!(persons[0].face_count(), 2);
        assert_eq!(persons[1].name.as_str(), "Klein");
        assert_eq!(persons[1].face_count(), 1);
    }

    // person-assignment AC-6: Zwei Gesichter auf demselben Foto zählen als ein
    // Foto, nicht als zwei.
    #[test]
    fn photos_are_counted_once_per_person() {
        let repository = repo();
        let first = photo(&repository, 1);
        let a = faces(&repository, first, 2);

        let anna = repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        repository.add_faces(anna, &a).expect("Gesichter");

        let persons = repository.persons().expect("Personen");
        assert_eq!(persons[0].face_count(), 2);
        assert_eq!(persons[0].photos, 1);
    }

    // person-assignment AC-8: Eine Gruppenkennung ist eine Momentaufnahme.
    // Nach einem erneuten Clustering bezeichnet dieselbe Kennung andere
    // Gesichter — und das darf keine bestehende Person umbenennen oder ihre
    // Gesichter übernehmen.
    #[test]
    fn reclustered_id_does_not_rename_old_person() {
        let repository = repo();
        let first = photo(&repository, 1);
        let all = faces(&repository, first, 3);
        let (left, right) = (vec![all[0], all[1]], vec![all[2]]);

        repository
            .replace_clusters(&model(), "dbscan", &[left, right.clone()])
            .expect("Gruppen");
        let anna = repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        repository
            .assign_cluster(ClusterId::new(1), anna)
            .expect("Zuordnung");

        // Neu clustern: nur noch eine Gruppe, und die enthält Annas Gesichter nicht.
        repository
            .replace_clusters(&model(), "dbscan", std::slice::from_ref(&right))
            .expect("Gruppen");

        let persons = repository.persons().expect("Personen");
        assert_eq!(persons.len(), 1);
        assert_eq!(persons[0].name.as_str(), "Anna", "Name bleibt");
        assert_eq!(
            persons[0].face_count(),
            2,
            "Anna behält ihre Gesichter, obwohl keine Gruppe sie mehr führt"
        );

        // Kennung 1 bezeichnet jetzt eine andere Gruppe. Sie einer neuen Person
        // zuzuschlagen darf Anna nicht berühren.
        let bernd = repository
            .create_person(&person_name("Bernd"))
            .expect("Person");
        repository
            .assign_cluster(ClusterId::new(1), bernd)
            .expect("Zuordnung");

        let persons = repository.persons().expect("Personen");
        let anna_after = persons
            .iter()
            .find(|person| person.id == anna)
            .expect("Anna");
        assert_eq!(anna_after.name.as_str(), "Anna");
        assert_eq!(anna_after.face_count(), 2, "keine fremden Gesichter");
    }

    // person-assignment AC-7: Personen, deren Gesichter in keiner Gruppe des
    // Modells mehr liegen, werden gefunden — nach Kennung, ohne sie zu verlieren.
    #[test]
    fn persons_without_cluster_are_named() {
        let repository = repo();
        let first = photo(&repository, 1);
        let all = faces(&repository, first, 2);

        repository
            .replace_clusters(&model(), "dbscan", std::slice::from_ref(&all))
            .expect("Gruppen");
        let anna = repository
            .create_person(&person_name("Anna"))
            .expect("Person");
        repository
            .assign_cluster(ClusterId::new(1), anna)
            .expect("Zuordnung");

        assert_eq!(
            repository.persons_without_cluster(&model()),
            Ok(Vec::new()),
            "solange die Gruppe steht, ist Anna nicht verloren"
        );

        repository
            .replace_clusters(&model(), "dbscan", &[vec![all[0]]])
            .expect("Gruppen");

        let orphans = repository
            .persons_without_cluster(&model())
            .expect("Personen");
        assert_eq!(orphans.len(), 1);
        assert_eq!(orphans[0].name.as_str(), "Anna");
    }

    // person-assignment AC-2: Eine unbekannte Gruppenkennung wird als solche
    // gemeldet, nicht als nicht erreichbarer Speicher.
    #[test]
    fn has_cluster_distinguishes_missing_group() {
        let repository = repo();
        assert_eq!(repository.has_cluster(ClusterId::new(99)), Ok(false));
        assert_eq!(repository.cluster_faces(ClusterId::new(99)), Ok(Vec::new()));
    }
}
