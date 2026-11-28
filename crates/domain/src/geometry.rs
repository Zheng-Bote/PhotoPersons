//! Wertobjekte des Bildraums.

use crate::error::DomainError;

/// Ein Punkt im Bildraster, mit Nachkommastellen.
///
/// Landmarken liegen zwischen Pixeln; ein Runden auf ganze Pixel würde die
/// Ausrichtung um bis zu einen halben Pixel verschieben — bei 112 Pixeln
/// Zielgröße ist das sichtbar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landmark {
    /// Waagerechte Lage in Pixeln.
    pub x: f32,
    /// Senkrechte Lage in Pixeln.
    pub y: f32,
}

impl Landmark {
    /// Legt einen Punkt an.
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Die fünf Landmarken eines Gesichts.
///
/// Reihenfolge wie in der ArcFace-Vorlage: linkes Auge, rechtes Auge, Nase,
/// linker Mundwinkel, rechter Mundwinkel. Die Reihenfolge ist bindend; sie
/// kommt von RetinaFace und wird von der Ausrichtung erwartet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landmarks {
    /// Die fünf Punkte in fester Reihenfolge.
    pub points: [Landmark; 5],
}

impl Landmarks {
    /// Legt die fünf Punkte an.
    #[must_use]
    pub const fn new(points: [Landmark; 5]) -> Self {
        Self { points }
    }

    /// Die Punkte als flache Folge `[x0, y0, x1, y1, …]`.
    #[must_use]
    pub fn to_flat(self) -> [f32; 10] {
        let mut flat = [0.0_f32; 10];
        for (index, point) in self.points.iter().enumerate() {
            flat[index * 2] = point.x;
            flat[index * 2 + 1] = point.y;
        }
        flat
    }

    /// Baut die Punkte aus einer flachen Folge `[x0, y0, …]`.
    ///
    /// # Errors
    ///
    /// Liefert [`DomainError::InvalidLandmarks`], wenn ein Wert nicht endlich
    /// ist — eine Landmarke im Nichts ist kein Punkt, sondern ein Fehler des
    /// Detektors.
    pub fn from_flat(flat: &[f32]) -> Result<Option<Self>, DomainError> {
        if flat.len() != 10 {
            return Ok(None);
        }
        if flat.iter().any(|value| !value.is_finite()) {
            return Err(DomainError::InvalidLandmarks);
        }
        let points =
            std::array::from_fn(|index| Landmark::new(flat[index * 2], flat[index * 2 + 1]));
        Ok(Some(Self { points }))
    }
}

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
