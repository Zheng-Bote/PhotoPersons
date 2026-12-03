//! RetinaFace-Nachverarbeitung.
//!
//! Das Modell liefert zwei Tensoren: Offsets je Anker und Zuversichten je
//! Anker. Um daraus Pixelboxen zu machen, braucht es drei Schritte, und alle
//! drei sind hier als reine Funktionen umgesetzt — ohne Modell, ohne Bild,
//! ohne Zustand:
//!
//! 1. **Anker** aus Strides, Mindestgrößen und Seitenverhältnissen.
//! 2. **Dekodierung** der Offsets gegen den jeweiligen Anker.
//! 3. **Unterdrückung** überlappender Boxen (NMS).
//!
//! Diese Reihenfolge entspricht der Referenzimplementierung (InsightFace). Die
//! Formeln sind bewusst ausgeschrieben und nicht wegrationalisiert: Wer die
//! Varianz oder die Ankerordnung ändert, ändert die Lage jedes gefundenen
//! Gesichts.

// Anker- und Bildmaße sind ganzzahlig, die Rechnung ist es nicht. Die
// Umrechnung nach f32 ist bewusst; Lints würden hier nur Rauschen erzeugen.
#![allow(clippy::cast_precision_loss)]

use photopersons_domain::Landmark;

use crate::preprocess::ModelBox;

/// Ein Anker in Mittelpunkt-Koordinaten.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    /// Mittelpunkt waagerecht.
    pub center_x: f32,
    /// Mittelpunkt senkrecht.
    pub center_y: f32,
    /// Breite.
    pub width: f32,
    /// Höhe.
    pub height: f32,
}

/// Ein gefundenes Gesicht vor der Umrechnung ins Bild.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Detection {
    /// Box in Modellkoordinaten.
    pub area: ModelBox,
    /// Zuversicht zwischen 0 und 1.
    pub confidence: f32,
    /// Die fünf Landmarken in Modellkoordinaten, falls der Modelltensor sie
    /// enthält.
    pub landmarks: Option<[Landmark; 5]>,
}

/// Anker-Konfiguration eines RetinaFace-Modells.
#[derive(Debug, Clone, PartialEq)]
pub struct AnchorConfig {
    /// Schrittweiten der drei Feature-Ebenen.
    pub strides: [u32; 3],
    /// Kleinste Ankergrößen je Ebene.
    pub min_sizes: [[f32; 2]; 3],
    /// Seitenverhältnisse der Anker.
    pub aspect_ratios: Vec<f32>,
    /// Varianzen für Mittelpunkt und Größe.
    pub variance: [f32; 2],
}

impl AnchorConfig {
    /// Die Voreinstellung der Referenzimplementierung für 640 Pixel.
    #[must_use]
    pub fn standard_640() -> Self {
        Self {
            strides: [8, 16, 32],
            min_sizes: [[16.0, 32.0], [64.0, 128.0], [256.0, 512.0]],
            aspect_ratios: vec![1.0],
            variance: [0.1, 0.2],
        }
    }

    /// Anzahl der Anker für eine Modellgröße.
    #[must_use]
    pub fn count(&self, width: u32, height: u32) -> usize {
        let ratios = self.aspect_ratios.len().max(1);
        self.strides
            .iter()
            .zip(self.min_sizes.iter())
            .map(|(stride, sizes)| {
                let cells_x = width.div_ceil(*stride) as usize;
                let cells_y = height.div_ceil(*stride) as usize;
                cells_x * cells_y * sizes.len() * ratios
            })
            .sum()
    }
}

/// Wie die Zuversicht aus dem zweiten Tensor zu lesen ist.
///
/// Diese Wahl ist eine Eigenschaft des Modells, nicht des Codes. Die
/// Referenzfamilie (biubug6/Pytorch_Retinaface) endet mit einer Softmax-Schicht
/// und liefert Wahrscheinlichkeiten; andere Exporte geben rohe Logits aus.
/// Wer das verwechselt, bekommt plausible Zahlen mit falscher Skala — der
/// Fehler, der dieses Feature ausgelöst hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfidenceMode {
    /// Der zweite Wert je Anker ist bereits eine Wahrscheinlichkeit.
    Softmax,
    /// Die beiden Werte sind rohe Logits; die Wahrscheinlichkeit folgt aus
    /// ihrer Differenz.
    Logits,
}

