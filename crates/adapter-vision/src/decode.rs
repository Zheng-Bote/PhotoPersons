//! Bilddekodierung.
//!
//! Der Adapter dekodiert selbst und übergibt der Inferenz keine Datei, sondern
//! Pixel: JPEG, PNG, WebP, TIFF und AVIF. HEIF/HEIC teilen sich einen Container,
//! dessen Dekodierung eine C-Bibliothek verlangt; das Projekt meldet das Format
//! deshalb als nicht unterstützt, statt es stillschweigend zu überspringen
//! (`constitution.md`, Security 6: fremde Eingaben werden geprüft, nicht
//! angenommen).
//!
//! Das Verhalten der `image`-Bibliothek bei beschädigten Dateien ist bewusst
//! nicht abgefangen: Ein Fehler beim Dekodieren ist ein Fehler, kein leeres
//! Bild mit Gesichtern darin.

use image::{ImageReader, Limits};
use photopersons_domain::{ImageFormat, VisionError};

/// Maximale Kantenlänge eines dekodierten Bildes in Pixeln.
pub const MAX_IMAGE_DIMENSION: u32 = 32_768;

/// Maximales Speicherbudget beim Dekodieren eines Bildes in Bytes.
pub const MAX_DECODE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;

/// Ein dekodiertes Bild in 8-Bit-RGB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl DecodedImage {
    /// Legt ein Bild aus RGB-Bytes an.
    ///
    /// # Errors
    ///
    /// Liefert [`VisionError::Inference`], wenn die Anzahl der Bytes nicht zu
    /// den Maßen passt oder ein Maß null ist.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, VisionError> {
        if width == 0 || height == 0 {
            return Err(VisionError::Inference(
                "Das Bild hat keine Ausdehnung.".to_owned(),
            ));
        }
        let expected = usize::try_from(u64::from(width) * u64::from(height) * 3)
            .map_err(|_| VisionError::Inference("Das Bild ist zu groß.".to_owned()))?;
        if pixels.len() != expected {
            return Err(VisionError::Inference(format!(
                "Das Bild hat {} Bytes, erwartet sind {expected}.",
                pixels.len()
            )));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Breite in Pixeln.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Höhe in Pixeln.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Die RGB-Bytes, zeilenweise von oben nach unten.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Die Farbe eines Pixels.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let offset = (u64::from(y) * u64::from(self.width) + u64::from(x)) * 3;
        let index = usize::try_from(offset).unwrap_or(usize::MAX);
        match self.pixels.get(index..index + 3) {
            Some(slice) => [slice[0], slice[1], slice[2]],
            None => [0, 0, 0],
        }
    }
}

/// Standard-Grenzen für die Bilddekodierung (`constitution.md`, Security 6).
#[must_use]
pub fn default_decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    limits
}

/// Dekodiert ein Bild in RGB mit den Standardgrenzen gegen Dekompressionsbomben.
///
/// # Errors
///
/// Liefert [`VisionError::UnsupportedFormat`] für HEIF/HEIC, weil die
/// Dekodierung eine C-Bibliothek verlangt, und [`VisionError::Inference`], wenn
/// die Bytes nicht zu einem Bild passen oder die Dekodiergrenzen überschreiten.
pub fn decode(bytes: &[u8], format: ImageFormat) -> Result<DecodedImage, VisionError> {
    decode_with_limits(bytes, format, default_decode_limits())
}

/// Dekodiert ein Bild in RGB mit expliziten Dekodiergrenzen.
///
/// # Errors
///
/// Wie [`decode`].
pub fn decode_with_limits(
    bytes: &[u8],
    format: ImageFormat,
    limits: Limits,
) -> Result<DecodedImage, VisionError> {
    if format == ImageFormat::Heif {
        return Err(VisionError::UnsupportedFormat(
            "HEIF/HEIC wird nicht dekodiert; dafür wäre eine C-Bibliothek nötig.".to_owned(),
        ));
    }

    let mut reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| VisionError::Inference(format!("Format nicht erkennbar: {error}")))?;
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|error| VisionError::Inference(format!("Dekodierung fehlgeschlagen: {error}")))?;
    let rgb = decoded.to_rgb8();
    let (width, height) = (rgb.width(), rgb.height());
    DecodedImage::new(width, height, rgb.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, ImageEncoder, Rgb};

    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let buffer: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(width, height, |x, y| {
            Rgb([
                u8::try_from(x % 256).expect("klein"),
                u8::try_from(y % 256).expect("klein"),
                7,
            ])
        });
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(
                buffer.as_raw(),
                width,
                height,
                image::ExtendedColorType::Rgb8,
            )
            .expect("PNG kodieren");
        bytes
    }

    // face-detection AC-1: PNG wird dekodiert; Maße und Farben stimmen.
    #[test]
    fn decodes_png() {
        let image = decode(&png_bytes(4, 3), ImageFormat::Png).expect("PNG");
        assert_eq!(image.width(), 4);
        assert_eq!(image.height(), 3);
        assert_eq!(image.pixel(1, 2), [1, 2, 7]);
    }

    // face-detection AC-1: HEIF wird als nicht unterstützt gemeldet, nicht
    // stillschweigend übergangen.
    #[test]
    fn heif_is_reported_as_unsupported() {
        let error = decode(b"egal", ImageFormat::Heif).expect_err("HEIF");
        assert!(matches!(error, VisionError::UnsupportedFormat(_)));
    }

    // face-detection AC-1: Beschädigte Bytes liefern einen Fehler statt eines
    // leeren Bildes.
    #[test]
    fn broken_bytes_are_an_error() {
        let error = decode(b"kein bild", ImageFormat::Jpeg).expect_err("Müll");
        assert!(matches!(error, VisionError::Inference(_)));
    }

    // face-detection AC-1: Ein Bild mit falscher Byte-Anzahl wird abgelehnt.
    #[test]
    fn mismatched_pixels_are_rejected() {
        let error = DecodedImage::new(2, 2, vec![0; 11]).expect_err("falsche Länge");
        assert!(matches!(error, VisionError::Inference(_)));
        assert!(DecodedImage::new(0, 2, Vec::new()).is_err());
    }

    // cli-security-hardening AC-5: Bilder oberhalb der Dekodiergrenzen werden
    // mit VisionError::Inference abgelehnt, bevor riesige Puffer entstehen.
    #[test]
    fn oversized_image_dimensions_are_rejected() {
        let png = png_bytes(16, 16);
        let mut tight = default_decode_limits();
        tight.max_image_width = Some(8);
        let error = decode_with_limits(&png, ImageFormat::Png, tight)
            .expect_err("Bild über Breitenlimit muss abgelehnt werden");
        assert!(matches!(error, VisionError::Inference(_)), "{error}");
    }
}
