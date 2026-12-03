//! Implementierung von [`ExportStore`] auf SQLite.

use std::collections::{BTreeMap, BTreeSet};

use photopersons_domain::{
    ExportPerson, ExportPhoto, ExportStore, PersonName, PhotoId, StorageError,
};

use crate::{SqlitePhotoRepository, person_id, photo_id, unavailable};

impl ExportStore for SqlitePhotoRepository {
    fn export_persons(&self) -> Result<Vec<ExportPerson>, StorageError> {
        let connection = self.lock()?;

        // Die Fotos je Person, mit allen Fundstellen. Ein Foto mit zwei Pfaden
        // kommt zweimal an; die Gruppierung nach `photo_id` passiert hier, nicht
        // in der Anwendung — die weiss nichts von `photo_files`.
        let mut by_person: BTreeMap<i64, Vec<(i64, String)>> = BTreeMap::new();
        {
            let mut statement = connection
                .prepare(
                    "SELECT pf.person_id, f.photo_id, phf.path
                       FROM person_faces pf
                       JOIN faces f ON f.id = pf.face_id
                       JOIN photo_files phf ON phf.photo_id = f.photo_id
                      ORDER BY pf.person_id, f.photo_id, phf.path",
                )
                .map_err(|error| unavailable(&error))?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })
                .map_err(|error| unavailable(&error))?;
            for row in rows {
                let (person, photo, path) = row.map_err(|error| unavailable(&error))?;
                by_person.entry(person).or_default().push((photo, path));
            }
        }

        let mut statement = connection
            .prepare(
                "SELECT p.id, p.name,
                        (SELECT COUNT(*) FROM person_faces pf WHERE pf.person_id = p.id)
                   FROM persons p
                  ORDER BY p.id",
            )
            .map_err(|error| unavailable(&error))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|error| unavailable(&error))?;

        let mut persons = Vec::new();
        for row in rows {
            let (id, name, faces) = row.map_err(|error| unavailable(&error))?;
            let name = PersonName::parse(&name)
                .map_err(|error| StorageError::Unavailable(error.to_string()))?;

            // Pfade je Foto sammeln. `BTreeSet` entfernt Doppelte: Die Abfrage
            // verbindet je Gesicht mit jeder Fundstelle, ein Foto mit zwei
            // Gesichtern und zwei Pfaden käme also vier Mal an. Vier Pfade für
            // zwei Fundstellen wäre falsch — das ist kein Detail, sondern
            // sichtbarer Unsinn im Export.
            let mut photos: Vec<ExportPhoto> = Vec::new();
            let mut current: Option<(PhotoId, BTreeSet<String>)> = None;
            for (photo, path) in by_person.remove(&id).unwrap_or_default() {
                let photo_id = photo_id(photo)?;
                match &mut current {
                    Some((id, paths)) if *id == photo_id => {
                        paths.insert(path);
                    }
                    _ => {
                        if let Some((id, paths)) = current.take() {
                            photos.push(ExportPhoto {
                                id,
                                paths: paths.into_iter().collect(),
                            });
                        }
                        current = Some((photo_id, BTreeSet::from([path])));
                    }
                }
            }
            if let Some((id, paths)) = current {
                photos.push(ExportPhoto {
                    id,
                    paths: paths.into_iter().collect(),
                });
            }

            persons.push(ExportPerson {
                id: person_id(id)?,
                name,
                faces: usize::try_from(faces).unwrap_or(0),
                photos,
            });
        }

        Ok(persons)
    }
}

#[cfg(test)]
mod tests {
    use photopersons_domain::{
        DetectedFace, ExportStore, FaceBox, FaceId, FaceStore, ModelName, PersonId, PersonName,
        PersonStore, PhotoId, PhotoRepository, Sha256Digest, StoredFile,
    };

    use crate::SqlitePhotoRepository;

    fn repo() -> SqlitePhotoRepository {
        SqlitePhotoRepository::open_in_memory().expect("Bestand")
    }

    fn model() -> ModelName {
        ModelName::new("arcface.onnx").expect("Modell")
    }

