//! Personen: benannte Gruppen von Gesichtern.
//!
//! Eine Person entsteht, indem eine Gruppe benannt wird. Sie ist die dauerhafte
//! Seite des Bestands: Während Gruppen bei jedem Clustering-Lauf neu entstehen
//! und neue Kennungen bekommen, bleibt die Person mit ihrem Namen und ihren
//! Gesichtern bestehen.
//!
//! **Namen werden exakt verglichen.** „Anna" und „anna" sind zwei Personen.
//! Eine Normalisierung würde beim ersten Tippfehler zwei Personen stillschweigend
//! verschmelzen — und ein Zusammenführen ist nicht umkehrbar. Wer Schreibweisen
//! vereinheitlichen will, entscheidet das ausdrücklich, nicht als Nebenwirkung.

use crate::error::DomainError;
use crate::ids::{FaceId, PersonId};
use std::fmt;

/// Ein gültiger Personenname.
///
/// Der Typ lässt nur Namen zu, die nicht leer sind und nicht nur aus Leerraum
/// bestehen. Er trimmt **nicht** still: Ein Name mit führendem Leerzeichen
/// bleibt so, wie er eingegeben wurde — sonst wäre unklar, was gespeichert ist.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(transparent)]
pub struct PersonName(String);

impl PersonName {
    /// Prüft und übernimmt einen Namen.
    ///
    /// # Errors
    ///
    /// Liefert [`DomainError::EmptyPersonName`], wenn der Name leer ist oder nur
    /// aus Leerraum besteht.
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        if value.trim().is_empty() {
            return Err(DomainError::EmptyPersonName);
        }
        Ok(Self(value.to_owned()))
    }

    /// Der Name, wie er gespeichert wird.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PersonName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Eine gespeicherte Person mit ihren Zählern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPerson {
    /// Kennung der Person.
    pub id: PersonId,
    /// Ihr Name.
    pub name: PersonName,
    /// Gesichter, die zu ihr gehören.
    pub faces: Vec<FaceId>,
    /// Fotos, auf denen diese Gesichter liegen.
    pub photos: u64,
}

impl StoredPerson {
    /// Anzahl der Gesichter.
    #[must_use]
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // person-assignment AC-2: Ein leerer oder nur aus Leerraum bestehender Name
    // wird abgelehnt, statt als Person angelegt zu werden.
    #[test]
    fn blank_name_is_rejected() {
        assert_eq!(PersonName::parse(""), Err(DomainError::EmptyPersonName));
        assert_eq!(PersonName::parse("   "), Err(DomainError::EmptyPersonName));
        assert_eq!(
            PersonName::parse("\t\n "),
            Err(DomainError::EmptyPersonName)
        );
    }

    // person-assignment AC-2: Ein Name mit Inhalt wird übernommen; Leerraum am
    // Rand wird nicht still entfernt, damit gespeichert ist, was eingegeben war.
    #[test]
    fn name_is_kept_as_given() {
        let name = PersonName::parse(" Anna ").expect("Name");
        assert_eq!(name.as_str(), " Anna ");
        assert_eq!(name.to_string(), " Anna ");
    }

    // person-assignment AC-3: Namen werden exakt verglichen. Schreibweisen sind
    // verschiedene Personen, bis jemand sie ausdrücklich zusammenführt.
    #[test]
    fn names_compare_exactly() {
        let anna = PersonName::parse("Anna").expect("Name");
        let anna_lower = PersonName::parse("anna").expect("Name");
        assert_ne!(anna, anna_lower);
        assert_eq!(anna, PersonName::parse("Anna").expect("Name"));
    }
}
