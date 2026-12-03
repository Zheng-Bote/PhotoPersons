//! Vorverarbeitung: Letterbox, Normalisierung, NCHW-Tensor.
//!
//! Ein Bild wird seitenverhältnistreu in die Modellgröße gelegt und mit einem
//! Rand aufgefüllt. Verzerren wäre billiger, würde aber Gesichter verformen und
//! die Erkennung verschlechtern.
//!
//! Die Umrechnung ist der wichtigste Teil: Jede Box, die das Modell liefert,
//! liegt im Koordinatensystem des Tensors. Ohne die exakte Rückrechnung landen
//! Gesichter an der falschen Stelle im Bild — und zwar unauffällig, weil die
//! Zahlen plausibel aussehen.

// Bildkoordinaten sind f32, Bildmaße u32. Die Umrechnungen sind bewusst und
// durch die Bildgröße begrenzt; die Cast-Lints würden hier nur Rauschen
// erzeugen, ohne einen Fehler zu zeigen.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use crate::decode::DecodedImage;
use photopersons_domain::{FaceBox, VisionError};

/// In welcher Reihenfolge die Farbkanäle an das Modell gehen.
///
/// Die Referenzfamilie liest mit OpenCV und rechnet deshalb in BGR; andere
/// Exporte erwarten RGB. Die Reihenfolge gehört zum Modell, nicht zum Code —
/// deshalb ist sie Konfiguration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelOrder {
    /// Rot, Grün, Blau.
    Rgb,
    /// Blau, Grün, Rot.
    Bgr,
}

impl ChannelOrder {
    /// Bildet den Zielkanal auf den Quellkanal eines RGB-Pixels ab.
    #[must_use]
    pub const fn source_channel(self, target: usize) -> usize {
        match (self, target) {
            (Self::Rgb, index) => index,
            // BGR: Zielkanal 0 kommt aus Rot (Quellindex 0), Zielkanal 2 aus
            // Blau (Quellindex 2) — die Reihenfolge wird also gespiegelt.
            (Self::Bgr, 0) => 2,
            (Self::Bgr, 1) => 1,
            (Self::Bgr, _) => 0,
        }
    }
}

impl std::fmt::Display for ChannelOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rgb => f.write_str("rgb"),
            Self::Bgr => f.write_str("bgr"),
        }
    }
}

/// Wie ein Bild auf die Modellgröße gebracht wird.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Letterbox {
    /// Verkleinerungs- oder Vergrößerungsfaktor.
    scale: f32,
    /// Rand links in Modellpixeln.
    pad_x: f32,
    /// Rand oben in Modellpixeln.
    pad_y: f32,
    /// Kantenlänge des Modells.
    size: u32,
}

impl Letterbox {
    /// Der verwendete Faktor.
    #[must_use]
    pub const fn scale(self) -> f32 {
        self.scale
    }

    /// Der linke Rand in Modellpixeln.
    #[must_use]
    pub const fn pad_x(self) -> f32 {
        self.pad_x
    }

    /// Der obere Rand in Modellpixeln.
    #[must_use]
    pub const fn pad_y(self) -> f32 {
        self.pad_y
    }

    /// Die Modellgröße.
    #[must_use]
    pub const fn size(self) -> u32 {
        self.size
    }

    /// Rechnet einen Punkt aus Modellkoordinaten in Bildkoordinaten um.
    ///
    /// Punkte werden auf das Bild begrenzt: Eine Landmarke außerhalb wäre kein
    /// Messwert, sondern ein Artefakt des Auffüllrands.
    #[must_use]
    pub fn point_to_image(
        self,
        point: photopersons_domain::Landmark,
        width: u32,
        height: u32,
    ) -> photopersons_domain::Landmark {
        let max_x = (width as f32 - 1.0).max(0.0);
        let max_y = (height as f32 - 1.0).max(0.0);
        let x = (point.x - self.pad_x) / self.scale;
        let y = (point.y - self.pad_y) / self.scale;
        photopersons_domain::Landmark::new(
            if x.is_finite() {
                x.clamp(0.0, max_x)
            } else {
                0.0
            },
            if y.is_finite() {
                y.clamp(0.0, max_y)
            } else {
                0.0
            },
        )
    }

