//! Stabile Kennungen der Fachentitäten.
//!
//! Die Kennungen sind bewusst undurchsichtig: Sie tragen keine Bedeutung außer
//! ihrer Identität. Ein Wechsel von SQLite-Zeilen-IDs auf etwas anderes bleibt
//! damit eine Adapterfrage.

use std::fmt;

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
        #[serde(transparent)]
        pub struct $name(u64);

        impl $name {
            /// Kennung aus einem gespeicherten Wert.
            #[must_use]
            pub const fn new(value: u64) -> Self {
                Self(value)
            }

            /// Der gespeicherte Wert.
            #[must_use]
            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

id_type!(
    /// Kennung eines Fotos im Bestand.
    PhotoId
);
id_type!(
    /// Kennung einer erkannten Person.
    PersonId
);
id_type!(
    /// Kennung eines erkannten Gesichts.
    FaceId
);
id_type!(
    /// Kennung einer Gruppe ähnlicher Gesichter.
    ClusterId
);

#[cfg(test)]
mod tests {
    use super::*;

    // workspace-scaffold AC-2: Kennungen sind typgetrennt, damit Foto, Person
    // und Gesicht nicht verwechselt werden können.
    #[test]
    fn ids_keep_their_value() {
        let photo = PhotoId::new(7);
        assert_eq!(photo.get(), 7);
        assert_eq!(photo.to_string(), "7");
        assert_eq!(PersonId::new(7).get(), 7);
    }
}
