//! Anwendungsfall „Personen benennen“.
//!
//! Der Dienst verbindet Gruppen mit Personen. Er entscheidet, wann eine Person
//! entsteht, wann eine bestehende wiederverwendet wird und was beim
//! Zusammenführen passiert — der Bestand führt die Daten, nicht die Regeln.
//!
//! **Was hier bewusst nicht passiert:** Ein Lauf ordnet keinen Namen neu zu,
//! weil eine Gruppe zufällig ähnlich aussieht. Gruppenkennungen sind
//! Momentaufnahmen; eine Zuordnung entsteht nur, wenn jemand sie ausdrücklich
//! verlangt.

use photopersons_domain::{
    ClusterId, DomainError, PersonId, PersonName, PersonStore, StorageError, StoredPerson,
};

/// Ergebnis eines Benennungslaufs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignSummary {
    /// Die Person, die die Gruppe jetzt führt.
    pub person: PersonId,
    /// Ihr Name.
    pub name: PersonName,
    /// Ob die Person in diesem Lauf entstanden ist.
    pub created: bool,
    /// Gesichter der Gruppe, die in die Person übernommen wurden.
    pub faces: usize,
}

/// Fehler beim Arbeiten mit Personen.
#[derive(Debug)]
pub enum PersonError {
    /// Der Bestand war nicht erreichbar.
    Storage(StorageError),
    /// Eine Regel über Namen wurde verletzt.
    Domain(DomainError),
    /// Die Gruppenkennung existiert nicht (mehr).
    UnknownCluster(ClusterId),
    /// Die Personenkennung existiert nicht.
    UnknownPerson(PersonId),
    /// Der Name gehört bereits einer anderen Person.
    ///
    /// Beide Kennungen werden genannt, der Name der anderen Person nicht: Wer
    /// einen Befehl absetzen kann, soll nicht erfahren, welche Personen im
    /// Bestand liegen.
    NameTakenBy {
        /// Die Person, die umbenannt werden sollte.
        renamed: PersonId,
        /// Die Person, der der Name gehört.
        holder: PersonId,
    },
    /// Quelle und Ziel waren dieselbe Person.
    SamePerson(PersonId),
}

impl std::fmt::Display for PersonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "{error}"),
            Self::Domain(error) => write!(f, "{error}"),
            Self::UnknownCluster(id) => write!(f, "Die Gruppe {id} gibt es nicht."),
            Self::UnknownPerson(id) => write!(f, "Die Person {id} gibt es nicht."),
            Self::NameTakenBy { renamed, holder } => write!(
                f,
                "Der Name gehört schon Person {holder}; Person {renamed} behält ihren Namen."
            ),
            Self::SamePerson(id) => {
                write!(
                    f,
                    "Person {id} lässt sich nicht mit sich selbst zusammenführen."
                )
            }
        }
    }
}

impl std::error::Error for PersonError {}

impl From<StorageError> for PersonError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<DomainError> for PersonError {
    fn from(value: DomainError) -> Self {
        Self::Domain(value)
    }
}

/// Benennt Gruppen und verwaltet Personen.
pub struct PersonService<'a> {
    store: &'a dyn PersonStore,
}

impl std::fmt::Debug for PersonService<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PersonService").finish_non_exhaustive()
    }
}

impl<'a> PersonService<'a> {
    /// Verdrahtet den Dienst mit dem Bestand.
    #[must_use]
    pub const fn new(store: &'a dyn PersonStore) -> Self {
        Self { store }
    }

    /// Benennt eine Gruppe und übernimmt ihre Gesichter in die Person.
    ///
    /// Ein bereits vergebener Name hängt die Gruppe an die bestehende Person,
    /// statt eine zweite mit demselben Namen anzulegen.
    ///
    /// # Errors
    ///
    /// Liefert [`PersonError::UnknownCluster`], wenn die Gruppe nicht existiert,
    /// [`PersonError::Domain`] bei leerem Namen und [`PersonError::Storage`],
    /// wenn der Bestand nicht erreichbar ist.
    pub fn assign_cluster(
        &self,
        cluster: ClusterId,
        name: &str,
    ) -> Result<AssignSummary, PersonError> {
        let name = PersonName::parse(name)?;

        // Zuerst die Gruppe prüfen: Eine unbekannte Kennung darf keine Person
        // hinterlassen, die auf nichts verweist.
        if !self.store.has_cluster(cluster)? {
            return Err(PersonError::UnknownCluster(cluster));
        }

        let (person, created) = match self.store.person_by_name(&name)? {
            Some(person) => (person, false),
            None => (self.store.create_person(&name)?, true),
        };

        let faces = self.store.assign_cluster(cluster, person)?;

        tracing::info!(
            cluster = %cluster,
            person = %person,
            created,
            faces,
            "gruppe benannt"
        );

        Ok(AssignSummary {
            person,
            name,
            created,
            faces,
        })
    }

    /// Benennt eine Person um.
    ///
    /// # Errors
    ///
    /// Liefert [`PersonError::NameTakenBy`], wenn der Name einer anderen Person
    /// gehört; der alte Name bleibt dann gültig.
    pub fn rename(&self, person: PersonId, name: &str) -> Result<(), PersonError> {
        let name = PersonName::parse(name)?;

        if let Some(holder) = self.store.person_by_name(&name)? {
            if holder != person {
                return Err(PersonError::NameTakenBy {
                    renamed: person,
                    holder,
                });
            }
        }

        self.store
            .rename_person(person, &name)
            .map_err(|error| match error {
                StorageError::NotFound(_) => PersonError::UnknownPerson(person),
                other => PersonError::Storage(other),
            })?;
        tracing::info!(person = %person, "person umbenannt");
        Ok(())
    }

    /// Führt zwei Personen zusammen; die Quelle verschwindet.
    ///
    /// # Errors
    ///
    /// Liefert [`PersonError::SamePerson`], wenn beide Kennungen gleich sind,
    /// und [`PersonError::UnknownPerson`], wenn Ziel oder Quelle fehlen.
    pub fn merge(&self, target: PersonId, source: PersonId) -> Result<usize, PersonError> {
        if target == source {
            return Err(PersonError::SamePerson(target));
        }

        let moved = self
            .store
            .merge_persons(target, source)
            .map_err(|error| match error {
                StorageError::NotFound(message) => {
                    if message.contains(&source.to_string()) {
                        PersonError::UnknownPerson(source)
                    } else {
                        PersonError::UnknownPerson(target)
                    }
                }
                other => PersonError::Storage(other),
            })?;
        tracing::info!(target = %target, source = %source, moved, "personen zusammengeführt");
        Ok(moved)
    }

    /// Alle Personen mit ihren Zählern.
    ///
    /// # Errors
    ///
    /// Liefert [`PersonError::Storage`], wenn der Bestand nicht erreichbar ist.
    pub fn persons(&self) -> Result<Vec<StoredPerson>, PersonError> {
        Ok(self.store.persons()?)
    }
}