    /// Rechnet eine Box aus Modellkoordinaten in Bildkoordinaten um und
    /// schneidet sie am Bildrand ab.
    ///
    /// # Errors
    ///
    /// Liefert [`VisionError::Inference`], wenn die Box nach der Umrechnung
    /// keine Fläche mehr hat — etwa weil sie vollständig im Auffüllrand lag —
    /// oder nicht-endliche Koordinaten enthält.
    pub fn to_image(self, area: ModelBox, width: u32, height: u32) -> Result<FaceBox, VisionError> {
        if !area.x.is_finite()
            || !area.y.is_finite()
            || !area.width.is_finite()
            || !area.height.is_finite()
            || !self.scale.is_finite()
            || self.scale <= 0.0
        {
            return Err(VisionError::Inference(
                "Die Box enthält nicht-endliche Koordinaten.".to_owned(),
            ));
        }

        let left = (area.x - self.pad_x) / self.scale;
        let top = (area.y - self.pad_y) / self.scale;
        let right = (area.x + area.width - self.pad_x) / self.scale;
        let bottom = (area.y + area.height - self.pad_y) / self.scale;

        if !left.is_finite() || !top.is_finite() || !right.is_finite() || !bottom.is_finite() {
            return Err(VisionError::Inference(
                "Die umgerechnete Box ist nicht endlich.".to_owned(),
            ));
        }

        let left = left.max(0.0);
        let top = top.max(0.0);
        let right = right.min(width as f32);
        let bottom = bottom.min(height as f32);

        if right - left < 1.0 || bottom - top < 1.0 {
            return Err(VisionError::Inference(
                "Die Box liegt nach der Umrechnung außerhalb des Bildes.".to_owned(),
            ));
        }

        FaceBox::new(
            left.round() as u32,
            top.round() as u32,
            (right - left).round().max(1.0) as u32,
            (bottom - top).round().max(1.0) as u32,
        )
        .map_err(|error| VisionError::Inference(error.to_string()))
    }
}

/// Eine Box in Modellkoordinaten.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelBox {
    /// Linke Kante.
    pub x: f32,
    /// Obere Kante.
    pub y: f32,
    /// Breite.
    pub width: f32,
    /// Höhe.
    pub height: f32,
}

impl ModelBox {
    /// Legt eine Box an.
    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Fläche.
    #[must_use]
    pub fn area(self) -> f32 {
        self.width.max(0.0) * self.height.max(0.0)
    }

    /// Schnittfläche mit einer anderen Box.
    #[must_use]
    pub fn intersection(self, other: Self) -> f32 {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        (right - left).max(0.0) * (bottom - top).max(0.0)
    }

    /// Verhältnis von Schnitt- zu Vereinigungsfläche.
    #[must_use]
    pub fn iou(self, other: Self) -> f32 {
        let intersection = self.intersection(other);
        let union = self.area() + other.area() - intersection;
        if union <= 0.0 {
            0.0
        } else {
            intersection / union
        }
    }
}

/// Ein normalisiertes Bild als NCHW-Tensor.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelInput {
    /// Kantenlänge, die das Modell erwartet.
    pub size: u32,
    /// Werte in der Reihenfolge Kanal, Zeile, Spalte.
    pub values: Vec<f32>,
    /// Die Umrechnung zurück ins Bild.
    pub letterbox: Letterbox,
}

