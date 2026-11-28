//! Ausrichtung eines Gesichts auf die ArcFace-Vorlage.
//!
//! ArcFace wurde auf 112×112-Ausschnitten trainiert, in denen Augen, Nase und
//! Mundwinkel an festen Stellen liegen. Wer stattdessen das Rechteck des
//! Detektors skaliert, bekommt einen Vektor, der plausibel aussieht und nichts
//! bedeutet: Ein Vektor hat keine sichtbare Skala, an der man den Fehler
//! erkennt — erst beim Vergleichen fällt auf, dass ähnliche Gesichter weit
//! auseinanderliegen.
//!
//! Die Abbildung ist eine Ähnlichkeitstransformation (Verschiebung, Drehung,
//! gleichmäßige Skalierung). Sie hat in zwei Dimensionen eine geschlossene
//! Lösung über komplexe Zahlen, deshalb braucht es hier keine Singulärwert­zerlegung:
//!
//! ```text
//! c = Σ conj(aᵢ) · bᵢ / Σ |aᵢ|²      mit aᵢ = quelleᵢ − mittel_quelle, bᵢ = zielᵢ − mittel_ziel
//! ```
//!
//! `|c|` ist der Faktor, `arg(c)` die Drehung. Ein Spiegelbild ist damit
//! ausgeschlossen — für Gesichter ist das richtig, aber es bedeutet auch, dass
//! eine verwechselte Landmarken-Reihenfolge nicht als Spiegelung durchgeht,
//! sondern als schlechte Anpassung auffällt.

// Bildmaße sind ganzzahlig, die Rechnung ist es nicht. Die Umrechnung nach
// f32 ist bewusst und durch die Bildgröße begrenzt.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use photopersons_domain::{Landmark, Landmarks, VisionError};

use crate::decode::DecodedImage;

/// Kantenlänge der ArcFace-Vorlage.
pub const TEMPLATE_SIZE: u32 = 112;

/// Die fünf Zielpunkte der ArcFace-Vorlage in einem 112×112-Bild.
///
/// Reihenfolge: linkes Auge, rechtes Auge, Nase, linker Mundwinkel, rechter
/// Mundwinkel. Diese Werte sind die Referenz aus `deepinsight/insightface` und
/// in vielen Implementierungen identisch.
pub const ARCFACE_TEMPLATE: [Landmark; 5] = [
    Landmark::new(38.2946, 51.6963),
    Landmark::new(73.5318, 51.5014),
    Landmark::new(56.0252, 71.7366),
    Landmark::new(41.5493, 92.3655),
    Landmark::new(70.7299, 92.2041),
];

/// Eine Ähnlichkeitstransformation in der Ebene, dargestellt als komplexe Zahl.
///
/// `ziel = faktor · quelle + verschiebung`, wobei `faktor` Skalierung und
/// Drehung zugleich trägt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Similarity {
    /// Skalierung und Drehung als komplexe Zahl.
    factor_re: f32,
    factor_im: f32,
    /// Verschiebung nach der Skalierung.
    offset_x: f32,
    offset_y: f32,
}

impl Similarity {
    /// Der Skalierungsfaktor.
    #[must_use]
    pub fn scale(self) -> f32 {
        self.factor_re.hypot(self.factor_im)
    }

    /// Die Drehung im Bogenmaß.
    #[must_use]
    pub fn rotation(self) -> f32 {
        self.factor_im.atan2(self.factor_re)
    }

    /// Bildet einen Punkt ab.
    #[must_use]
    pub fn apply(self, point: Landmark) -> Landmark {
        Landmark::new(
            self.factor_re * point.x - self.factor_im * point.y + self.offset_x,
            self.factor_im * point.x + self.factor_re * point.y + self.offset_y,
        )
    }

