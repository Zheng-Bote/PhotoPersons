//! Wertobjekte des Bildraums.

use crate::error::DomainError;

/// Ein achsenparalleles Rechteck im Pixelraster eines Fotos.
///
/// Nullbreite oder -höhe wird abgelehnt: Ein Gesicht ohne Fläche ist entweder
/// ein Fehler des Detektors oder ein Fehler beim Zuschneiden, aber kein
/// gültiges Ergebnis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceBox {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl FaceBox {
    /// Legt einen Gesichtsbereich an.
    ///
    /// # Errors
    ///
    /// Liefert [`DomainError::EmptyFaceBox`], wenn Breite oder Höhe null ist.
    pub fn new(x: u32, y: u32, width: u32, height: u32) -> Result<Self, DomainError> {
        if width == 0 || height == 0 {
            return Err(DomainError::EmptyFaceBox);
        }
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }

    /// Linke Kante in Pixeln.
    #[must_use]
    pub const fn x(self) -> u32 {
        self.x
    }

    /// Obere Kante in Pixeln.
    #[must_use]
    pub const fn y(self) -> u32 {
        self.y
    }

    /// Breite in Pixeln.
    #[must_use]
    pub const fn width(self) -> u32 {
        self.width
    }

    /// Höhe in Pixeln.
    #[must_use]
    pub const fn height(self) -> u32 {
        self.height
    }

    /// Fläche in Pixeln.
    #[must_use]
    pub const fn area(self) -> u64 {
        self.width as u64 * self.height as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // workspace-scaffold AC-1: Der Fachkern baut und seine Tests laufen.
    #[test]
    fn area_multiplies_dimensions() {
        let area = FaceBox::new(10, 20, 5, 4).map(FaceBox::area);
        assert_eq!(area, Ok(20));
    }

    // workspace-scaffold AC-2: Wertobjekte validieren im Kern, ohne Adapter.
    #[test]
    fn empty_dimension_is_rejected() {
        assert_eq!(FaceBox::new(0, 0, 0, 10), Err(DomainError::EmptyFaceBox));
        assert_eq!(FaceBox::new(0, 0, 10, 0), Err(DomainError::EmptyFaceBox));
    }
}