/// Bringt ein Bild auf die Modellgröße.
///
/// # Errors
///
/// Liefert [`VisionError::Inference`] bei einer Modellgröße von null oder einem
/// Bild ohne Fläche.
pub fn prepare(
    image: &DecodedImage,
    size: u32,
    mean: [f32; 3],
    std: [f32; 3],
    order: ChannelOrder,
) -> Result<ModelInput, VisionError> {
    if size == 0 || image.width() == 0 || image.height() == 0 {
        return Err(VisionError::Inference(
            "Modellgröße und Bildmaße müssen größer als null sein.".to_owned(),
        ));
    }

    let scale = (size as f32 / image.width() as f32).min(size as f32 / image.height() as f32);
    let scaled_width = (image.width() as f32 * scale).round().max(1.0);
    let scaled_height = (image.height() as f32 * scale).round().max(1.0);
    let pad_x = ((size as f32 - scaled_width) / 2.0).floor().max(0.0);
    let pad_y = ((size as f32 - scaled_height) / 2.0).floor().max(0.0);

    let letterbox = Letterbox {
        scale,
        pad_x,
        pad_y,
        size,
    };

    let mut values = vec![0.0_f32; (size as usize) * (size as usize) * 3];
    let width = size as usize;
    let height = size as usize;

    for row in 0..scaled_height as usize {
        for column in 0..scaled_width as usize {
            let target_x = pad_x as usize + column;
            let target_y = pad_y as usize + row;
            if target_x >= width || target_y >= height {
                continue;
            }

            // Nächster Nachbar: schnell, deterministisch und ohne zusätzliche
            // Abhängigkeit. Für Erkennung mit 640 Pixeln Kantenlänge reicht das;
            // die Detektoren sind gegen Skalierung trainiert.
            let source_x = ((column as f32 + 0.5) / scale).floor() as usize;
            let source_y = ((row as f32 + 0.5) / scale).floor() as usize;
            let source_x = source_x.min(image.width() as usize - 1);
            let source_y = source_y.min(image.height() as usize - 1);
            let pixel = image.pixel(source_x as u32, source_y as u32);

            for channel in 0..3 {
                // Der Mittelwert ist in der Zielreihenfolge angegeben, also
                // passend zum Modell; der Pixel liegt in RGB vor.
                let raw = f32::from(pixel[order.source_channel(channel)]);
                let normalized = (raw - mean[channel]) / std[channel];
                values[channel * width * height + target_y * width + target_x] = normalized;
            }
        }
    }

    Ok(ModelInput {
        size,
        values,
        letterbox,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, color: [u8; 3]) -> DecodedImage {
        let mut pixels = Vec::with_capacity((width * height * 3) as usize);
        for _ in 0..(width * height) {
            pixels.extend_from_slice(&color);
        }
        DecodedImage::new(width, height, pixels).expect("Bild")
    }

    // face-detection AC-2: Ein Querformat wird seitenverhältnistreu
    // eingepasst; der Rand verteilt sich oben und unten.
    #[test]
    fn letterbox_keeps_aspect_ratio() {
        let image = solid(64, 32, [255, 0, 0]);
        let input =
            prepare(&image, 32, [0.0; 3], [1.0; 3], ChannelOrder::Rgb).expect("Vorverarbeitung");

        assert_eq!(input.size, 32);
        assert!((input.letterbox.scale() - 0.5).abs() < 1e-6);
        assert!((input.letterbox.pad_x() - 0.0).abs() < 1e-6);
        assert!((input.letterbox.pad_y() - 8.0).abs() < 1e-6);
        assert_eq!(input.values.len(), 32 * 32 * 3);

        // Der Rand bleibt bei null, der Inhalt trägt das Bild.
        let channel_size = 32 * 32;
        assert_eq!(input.values[0], 0.0, "Rand oben muss aufgefüllt sein");
        assert_eq!(
            input.values[8 * 32 + 16],
            255.0,
            "Inhalt muss im zweiten Kanal-Raster liegen"
        );
        assert_eq!(input.values[channel_size + 8 * 32 + 16], 0.0);
    }

    // face-detection AC-2: Die Rückrechnung macht die Skalierung exakt
    // umkehrbar.
    #[test]
    fn letterbox_round_trips_coordinates() {
        let image = solid(64, 32, [0, 0, 0]);
        let input =
            prepare(&image, 32, [0.0; 3], [1.0; 3], ChannelOrder::Rgb).expect("Vorverarbeitung");
        let letterbox = input.letterbox;

        // Eine Box, die im Modell (4, 12) beginnt und 8x8 groß ist, liegt im
        // Bild bei x = (4-0)/0.5 = 8 und y = (12-8)/0.5 = 8.
        let area = ModelBox::new(4.0, 12.0, 8.0, 8.0);
        let converted = letterbox.to_image(area, 64, 32).expect("Umrechnung");
        assert_eq!(converted.x(), 8);
        assert_eq!(converted.y(), 8);
        assert_eq!(converted.width(), 16);
        assert_eq!(converted.height(), 16);
    }

    // face-detection AC-2: Eine Box, die nur im Auffüllrand liegt, wird
    // abgelehnt statt auf einen Punkt zusammenzufallen.
    #[test]
    fn box_in_padding_is_rejected() {
        let image = solid(64, 32, [0, 0, 0]);
        let input =
            prepare(&image, 32, [0.0; 3], [1.0; 3], ChannelOrder::Rgb).expect("Vorverarbeitung");
        let area = ModelBox::new(0.0, 0.0, 4.0, 4.0);
        assert!(input.letterbox.to_image(area, 64, 32).is_err());
    }

    // face-detection AC-2: Ein quadratisches Bild füllt die Modellgröße ohne
    // Rand; die Normalisierung wird angewandt.
    #[test]
    fn square_image_has_no_padding_and_is_normalised() {
        let image = solid(16, 16, [128, 64, 0]);
        let input = prepare(
            &image,
            16,
            [128.0, 64.0, 0.0],
            [1.0, 1.0, 1.0],
            ChannelOrder::Rgb,
        )
        .expect("Vorverarbeitung");
        assert!((input.letterbox.pad_x() - 0.0).abs() < 1e-6);
        assert!((input.letterbox.pad_y() - 0.0).abs() < 1e-6);
        assert!((input.letterbox.scale() - 1.0).abs() < 1e-6);
        assert!(input.values.iter().all(|value| value.abs() < 1e-6));
    }

    // face-detection AC-5: Die IoU ist die Grundlage der Unterdrückung; hier
    // gegen von Hand gerechnete Werte geprüft.
    #[test]
    fn iou_matches_hand_computed_values() {
        let a = ModelBox::new(0.0, 0.0, 10.0, 10.0);
        let b = ModelBox::new(5.0, 0.0, 10.0, 10.0);
        assert!((a.iou(b) - 50.0 / 150.0).abs() < 1e-6);
        assert!((a.iou(a) - 1.0).abs() < 1e-6);
        let far = ModelBox::new(100.0, 100.0, 10.0, 10.0);
        assert!(a.iou(far).abs() < 1e-6);
    }

    // cli-security-hardening AC-4: Nicht-endliche Boxen werden bei der
    // Umrechnung ins Bild abgelehnt statt als Null-Box durchzurutschen.
    #[test]
    fn nan_box_is_rejected() {
        let image = solid(64, 32, [0, 0, 0]);
        let input =
            prepare(&image, 32, [0.0; 3], [1.0; 3], ChannelOrder::Rgb).expect("Vorverarbeitung");
        let nan_box = ModelBox::new(f32::NAN, 4.0, 8.0, 8.0);
        assert!(input.letterbox.to_image(nan_box, 64, 32).is_err());

        let inf_box = ModelBox::new(4.0, 4.0, f32::INFINITY, 8.0);
        assert!(input.letterbox.to_image(inf_box, 64, 32).is_err());
    }
}