    /// Bildet einen Punkt der Zielseite auf die Quellseite ab.
    ///
    /// Das ist die Richtung, die beim Verzerren gebraucht wird: Für jeden
    /// Zielpixel fragt man, woher er kommt.
    #[must_use]
    pub fn apply_inverse(self, point: Landmark) -> Landmark {
        let norm = self.factor_re * self.factor_re + self.factor_im * self.factor_im;
        let dx = point.x - self.offset_x;
        let dy = point.y - self.offset_y;
        Landmark::new(
            (self.factor_re * dx + self.factor_im * dy) / norm,
            (-self.factor_im * dx + self.factor_re * dy) / norm,
        )
    }

    /// Schätzt die Transformation, die `source` auf `target` abbildet.
    ///
    /// # Errors
    ///
    /// Liefert [`VisionError::Inference`], wenn die Quellpunkte zusammenfallen:
    /// Dann gibt es keine Skalierung und keine Drehung, die etwas aussagt.
    pub fn estimate(source: &[Landmark; 5], target: &[Landmark; 5]) -> Result<Self, VisionError> {
        let (source_mid, target_mid) = (centroid(source), centroid(target));

        let mut numerator_re = 0.0_f32;
        let mut numerator_im = 0.0_f32;
        let mut denominator = 0.0_f32;

        for (from, to) in source.iter().zip(target.iter()) {
            let ax = from.x - source_mid.x;
            let ay = from.y - source_mid.y;
            let bx = to.x - target_mid.x;
            let by = to.y - target_mid.y;

            // conj(a) · b = (ax − i·ay)(bx + i·by)
            numerator_re += ax * bx + ay * by;
            numerator_im += ax * by - ay * bx;
            denominator += ax * ax + ay * ay;
        }

        if denominator <= f32::EPSILON {
            return Err(VisionError::Inference(
                "Die Landmarken fallen zusammen; eine Ausrichtung ist nicht bestimmbar.".to_owned(),
            ));
        }

        let factor_re = numerator_re / denominator;
        let factor_im = numerator_im / denominator;

        let transform = Self {
            factor_re,
            factor_im,
            offset_x: target_mid.x - (factor_re * source_mid.x - factor_im * source_mid.y),
            offset_y: target_mid.y - (factor_im * source_mid.x + factor_re * source_mid.y),
        };

        if !transform.scale().is_finite() || transform.scale() <= f32::EPSILON {
            return Err(VisionError::Inference(
                "Die Ausrichtung ergibt einen Faktor von null.".to_owned(),
            ));
        }

        Ok(transform)
    }

    /// Die Transformation vom Bild auf die Vorlage.
    ///
    /// # Errors
    ///
    /// Liefert weiter, was [`Similarity::estimate`] liefert.
    pub fn to_template(landmarks: Landmarks) -> Result<Self, VisionError> {
        let mut target = [Landmark::new(0.0, 0.0); 5];
        target.copy_from_slice(&ARCFACE_TEMPLATE);
        Self::estimate(&landmarks.points, &target)
    }
}

fn centroid(points: &[Landmark; 5]) -> Landmark {
    let sum_x: f32 = points.iter().map(|point| point.x).sum();
    let sum_y: f32 = points.iter().map(|point| point.y).sum();
    Landmark::new(sum_x / 5.0, sum_y / 5.0)
}

/// Schneidet ein ausgerichtetes Gesicht in Vorlagengröße aus.
///
/// Für jeden Zielpixel wird über die inverse Transformation die Quelle
/// bestimmt und bilinear abgetastet. Das Ergebnis ist ein eigenständiges Bild:
/// der Ausschnitt, den das Modell erwartet.
///
/// `target_size` ist normalerweise [`TEMPLATE_SIZE`]; abweichende Größen
/// entstehen durch Skalierung der Transformation, damit die Vorlage im
/// Zielbild dieselbe relative Lage hat.
///
/// # Errors
///
/// Liefert [`VisionError::Inference`], wenn die Transformation nicht umkehrbar
/// ist oder das Bild keine Fläche hat.
pub fn crop_aligned(
    image: &DecodedImage,
    transform: Similarity,
    target_size: u32,
) -> Result<DecodedImage, VisionError> {
    if target_size == 0 || image.width() == 0 || image.height() == 0 {
        return Err(VisionError::Inference(
            "Bild und Zielgröße müssen größer als null sein.".to_owned(),
        ));
    }

    // Die Vorlage gilt für 112 Pixel; für andere Größen wird sie mitskaliert.
    let scale = target_size as f32 / TEMPLATE_SIZE as f32;

    let mut pixels = Vec::with_capacity((target_size as usize) * (target_size as usize) * 3);
    for row in 0..target_size {
        for column in 0..target_size {
            // Zielpunkt in Vorlagenkoordinaten, dann zurück ins Bild.
            let target = Landmark::new((column as f32 + 0.5) / scale, (row as f32 + 0.5) / scale);
            let source = transform.apply_inverse(target);
            pixels.extend_from_slice(&sample_bilinear(image, source));
        }
    }

    DecodedImage::new(target_size, target_size, pixels)
}