    /// Ein Foto mit einer Fundstelle; gibt die Kennung zurück.
    fn photo(repo: &SqlitePhotoRepository, seed: u8, path: &str) -> PhotoId {
        let digest = format!("{seed:02x}").repeat(32);
        let id = repo
            .upsert_photo(&Sha256Digest::from_hex(&digest).expect("Prüfsumme"), 1024)
            .expect("Foto");
        repo.save_file(&StoredFile::new(path.to_owned(), id, 1024, 0))
            .expect("Fundstelle");
        id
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

    fn person(repo: &SqlitePhotoRepository, name: &str) -> PersonId {
        repo.create_person(&PersonName::parse(name).expect("Name"))
            .expect("Person")
    }

    // export AC-2: Ein Foto mit zwei Fundstellen erscheint als ein Foto mit
    // beiden Pfaden.
    #[test]
    fn export_lists_every_path_of_a_photo() {
        let repository = repo();
        let first = photo(&repository, 1, "/b/a.jpg");
        // Dieselbe Prüfsumme, anderer Pfad: eine zweite Fundstelle.
        repository
            .save_file(&StoredFile::new("/a/a.jpg".to_owned(), first, 1024, 0))
            .expect("zweite Fundstelle");
        let all = faces(&repository, first, 1);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &all).expect("Gesichter");

        let exported = repository.export_persons().expect("Export");
        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0].photos.len(), 1, "ein Foto");
        assert_eq!(
            exported[0].photos[0].paths,
            vec!["/a/a.jpg".to_owned(), "/b/a.jpg".to_owned()],
            "beide Fundstellen, alphabetisch"
        );
    }

    // export AC-2: Zwei Gesichter auf einem Foto mit zwei Fundstellen ergeben
    // zwei Pfade, nicht vier. Die Abfrage verbindet je Gesicht mit jeder
    // Fundstelle; ohne Bereinigung stünde jeder Pfad zweimal im Export.
    #[test]
    fn paths_are_not_multiplied_by_faces() {
        let repository = repo();
        let first = photo(&repository, 1, "/a/x.jpg");
        repository
            .save_file(&StoredFile::new("/b/x.jpg".to_owned(), first, 1024, 0))
            .expect("zweite Fundstelle");
        let all = faces(&repository, first, 2);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &all).expect("Gesichter");

        let exported = repository.export_persons().expect("Export");
        assert_eq!(exported[0].faces, 2);
        assert_eq!(exported[0].photos.len(), 1);
        assert_eq!(
            exported[0].photos[0].paths,
            vec!["/a/x.jpg".to_owned(), "/b/x.jpg".to_owned()],
            "zwei Fundstellen, nicht vier"
        );
    }

    // export AC-4: Eine Person ohne Fotos bleibt im Export, mit leerer Liste.
    #[test]
    fn person_without_photos_is_kept() {
        let repository = repo();
        person(&repository, "Leer");

        let exported = repository.export_persons().expect("Export");
        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0].name.as_str(), "Leer");
        assert_eq!(exported[0].photos.len(), 0);
        assert_eq!(exported[0].faces, 0);
    }

    // export AC-2: Die Gesichterzahl zählt die Zugehörigkeiten, nicht die Fotos.
    #[test]
    fn face_count_is_reported_per_person() {
        let repository = repo();
        let first = photo(&repository, 1, "/a.jpg");
        let all = faces(&repository, first, 2);
        let anna = person(&repository, "Anna");
        repository.add_faces(anna, &all).expect("Gesichter");

        let exported = repository.export_persons().expect("Export");
        assert_eq!(exported[0].faces, 2);
        assert_eq!(exported[0].photos.len(), 1, "ein Foto, zwei Gesichter");
    }

    // export AC-3: Der Export ist nach Personen geordnet, unabhängig von der
    // Reihenfolge des Anlegens.
    #[test]
    fn export_is_ordered_by_person() {
        let repository = repo();
        person(&repository, "Zweite");
        person(&repository, "Erste");

        let exported = repository.export_persons().expect("Export");
        let ids: Vec<u64> = exported.iter().map(|entry| entry.id.get()).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids, sorted, "aufsteigend nach Kennung");
    }
}
