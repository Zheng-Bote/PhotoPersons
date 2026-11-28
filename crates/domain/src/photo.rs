//! Fotos als Fachentität.

use crate::error::DomainError;

/// Ein absoluter Pfad zu einer Bilddatei.
///
/// Der Kern verlangt einen absoluten Pfad: Ein relativer Pfad hängt vom
/// Arbeitsverzeichnis ab und wäre in der Datenbank nicht mehr deutbar.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PhotoPath(String);

impl PhotoPath {
    /// Legt einen Fotopfad an.
    ///
    /// # Errors
    ///
    /// Liefert [`DomainError::EmptyPhotoPath`] bei leerer Eingabe und
    /// [`DomainError::RelativePhotoPath`], wenn der Pfad nicht absolut ist.
    pub fn new(path: impl Into<String>) -> Result<Self, DomainError> {
        let path = path.into();
        if path.trim().is_empty() {
            return Err(DomainError::EmptyPhotoPath);
        }
        if !std::path::Path::new(&path).is_absolute() {
            return Err(DomainError::RelativePhotoPath(path));
        }
        Ok(Self(path))
    }

    /// Der Pfad als Zeichenkette.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for PhotoPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Eine SHA-256-Prüfsumme über den Dateiinhalt.
///
/// Sie dient der Duplikaterkennung und ist der Schlüssel, unter dem ein Foto
/// wiedergefunden wird — bewusst nicht der Pfad, weil derselbe Inhalt an
/// mehreren Stellen liegen kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sha256Digest([u8; 32]);

impl Sha256Digest {
    /// Liest eine Prüfsumme aus 64 hexadezimalen Zeichen.
    ///
    /// # Errors
    ///
    /// Liefert [`DomainError::InvalidDigest`], wenn die Eingabe keine 64
    /// hexadezimalen Zeichen enthält.
    pub fn from_hex(value: &str) -> Result<Self, DomainError> {
        if value.len() != 64 {
            return Err(DomainError::InvalidDigest(value.to_owned()));
        }
        let mut bytes = [0_u8; 32];
        for (index, chunk) in value.as_bytes().chunks_exact(2).enumerate() {
            let text = std::str::from_utf8(chunk)
                .map_err(|_| DomainError::InvalidDigest(value.to_owned()))?;
            bytes[index] = u8::from_str_radix(text, 16)
                .map_err(|_| DomainError::InvalidDigest(value.to_owned()))?;
        }
        Ok(Self(bytes))
    }

    /// Die Rohbytes der Prüfsumme.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Die Prüfsumme als 64 hexadezimale Zeichen.
    #[must_use]
    pub fn to_hex(self) -> String {
        use std::fmt::Write as _;
        self.0
            .iter()
            .fold(String::with_capacity(64), |mut acc, byte| {
                let _ = write!(acc, "{byte:02x}");
                acc
            })
    }
}

impl std::fmt::Display for Sha256Digest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// Ein Foto im Bestand.
///
/// Der Bestand führt Bilder über ihre Prüfsumme; ein Pfad ist eine
/// Fundstelle. Beides getrennt zu halten ist die Voraussetzung dafür, dass
/// dieselbe Datei unter mehreren Pfaden nur einmal gezählt wird.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoRecord {
    digest: Sha256Digest,
    size_bytes: u64,
}

impl PhotoRecord {
    /// Legt einen Fotoeintrag an.
    #[must_use]
    pub const fn new(digest: Sha256Digest, size_bytes: u64) -> Self {
        Self { digest, size_bytes }
    }

    /// Inhaltliche Prüfsumme.
    #[must_use]
    pub const fn digest(&self) -> Sha256Digest {
        self.digest
    }

    /// Dateigröße in Bytes.
    #[must_use]
    pub const fn size_bytes(&self) -> u64 {
        self.size_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // workspace-scaffold AC-2: Pfade und Prüfsummen werden im Kern validiert.
    #[test]
    fn relative_path_is_rejected() {
        assert_eq!(
            PhotoPath::new("Bilder/urlaub.jpg"),
            Err(DomainError::RelativePhotoPath("Bilder/urlaub.jpg".into()))
        );
        assert_eq!(PhotoPath::new("  "), Err(DomainError::EmptyPhotoPath));
        assert!(PhotoPath::new("/Users/beispiel/Bilder/urlaub.jpg").is_ok());
    }

    // workspace-scaffold AC-2: Eine Prüfsumme muss aus 64 Hexadezimalzeichen
    // bestehen; fehlerhafte Werte kommen nicht in den Bestand.
    #[test]
    fn digest_round_trips_through_hex() {
        let hex = "0".repeat(64);
        let digest = Sha256Digest::from_hex(&hex).expect("gültige Prüfsumme");
        assert_eq!(digest.to_hex(), hex);
        assert_eq!(digest.as_bytes().len(), 32);

        assert!(Sha256Digest::from_hex("abc").is_err());
        assert!(Sha256Digest::from_hex(&"z".repeat(64)).is_err());
    }
}