impl std::fmt::Display for ConfidenceMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Softmax => f.write_str("softmax"),
            Self::Logits => f.write_str("logits"),
        }
    }
}

/// Erzeugt die Anker in der Reihenfolge, die das Modell erwartet.
///
/// Reihenfolge: Ebene (Stride), dann Zeile, dann Spalte, dann Mindestgröße, dann
/// Seitenverhältnis. Diese Ordnung ist bindend — wer sie ändert, ordnet jeder
/// Zuversicht den falschen Anker zu.
#[must_use]
pub fn anchors(width: u32, height: u32, config: &AnchorConfig) -> Vec<Anchor> {
    let mut anchors = Vec::with_capacity(config.count(width, height));
    let ratios = if config.aspect_ratios.is_empty() {
        vec![1.0]
    } else {
        config.aspect_ratios.clone()
    };

    for (stride, sizes) in config.strides.iter().zip(config.min_sizes.iter()) {
        let cells_x = width.div_ceil(*stride);
        let cells_y = height.div_ceil(*stride);

        for row in 0..cells_y {
            for column in 0..cells_x {
                let center_x = (column as f32 + 0.5) * (*stride as f32);
                let center_y = (row as f32 + 0.5) * (*stride as f32);

                for size in sizes {
                    for ratio in &ratios {
                        let ratio_sqrt = ratio.sqrt();
                        anchors.push(Anchor {
                            center_x,
                            center_y,
                            width: size * ratio_sqrt,
                            height: size / ratio_sqrt,
                        });
                    }
                }
            }
        }
    }

    anchors
}

/// Rechnet eine Zuversicht aus zwei Logits in eine Wahrscheinlichkeit um.
///
/// Die stabilisierte Form vermeidet einen Überlauf, wenn ein Logit sehr groß
/// ist — bei einem selbstsicheren Modell der Normalfall.
#[must_use]
pub fn face_probability(background: f32, face: f32) -> f32 {
    let difference = background - face;
    if difference > 0.0 {
        1.0 / (1.0 + difference.exp())
    } else {
        1.0 - 1.0 / (1.0 + (-difference).exp())
    }
}

/// Wendet die Offsets auf die Anker an und filtert nach Zuversicht.
///
/// Erwartet `locations` mit vier Werten je Anker `[dx, dy, dw, dh]` und
/// `confidences` mit zwei Werten je Anker `[Hintergrund, Gesicht]`, jeweils in
/// der Reihenfolge von [`anchors`].
///
/// # Errors
///
/// Liefert eine Meldung, wenn die Tensorlängen nicht zu den Ankern passen — ein
/// Modell mit anderer Ankerzahl gehört zu einer anderen Konfiguration.
pub fn decode(
    locations: &[f32],
    confidences: &[f32],
    anchors: &[Anchor],
    variance: [f32; 2],
    threshold: f32,
    mode: ConfidenceMode,
    landmarks: Option<&[f32]>,
) -> Result<Vec<Detection>, String> {
    if locations.len() != anchors.len() * 4 {
        return Err(format!(
            "Der Offset-Tensor hat {} Werte, erwartet sind {}.",
            locations.len(),
            anchors.len() * 4
        ));
    }
    if confidences.len() != anchors.len() * 2 {
        return Err(format!(
            "Der Zuversicht-Tensor hat {} Werte, erwartet sind {}.",
            confidences.len(),
            anchors.len() * 2
        ));
    }
    if let Some(values) = landmarks
        && values.len() != anchors.len() * 10
    {
        return Err(format!(
            "Der Landmarken-Tensor hat {} Werte, erwartet sind {}.",
            values.len(),
            anchors.len() * 10
        ));
    }

    let mut found = Vec::new();
    for (index, anchor) in anchors.iter().enumerate() {
        let confidence = match mode {
            ConfidenceMode::Softmax => confidences[index * 2 + 1],
            ConfidenceMode::Logits => {
                face_probability(confidences[index * 2], confidences[index * 2 + 1])
            }
        };
        if !confidence.is_finite() || confidence < threshold {
            continue;
        }

        let offsets = &locations[index * 4..index * 4 + 4];
        let center_x = anchor.center_x + offsets[0] * variance[0] * anchor.width;
        let center_y = anchor.center_y + offsets[1] * variance[0] * anchor.height;
        let width = anchor.width * (offsets[2] * variance[1]).exp();
        let height = anchor.height * (offsets[3] * variance[1]).exp();
        if !center_x.is_finite()
            || !center_y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
        {
            continue;
        }

        // Landmarken liegen wie die Box als Offset relativ zum Anker vor:
        // Mittelpunkt plus Offset, skaliert mit Varianz und Ankergröße.
        // Enthält eine Landmarke NaN/Inf, werden sie für dieses Gesicht verworfen.
        let points = landmarks.and_then(|values| {
            let candidate: [Landmark; 5] = std::array::from_fn(|point| {
                let dx = values[index * 10 + point * 2];
                let dy = values[index * 10 + point * 2 + 1];
                Landmark::new(
                    anchor.center_x + dx * variance[0] * anchor.width,
                    anchor.center_y + dy * variance[0] * anchor.height,
                )
            });
            candidate
                .iter()
                .all(|point| point.x.is_finite() && point.y.is_finite())
                .then_some(candidate)
        });

        found.push(Detection {
            area: ModelBox::new(
                center_x - width / 2.0,
                center_y - height / 2.0,
                width,
                height,
            ),
            confidence,
            landmarks: points,
        });
    }

    Ok(found)
}