/// Bilineare Abtastung eines Bildes an einer beliebigen Stelle.
///
/// Punkte außerhalb des Bildes werden auf den Rand gezogen: Ein schwarzer Rand
/// würde Kanten erzeugen, die das Modell als Merkmal liest.
fn sample_bilinear(image: &DecodedImage, point: Landmark) -> [u8; 3] {
    let max_x = image.width() as f32 - 1.0;
    let max_y = image.height() as f32 - 1.0;
    let x = point.x.clamp(0.0, max_x);
    let y = point.y.clamp(0.0, max_y);

    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;

    let left = x0 as u32;
    let left_next = (left + 1).min(image.width() - 1);
    let top = y0 as u32;
    let top_next = (top + 1).min(image.height() - 1);

    let p00 = image.pixel(left, top);
    let p10 = image.pixel(left_next, top);
    let p01 = image.pixel(left, top_next);
    let p11 = image.pixel(left_next, top_next);

    std::array::from_fn(|channel| {
        let top_value = f32::from(p00[channel]) * (1.0 - fx) + f32::from(p10[channel]) * fx;
        let bottom_value = f32::from(p01[channel]) * (1.0 - fx) + f32::from(p11[channel]) * fx;
        let value = top_value * (1.0 - fy) + bottom_value * fy;
        value.round().clamp(0.0, 255.0) as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template() -> [Landmark; 5] {
        ARCFACE_TEMPLATE
    }

    // face-embedding AC-2: Eine reine Verschiebung wird exakt gefunden und
    // macht die Rückprojektion punktgenau.
    #[test]
    fn translation_is_recovered() {
        let source: [Landmark; 5] = std::array::from_fn(|index| {
            Landmark::new(template()[index].x + 40.0, template()[index].y - 12.0)
        });

        let transform = Similarity::estimate(&source, &template()).expect("Transformation");
        assert!((transform.scale() - 1.0).abs() < 1e-4);
        assert!(transform.rotation().abs() < 1e-4);

        for (from, to) in source.iter().zip(template().iter()) {
            let mapped = transform.apply(*from);
            assert!((mapped.x - to.x).abs() < 1e-2, "{mapped:?}");
            assert!((mapped.y - to.y).abs() < 1e-2, "{mapped:?}");
        }
    }

    // face-embedding AC-2: Skalierung und Drehung werden gemeinsam gefunden;
    // die Rückprojektion bleibt innerhalb eines Pixels.
    #[test]
    fn scale_and_rotation_are_recovered() {
        let angle: f32 = 0.35;
        let factor = 0.4_f32;
        let (cos, sin) = (angle.cos(), angle.sin());

        // Quelle ist die Vorlage, verkleinert, gedreht und verschoben — also
        // wie ein kleines, schiefes Gesicht im Bild.
        let source: [Landmark; 5] = std::array::from_fn(|index| {
            let x = template()[index].x - 56.0;
            let y = template()[index].y - 56.0;
            Landmark::new(
                factor * (cos * x - sin * y) + 300.0,
                factor * (sin * x + cos * y) + 200.0,
            )
        });

        let transform = Similarity::estimate(&source, &template()).expect("Transformation");
        assert!(
            (transform.scale() - 1.0 / factor).abs() < 1e-3,
            "{}",
            transform.scale()
        );
        assert!(
            (transform.rotation() + angle).abs() < 1e-3,
            "{}",
            transform.rotation()
        );

        for (from, to) in source.iter().zip(template().iter()) {
            let mapped = transform.apply(*from);
            assert!((mapped.x - to.x).abs() < 1.0, "{mapped:?}");
            assert!((mapped.y - to.y).abs() < 1.0, "{mapped:?}");
        }
    }

    // face-embedding AC-2: Hin- und Rückrichtung sind zueinander invers.
    #[test]
    fn inverse_matches_forward() {
        let source = [
            Landmark::new(10.0, 12.0),
            Landmark::new(40.0, 9.0),
            Landmark::new(26.0, 30.0),
            Landmark::new(14.0, 48.0),
            Landmark::new(38.0, 50.0),
        ];
        let transform = Similarity::estimate(&source, &template()).expect("Transformation");

        for point in source {
            let forward = transform.apply(point);
            let back = transform.apply_inverse(forward);
            assert!((back.x - point.x).abs() < 1e-2, "{back:?}");
            assert!((back.y - point.y).abs() < 1e-2, "{back:?}");
        }
    }

    // face-embedding AC-2: Zusammenfallende Punkte ergeben keine Transformation,
    // sondern einen Fehler — eine Division durch null wäre sonst still.
    #[test]
    fn degenerate_landmarks_are_rejected() {
        let same = [Landmark::new(5.0, 5.0); 5];
        assert!(Similarity::estimate(&same, &template()).is_err());
    }

    // face-embedding AC-3: Der Zuschnitt hat Vorlagengröße, und ein
    // einfarbiges Bild bleibt an derselben Stelle farbtreu.
    #[test]
    fn crop_has_template_size_and_keeps_colour() {
        let pixels: Vec<u8> = (0..64 * 64).flat_map(|_| [10_u8, 120, 200]).collect();
        let image = DecodedImage::new(64, 64, pixels).expect("Bild");

        let landmarks = Landmarks::new(template());
        let transform = Similarity::to_template(landmarks).expect("Transformation");
        let crop = crop_aligned(&image, transform, TEMPLATE_SIZE).expect("Zuschnitt");

        assert_eq!(crop.width(), TEMPLATE_SIZE);
        assert_eq!(crop.height(), TEMPLATE_SIZE);
        for (x, y) in [(0, 0), (55, 55), (111, 111)] {
            assert_eq!(crop.pixel(x, y), [10, 120, 200]);
        }
    }

    // face-embedding AC-3: Ein Muster mit unterscheidbaren Quadranten landet
    // nach der Ausrichtung dort, wo die Vorlage es erwartet.
    #[test]
    fn crop_positions_the_face_on_the_template() {
        // Bild 224×224, linke Hälfte rot, rechte Hälfte blau: Nach der
        // Ausrichtung muss der Nasenpunkt im Zielbild auf der Grenze liegen.
        let size = 224_u32;
        let mut pixels = Vec::with_capacity((size * size * 3) as usize);
        for _row in 0..size {
            for column in 0..size {
                if column < size / 2 {
                    pixels.extend_from_slice(&[255, 0, 0]);
                } else {
                    pixels.extend_from_slice(&[0, 0, 255]);
                }
            }
        }
        let image = DecodedImage::new(size, size, pixels).expect("Bild");

        // Landmarken so gelegt, dass die Vorlage auf das Bild passt: Faktor 2,
        // Verschiebung 0.
        let source: [Landmark; 5] = std::array::from_fn(|index| {
            Landmark::new(template()[index].x * 2.0, template()[index].y * 2.0)
        });
        let transform = Similarity::estimate(&source, &template()).expect("Transformation");
        let crop = crop_aligned(&image, transform, TEMPLATE_SIZE).expect("Zuschnitt");

        // Der Nasenpunkt liegt bei x = 56; links davon rot, rechts blau.
        assert_eq!(crop.pixel(40, 71), [255, 0, 0]);
        assert_eq!(crop.pixel(72, 71), [0, 0, 255]);
    }
}
