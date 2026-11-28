//! Persistenz-Adapter von PhotoPersons.
//!
//! Aktuell liegt hier ein flüchtiger Bestand im Arbeitsspeicher. Er ist kein
//! Platzhalter, sondern die Implementierung, gegen die die Anwendungsschicht
//! bis zum Feature `photo-scan` läuft: Duplikate werden über die Prüfsumme
//! erkannt, Kennungen werden fortlaufend vergeben, nichts geht stillschweigend
//! verloren. Der SQLite-Adapter ersetzt ihn, ohne dass der Kern sich ändert.

use std::collections::HashMap;
use std::sync::Mutex;

use photopersons_domain::{PhotoId, PhotoRecord, PhotoRepository, Sha256Digest, StorageError};

/// Fotobestand im Arbeitsspeicher.
///
/// Der Bestand lebt nur so lange wie der Prozess. Er ist für Tests und für den
/// Betrieb ohne Datenbank gedacht, nicht als dauerhafte Ablage.
#[derive(Debug, Default)]
pub struct InMemoryPhotoRepository {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    next_id: u64,
    by_digest: HashMap<Sha256Digest, PhotoId>,
    photos: Vec<PhotoRecord>,
}

impl InMemoryPhotoRepository {
    /// Legt einen leeren Bestand an.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ein Schnappschuss aller Fotos in Aufnahmereihenfolge.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn die interne Sperre vergiftet
    /// ist — das kann nur passieren, wenn ein anderer Thread beim Sperren
    /// abgebrochen ist.
    pub fn snapshot(&self) -> Result<Vec<PhotoRecord>, StorageError> {
        let state = self.lock()?;
        Ok(state.photos.clone())
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>, StorageError> {
        self.state
            .lock()
            .map_err(|_| StorageError::Unavailable("Sperre vergiftet".to_owned()))
    }
}

impl PhotoRepository for InMemoryPhotoRepository {
    fn insert(&self, photo: &PhotoRecord) -> Result<PhotoId, StorageError> {
        let mut state = self.lock()?;
        if state.by_digest.contains_key(&photo.digest()) {
            return Err(StorageError::Conflict);
        }
        state.next_id += 1;
        let id = PhotoId::new(state.next_id);
        state.by_digest.insert(photo.digest(), id);
        state.photos.push(photo.clone());
        Ok(id)
    }

    fn find_by_digest(&self, digest: &Sha256Digest) -> Result<Option<PhotoId>, StorageError> {
        let state = self.lock()?;
        Ok(state.by_digest.get(digest).copied())
    }

    fn count(&self) -> Result<u64, StorageError> {
        let state = self.lock()?;
        Ok(state.photos.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photopersons_domain::PhotoPath;

    fn photo(path: &str, digest_byte: u8) -> PhotoRecord {
        let hex = format!("{digest_byte:02x}").repeat(32);
        PhotoRecord::new(
            PhotoPath::new(path).expect("absoluter Pfad"),
            Sha256Digest::from_hex(&hex).expect("gültige Prüfsumme"),
            1024,
        )
    }

    // workspace-scaffold AC-2: Der Adapter erfüllt den Port des Kerns, ohne dass
    // der Kern ihn kennt.
    #[test]
    fn insert_and_find_round_trip() {
        let repository = InMemoryPhotoRepository::new();
        let record = photo("/bilder/eins.jpg", 0xab);
        let id = repository.insert(&record).expect("erster Eintrag");
        assert_eq!(repository.find_by_digest(&record.digest()), Ok(Some(id)));
        assert_eq!(repository.count(), Ok(1));
        assert_eq!(repository.is_empty(), Ok(false));
    }

    // workspace-scaffold AC-2: Ein Duplikat wird über die Prüfsumme erkannt,
    // auch wenn der Pfad ein anderer ist.
    #[test]
    fn duplicate_digest_is_rejected() {
        let repository = InMemoryPhotoRepository::new();
        repository
            .insert(&photo("/bilder/eins.jpg", 0x01))
            .expect("erster Eintrag");
        let duplicate = repository.insert(&photo("/kopie/eins.jpg", 0x01));
        assert_eq!(duplicate, Err(StorageError::Conflict));
        assert_eq!(repository.count(), Ok(1));
    }

    // workspace-scaffold AC-2: Kennungen sind fortlaufend und stabil.
    #[test]
    fn ids_are_sequential() {
        let repository = InMemoryPhotoRepository::new();
        let first = repository.insert(&photo("/bilder/eins.jpg", 0x01));
        let second = repository.insert(&photo("/bilder/zwei.jpg", 0x02));
        assert_eq!(first, Ok(PhotoId::new(1)));
        assert_eq!(second, Ok(PhotoId::new(2)));
        assert_eq!(repository.snapshot().map(|photos| photos.len()), Ok(2));
    }
}