/// Unterdrückt überlappende Boxen und behält die mit der höchsten Zuversicht.
///
/// Gibt höchstens `limit` Boxen zurück, absteigend nach Zuversicht sortiert.
#[must_use]
pub fn non_maximum_suppression(
    mut detections: Vec<Detection>,
    iou_threshold: f32,
    limit: usize,
) -> Vec<Detection> {
    detections.retain(|candidate| {
        candidate.confidence.is_finite()
            && candidate.area.x.is_finite()
            && candidate.area.y.is_finite()
            && candidate.area.width.is_finite()
            && candidate.area.height.is_finite()
    });
    detections.sort_by(|left, right| right.confidence.total_cmp(&left.confidence));

    let mut kept: Vec<Detection> = Vec::new();
    for candidate in detections {
        if kept.len() >= limit {
            break;
        }
        let overlaps = kept
            .iter()
            .any(|kept| kept.area.iou(candidate.area) > iou_threshold);
        if !overlaps {
            kept.push(candidate);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Logits, bei denen jeder Anker Hintergrund ist: Hintergrund 0, Gesicht
    /// -20 ergibt eine Wahrscheinlichkeit nahe null.
    fn background_logits(count: usize) -> Vec<f32> {
        let mut confidences = vec![0.0_f32; count * 2];
        for index in 0..count {
            confidences[index * 2 + 1] = -20.0;
        }
        confidences
    }

    fn fixture_config() -> AnchorConfig {
        AnchorConfig {
            strides: [8, 16, 32],
            min_sizes: [[2.0, 4.0], [4.0, 8.0], [8.0, 16.0]],
            aspect_ratios: vec![1.0],
            variance: [0.1, 0.2],
        }
    }

    // face-detection AC-3: Die Ankerzahl folgt aus Zellen, Mindestgrößen und
    // Seitenverhältnissen; für 32x32 sind es 42 wie im Fixture-Modell.
    #[test]
    fn anchor_count_matches_reference_layout() {
        let config = fixture_config();
        assert_eq!(config.count(32, 32), 42);
        assert_eq!(anchors(32, 32, &config).len(), 42);

        let standard = AnchorConfig::standard_640();
        // 80*80*2 + 40*40*2 + 20*20*2 = 12800 + 3200 + 800
        assert_eq!(standard.count(640, 640), 16_800);
    }

    // face-detection AC-3: Mittelpunkte und Größen folgen der Stride-Rechnung;
    // der erste Anker sitzt in der Mitte der ersten Zelle.
    #[test]
    fn anchors_follow_stride_layout() {
        let config = fixture_config();
        let anchors = anchors(32, 32, &config);

        assert_eq!(anchors[0].center_x, 4.0);
        assert_eq!(anchors[0].center_y, 4.0);
        assert_eq!(anchors[0].width, 2.0);
        assert_eq!(anchors[0].height, 2.0);

        assert_eq!(
            anchors[1].width, 4.0,
            "zweiter Anker ist die zweite Mindestgröße"
        );
        assert_eq!(
            anchors[2].center_x, 12.0,
            "dritter Anker ist die nächste Zelle"
        );

        // Ebene 2 beginnt nach 16*2 = 32 Ankern bei Stride 16.
        let second_level = &anchors[32];
        assert_eq!(second_level.center_x, 8.0);
        assert_eq!(second_level.center_y, 8.0);
        assert_eq!(second_level.width, 4.0);
    }

    // face-detection AC-3: Seitenverhältnisse erzeugen zusätzliche Anker in
    // derselben Zelle.
    #[test]
    fn aspect_ratios_multiply_anchors() {
        let mut config = fixture_config();
        config.aspect_ratios = vec![1.0, 0.5];
        assert_eq!(config.count(32, 32), 84);

        let anchors = anchors(32, 32, &config);
        assert!((anchors[0].width - 2.0).abs() < 1e-6);
        // Verhältnis 0.5: Breite * sqrt(0.5), Höhe / sqrt(0.5)
        assert!((anchors[1].width - 2.0 * 0.5_f32.sqrt()).abs() < 1e-6);
        assert!((anchors[1].height - 2.0 / 0.5_f32.sqrt()).abs() < 1e-6);
    }

    // face-detection AC-4: Neutrale Offsets ergeben den Anker selbst; positive
    // Offsets verschieben und vergrößern die Box nachvollziehbar.
    #[test]
    fn decoding_turns_offsets_into_boxes() {
        let config = fixture_config();
        let anchors = anchors(32, 32, &config);

        let mut locations = vec![0.0_f32; anchors.len() * 4];
        let mut confidences = background_logits(anchors.len());
        // Erster Anker: Gesicht mit hoher Zuversicht, keine Verschiebung.
        confidences[1] = 20.0;
        // Alle übrigen Anker bleiben Hintergrund.

        let found = decode(
            &locations,
            &confidences,
            &anchors,
            config.variance,
            0.5,
            ConfidenceMode::Logits,
            None,
        )
        .expect("Dekodierung");

        assert_eq!(found.len(), 1);
        assert!((found[0].confidence - 1.0).abs() < 1e-4);
        assert!((found[0].area.x - 3.0).abs() < 1e-4);
        assert!((found[0].area.y - 3.0).abs() < 1e-4);
        assert!((found[0].area.width - 2.0).abs() < 1e-4);
        assert!((found[0].area.height - 2.0).abs() < 1e-4);

        // Verschiebung um eine Ankerbreite nach rechts und Verdopplung.
        locations[0] = 10.0; // 10 * 0.1 * 2.0 = 2.0 Pixel
        locations[2] = (2.0_f32).ln() / 0.2; // exp(ln(2)) = 2
        let found = decode(
            &locations,
            &confidences,
            &anchors,
            config.variance,
            0.5,
            ConfidenceMode::Logits,
            None,
        )
        .expect("Dekodierung");
        assert!(
            (found[0].area.x - 4.0).abs() < 1e-3,
            "Mittelpunkt 6, Breite 4, also x=4"
        );
        assert!((found[0].area.width - 4.0).abs() < 1e-3);
    }

    // face-detection AC-4: Ein Schwellwert filtert schwache Kandidaten.
    #[test]
    fn threshold_filters_weak_detections() {
        let config = fixture_config();
        let anchors = anchors(32, 32, &config);
        let locations = vec![0.0_f32; anchors.len() * 4];
        let mut confidences = background_logits(anchors.len());
        // Logit-Differenz 0 → Wahrscheinlichkeit 0.5.
        confidences[1] = 0.0;

        let below = decode(
            &locations,
            &confidences,
            &anchors,
            config.variance,
            0.6,
            ConfidenceMode::Logits,
            None,
        )
        .expect("Dekodierung");
        assert_eq!(below.len(), 0);

        let above = decode(
            &locations,
            &confidences,
            &anchors,
            config.variance,
            0.4,
            ConfidenceMode::Logits,
            None,
        )
        .expect("Dekodierung");
        assert_eq!(above.len(), 1);
        assert!((above[0].confidence - 0.5).abs() < 1e-6);
    }

    // face-detection AC-4: Falsche Tensorlängen werden gemeldet, nicht
    // stillschweigend als leeres Ergebnis behandelt.
    #[test]
    fn mismatched_tensor_lengths_are_reported() {
        let config = fixture_config();
        let anchors = anchors(32, 32, &config);
        assert!(
            decode(
                &[0.0; 3],
                &vec![0.0; 42 * 2],
                &anchors,
                config.variance,
                0.5,
                ConfidenceMode::Logits,
                None
            )
            .is_err()
        );
        assert!(
            decode(
                &vec![0.0; 42 * 4],
                &[0.0; 3],
                &anchors,
                config.variance,
                0.5,
                ConfidenceMode::Logits,
                None
            )
            .is_err()
        );
    }

    // detector-accuracy AC-1: Eine Softmax-Ausgabe wird unverändert als
    // Wahrscheinlichkeit übernommen; rohe Logits werden über die Differenz
    // gerechnet. Beide Wege liefern dieselbe Box, aber verschiedene Zahlen.
    #[test]
    fn confidence_mode_decides_how_the_second_value_is_read() {
        let config = fixture_config();
        let anchors = anchors(32, 32, &config);
        let locations = vec![0.0_f32; anchors.len() * 4];

        // Softmax: Der Gesichtswert ist bereits eine Wahrscheinlichkeit.
        let mut softmax = background_logits(anchors.len());
        softmax[1] = 0.97;
        let from_softmax = decode(
            &locations,
            &softmax,
            &anchors,
            config.variance,
            0.5,
            ConfidenceMode::Softmax,
            None,
        )
        .expect("Dekodierung");
        assert_eq!(from_softmax.len(), 1);
        assert!((from_softmax[0].confidence - 0.97).abs() < 1e-6);

        // Dieselben Zahlen als Logits gelesen ergeben etwas anderes:
        // sigmoid(0.97 - 0) = 0.725. Genau dieser Wert stand als 0,73 in der
        // Datenbank, als die Auslegung noch falsch war.
        let from_logits = decode(
            &locations,
            &softmax,
            &anchors,
            config.variance,
            0.5,
            ConfidenceMode::Logits,
            None,
        )
        .expect("Dekodierung");
        assert_eq!(from_logits.len(), 1);
        assert!(
            (from_logits[0].confidence - 0.725).abs() < 0.01,
            "{}",
            from_logits[0].confidence
        );
    }

    // detector-accuracy AC-1: Eine Softmax-Ausgabe mit Werten nahe 1 darf den
    // Schwellwert nicht verfehlen. Mit der Logits-Formel wäre genau das der
    // Fehler, der als 0,73 in der Datenbank landete.
    #[test]
    fn softmax_mode_passes_a_threshold_that_logits_mode_would_miss() {
        let config = fixture_config();
        let anchors = anchors(32, 32, &config);
        let locations = vec![0.0_f32; anchors.len() * 4];
        let mut softmax = background_logits(anchors.len());
        softmax[1] = 0.99;
        softmax[0] = 0.01;

        let softmax_hits = decode(
            &locations,
            &softmax,
            &anchors,
            config.variance,
            0.9,
            ConfidenceMode::Softmax,
            None,
        )
        .expect("Dekodierung");
        assert_eq!(softmax_hits.len(), 1);

        let logits_hits = decode(
            &locations,
            &softmax,
            &anchors,
            config.variance,
            0.9,
            ConfidenceMode::Logits,
            None,
        )
        .expect("Dekodierung");
        assert_eq!(
            logits_hits.len(),
            0,
            "Die Logits-Formel darf hier nichts finden; sonst prüft der Test nicht, was er soll"
        );
    }

    // face-detection AC-5: Von zwei deckungsgleichen Boxen bleibt die sichere;
    // eine entfernte Box bleibt erhalten.
    #[test]
    fn nms_keeps_the_most_confident_box() {
        let same = ModelBox::new(10.0, 10.0, 8.0, 8.0);
        let far = ModelBox::new(100.0, 100.0, 8.0, 8.0);
        let detections = vec![
            Detection {
                area: same,
                confidence: 0.7,
                landmarks: None,
            },
            Detection {
                area: same,
                confidence: 0.95,
                landmarks: None,
            },
            Detection {
                area: far,
                confidence: 0.6,
                landmarks: None,
            },
        ];

        let kept = non_maximum_suppression(detections, 0.4, 100);
        assert_eq!(kept.len(), 2);
        assert!((kept[0].confidence - 0.95).abs() < 1e-6);
        assert!((kept[1].confidence - 0.6).abs() < 1e-6);
    }

    // face-detection AC-5: Zwei Anker derselben Zelle mit unterschiedlicher
    // Mindestgröße überlappen nur teilweise und bleiben beide erhalten.
    #[test]
    fn nms_keeps_neighbours_of_different_size() {
        let config = fixture_config();
        let anchors = anchors(32, 32, &config);
        let locations = vec![0.0_f32; anchors.len() * 4];
        let mut confidences = background_logits(anchors.len());
        confidences[1] = 20.0;
        confidences[3] = 10.0;

        let found = decode(
            &locations,
            &confidences,
            &anchors,
            config.variance,
            0.5,
            ConfidenceMode::Logits,
            None,
        )
        .expect("Dekodierung");
        assert_eq!(found.len(), 2);
        assert_eq!(non_maximum_suppression(found, 0.4, 100).len(), 2);
    }

    // face-detection AC-5: Das Limit begrenzt die Zahl der Rückgaben.
    #[test]
    fn nms_respects_the_limit() {
        let detections = vec![
            Detection {
                area: ModelBox::new(0.0, 0.0, 1.0, 1.0),
                confidence: 0.9,
                landmarks: None,
            },
            Detection {
                area: ModelBox::new(50.0, 50.0, 1.0, 1.0),
                confidence: 0.8,
                landmarks: None,
            },
            Detection {
                area: ModelBox::new(90.0, 90.0, 1.0, 1.0),
                confidence: 0.7,
                landmarks: None,
            },
        ];
        assert_eq!(non_maximum_suppression(detections, 0.4, 2).len(), 2);
    }

    // cli-security-hardening AC-4: Nicht-endliche Konfidenzen, Offsets und
    // Landmarken führen weder zu falschen Treffern noch zu einem Panic im NMS.
    #[test]
    fn nan_confidence_and_offsets_do_not_panic_or_match() {
        let config = fixture_config();
        let anchors = anchors(32, 32, &config);

        let mut locations = vec![0.0_f32; anchors.len() * 4];
        let mut confidences = background_logits(anchors.len());
        let mut landmarks = vec![0.0_f32; anchors.len() * 10];

        // Anker 0: NaN-Konfidenz muss verworfen werden.
        confidences[1] = f32::NAN;
        // Anker 1: gültige Konfidenz, aber Inf-Breite (exp(1000)) -> verworfen.
        confidences[3] = 0.99;
        locations[4 + 2] = 1000.0;
        // Anker 2: gültige Konfidenz und Box, aber NaN-Landmarke -> Box bleibt ohne Landmarken.
        confidences[5] = 0.95;
        landmarks[2 * 10] = f32::NAN;

        let found = decode(
            &locations,
            &confidences,
            &anchors,
            config.variance,
            0.5,
            ConfidenceMode::Softmax,
            Some(&landmarks),
        )
        .expect("Dekodierung");
        assert_eq!(found.len(), 1);
        assert!(found[0].landmarks.is_none());

        // Auch direkt ins NMS gegebene NaN-Kandidaten dürfen weder paniken noch überleben.
        let dirty = vec![
            Detection {
                area: ModelBox::new(1.0, 1.0, 4.0, 4.0),
                confidence: f32::NAN,
                landmarks: None,
            },
            Detection {
                area: ModelBox::new(10.0, 10.0, 4.0, 4.0),
                confidence: 0.8,
                landmarks: None,
            },
            Detection {
                area: ModelBox::new(f32::NAN, 1.0, 4.0, 4.0),
                confidence: 0.9,
                landmarks: None,
            },
        ];
        let kept = non_maximum_suppression(dirty, 0.4, 10);
        assert_eq!(kept.len(), 1);
        assert!((kept[0].confidence - 0.8).abs() < 1e-6);
    }
}
