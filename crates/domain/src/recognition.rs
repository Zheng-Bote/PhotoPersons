//! Zuordnung unbekannter Gesichter zu bekannten Personen.
//!
//! Die Entscheidung ist eine reine Funktion über Vektoren und zwei Zahlen. Sie
//! fragt: Wie nah liegt das Gesicht an der nächsten bekannten Person, und ist
//! diese Person eindeutig die nächste?
//!
//! **Warum so streng.** Eine falsch zugeordnete Person fällt niemandem auf: Sie
//! sieht nach einem Ergebnis aus, und niemand prüft, was plausibel aussieht.
//! Eine unzugeordnete fällt auf, weil das Gesicht fehlt. Wo die Entscheidung
//! unklar ist, wird deshalb nicht entschieden — [`Outcome::Ambiguous`] ist ein
//! Ergebnis, kein Fehler.
//!
//! **Die Schwelle ist begründet, nicht gemessen.** Der Vorgabewert 0,68 stammt
//! aus der Messung vom 2026-11-28: 190 Paare, zweigipflige Verteilung, Lücke
//! zwischen 0,60 und 0,75. Er liegt in der Mitte dieser Lücke. Ob er bei
//! tausenden Personen und anderem Licht trägt, ist offen; dafür bräuchte es
//! einen beschrifteten Bestand, den es nicht gibt.

use std::collections::HashMap;

use crate::cluster::cosine_distance;
use crate::embedding::Embedding;
use crate::ids::{FaceId, PersonId};

/// Einstellungen der Erkennung.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecognitionSettings {
    /// Kosinusabstand, bis zu dem zugeordnet wird (einschließlich).
    pub threshold: f32,
    /// Mindestabstand zwischen erster und zweiter Person, damit entschieden wird.
    ///
    /// Liegen zwei Personen enger beieinander, ist die Entscheidung ein
    /// Münzwurf. `0` schaltet die Prüfung ab.
    pub ambiguity_margin: f32,
}

impl Default for RecognitionSettings {
    fn default() -> Self {
        Self {
            threshold: 0.68,
            ambiguity_margin: 0.02,
        }
    }
}

/// Welche Gesichter als Referenz dienen.
///
/// Eine erkannte Zuordnung selbst zur Referenz zu machen klingt hilfreich —
/// mehr Variation, bessere Treffer —, zieht aber eine einmal falsche Zuordnung
/// dauerhaft mit: Das falsch zugeordnete Gesicht zieht beim nächsten Lauf
/// weitere an. Gemessen im Betrieb: Ein Gesicht, das im ersten Lauf unbekannt
/// war, wurde im zweiten zugeordnet, weil das Ergebnis des ersten Laufs zur
/// Referenz geworden war. Die Vorgabe ist deshalb die strenge Variante
/// (`constitution.md`, Architektur 7: Defaults sind sicher).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReferenceScope {
    /// Nur Gesichter, die ausdrücklich einer Person zugeordnet wurden.
    #[default]
    Assigned,
    /// Auch erkannte Gesichter — mehr Reichweite, mehr Mitziehen.
    All,
}

/// Ein Referenzgesicht einer Person.
#[derive(Debug, Clone)]
pub struct Reference {
    /// Person, zu der das Gesicht gehört.
    pub person: PersonId,
    /// Das Gesicht selbst — die Begründung einer Zuordnung.
    pub face: FaceId,
    /// Sein Vektor.
    pub embedding: Embedding,
}

/// Ergebnis einer Entscheidung.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    /// Das Gesicht gehört zu dieser Person.
    Assigned {
        /// Die erkannte Person.
        person: PersonId,
        /// Das Referenzgesicht, das den Ausschlag gab.
        reference: FaceId,
        /// Sein Abstand zum geprüften Gesicht.
        distance: f32,
    },
    /// Kein bekanntes Gesicht liegt innerhalb der Schwelle.
    Unknown {
        /// Abstand zum nächsten bekannten Gesicht; unendlich ohne Referenzen.
        nearest: f32,
    },
    /// Zwei Personen liegen innerhalb der Schwelle und zu nah beieinander.
    Ambiguous {
        /// Die nächste Person und ihr Abstand.
        first: (PersonId, f32),
        /// Die zweitnächste Person und ihr Abstand.
        second: (PersonId, f32),
    },
}

/// Entscheidet, zu welcher Person ein Gesicht gehört.
///
/// Je Person zählt der kleinste Abstand über ihre Referenzgesichter; das
/// Referenzgesicht, das ihn erzielt, ist die Begründung.
#[must_use]
pub fn recognize(
    embedding: &Embedding,
    references: &[Reference],
    settings: &RecognitionSettings,
) -> Outcome {
    let mut best: HashMap<PersonId, (FaceId, f32)> = HashMap::new();

    for reference in references {
        let distance = cosine_distance(embedding, &reference.embedding);
        best.entry(reference.person)
            .and_modify(|entry| {
                if distance < entry.1 {
                    *entry = (reference.face, distance);
                }
            })
            .or_insert((reference.face, distance));
    }

    let compare = |a: &(PersonId, FaceId, f32), b: &(PersonId, FaceId, f32)| {
        a.2.total_cmp(&b.2).then_with(|| a.0.cmp(&b.0))
    };

    let Some(nearest) = best
        .iter()
        .map(|(person, (face, distance))| (*person, *face, *distance))
        .min_by(compare)
    else {
        return Outcome::Unknown {
            nearest: f32::INFINITY,
        };
    };

    // Inklusiv: Genau auf der Schwelle wird zugeordnet. Die Grenze ist einmal
    // festgelegt und getestet, statt sich aus `<` und `<=` zu ergeben.
    if nearest.2 > settings.threshold {
        return Outcome::Unknown { nearest: nearest.2 };
    }

    let second = best
        .iter()
        .filter(|(person, _)| **person != nearest.0)
        .map(|(person, (face, distance))| (*person, *face, *distance))
        .min_by(compare);

    if let Some(second) = second
        && second.2 - nearest.2 < settings.ambiguity_margin
    {
        return Outcome::Ambiguous {
            first: (nearest.0, nearest.2),
            second: (second.0, second.2),
        };
    }

    Outcome::Assigned {
        person: nearest.0,
        reference: nearest.1,
        distance: nearest.2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::ModelName;

    const DIMENSIONS: usize = crate::embedding::EMBEDDING_DIMENSIONS;

    fn model() -> ModelName {
        ModelName::new("arcface.onnx").expect("Modell")
    }

    /// Vektor im Winkel `angle` (Radiant) zur Achse `e0`, in der Ebene `e0`/`e1`.
    fn at(angle: f32) -> Embedding {
        let mut values = vec![0.0_f32; DIMENSIONS];
        values[0] = angle.cos();
        values[1] = angle.sin();
        Embedding::normalized(values, model()).expect("Vektor")
    }

    /// Der Winkel, dessen Kosinusabstand zur Achse `distance` beträgt.
    ///
    /// Der Abstand ist `1 − cos φ`, also nicht linear im Winkel; ein Winkel
    /// von 0,4 rad ergäbe 0,079, nicht 0,4. Über diese Umkehrung sind die
    /// Abstände in den Tests die, die dastehen.
    fn angle_for(distance: f32) -> f32 {
        (1.0 - distance).clamp(-1.0, 1.0).acos()
    }

    /// Der Winkel, der von `base` den Kosinusabstand `distance` hat.
    fn away(base: f32, distance: f32) -> f32 {
        base - angle_for(distance)
    }

    fn reference(person: u64, face: u64, embedding: Embedding) -> Reference {
        Reference {
            person: PersonId::new(person),
            face: FaceId::new(face),
            embedding,
        }
    }

    /// Ein Prüfling im Winkel 0,8 rad; die Referenzen liegen relativ zu ihm.
    const PROBE: f32 = 0.8;

    // face-recognition AC-2: Ein Gesicht innerhalb der Schwelle wird der
    // nächsten Person zugeordnet, mit Abstand und Referenzgesicht.
    #[test]
    fn assigns_when_inside_threshold() {
        let settings = RecognitionSettings::default();
        let references = vec![reference(1, 10, at(away(PROBE, 0.4)))];

        let outcome = recognize(&at(PROBE), &references, &settings);

        match outcome {
            Outcome::Assigned {
                person,
                reference,
                distance,
            } => {
                assert_eq!(person, PersonId::new(1));
                assert_eq!(reference, FaceId::new(10));
                assert!((distance - 0.4).abs() < 1e-4, "Abstand {distance}");
            }
            other => panic!("erwartet Assigned, war {other:?}"),
        }
    }

    // face-recognition AC-3: Über der Schwelle bleibt das Gesicht unbekannt,
    // und der nächste Abstand wird genannt.
    #[test]
    fn beyond_threshold_is_unknown() {
        let settings = RecognitionSettings::default();
        let references = vec![reference(1, 10, at(away(PROBE, 0.9)))];

        let outcome = recognize(&at(PROBE), &references, &settings);

        match outcome {
            Outcome::Unknown { nearest } => assert!((nearest - 0.9).abs() < 1e-4, "{nearest}"),
            other => panic!("erwartet Unknown, war {other:?}"),
        }
    }

    // face-recognition AC-2: Die Schwelle ist inklusiv — liegt der Abstand
    // genau auf dem Wert, wird zugeordnet. Geprüft gegen den tatsächlich
    // berechneten Abstand, damit die Gleitkommarechnung den Test nicht selbst
    // entscheidet.
    #[test]
    fn threshold_is_inclusive() {
        let probe = at(PROBE);
        let reference = at(away(PROBE, 0.5));
        let exact = cosine_distance(&probe, &reference);
        let settings = RecognitionSettings {
            threshold: exact,
            ambiguity_margin: 0.02,
        };
        let references = vec![self::reference(1, 10, reference)];

        let outcome = recognize(&probe, &references, &settings);

        assert!(
            matches!(outcome, Outcome::Assigned { .. }),
            "genau auf der Schwelle: {outcome:?}"
        );
    }

    // face-recognition AC-3: Ohne jede Referenz ist nichts bekannt.
    #[test]
    fn no_references_is_unknown() {
        let settings = RecognitionSettings::default();
        let outcome = recognize(&at(PROBE), &[], &settings);
        assert_eq!(
            outcome,
            Outcome::Unknown {
                nearest: f32::INFINITY
            }
        );
    }

    // face-recognition AC-4: Zwei Personen fast gleich weit weg ergeben keine
    // Zuordnung, sondern eine Mehrdeutigkeit mit beiden Kennungen.
    #[test]
    fn close_second_person_is_ambiguous() {
        let settings = RecognitionSettings::default();
        let references = vec![
            reference(1, 10, at(away(PROBE, 0.40))),
            reference(2, 20, at(away(PROBE, 0.401))),
        ];

        let outcome = recognize(&at(PROBE), &references, &settings);

        match outcome {
            Outcome::Ambiguous { first, second } => {
                assert_eq!(first.0, PersonId::new(1));
                assert_eq!(second.0, PersonId::new(2));
                assert!((second.1 - first.1).abs() < 0.01, "Differenz klein");
            }
            other => panic!("erwartet Ambiguous, war {other:?}"),
        }
    }

    // face-recognition AC-5: Ist der Zweitplatzierte klar weiter weg, wird
    // zugeordnet — die Prüfung verbietet nicht zwei Kandidaten innerhalb der
    // Schwelle.
    #[test]
    fn clear_winner_is_assigned() {
        let settings = RecognitionSettings::default();
        let references = vec![
            reference(1, 10, at(away(PROBE, 0.40))),
            reference(2, 20, at(away(PROBE, 0.55))),
        ];

        let outcome = recognize(&at(PROBE), &references, &settings);

        match outcome {
            Outcome::Assigned { person, .. } => assert_eq!(person, PersonId::new(1)),
            other => panic!("erwartet Assigned, war {other:?}"),
        }
    }

    // face-recognition AC-5: Mehrere Referenzgesichter einer Person zählen mit
    // ihrem kleinsten Abstand; eine Person wird nicht durch ihr schlechtestes
    // Gesicht benachteiligt.
    #[test]
    fn several_references_of_one_person_count_once() {
        let settings = RecognitionSettings::default();
        let references = vec![
            reference(1, 10, at(away(PROBE, 0.60))),
            reference(1, 11, at(away(PROBE, 0.05))),
            reference(2, 20, at(away(PROBE, 0.40))),
        ];

        let outcome = recognize(&at(PROBE), &references, &settings);

        match outcome {
            Outcome::Assigned {
                person, reference, ..
            } => {
                assert_eq!(person, PersonId::new(1));
                assert_eq!(reference, FaceId::new(11), "das nächste Gesicht zählt");
            }
            other => panic!("erwartet Assigned, war {other:?}"),
        }
    }

    // face-recognition AC-4: Spielraum 0 schaltet die Prüfung ab; dann gewinnt
    // immer der kleinste Abstand.
    #[test]
    fn zero_margin_always_decides() {
        let settings = RecognitionSettings {
            threshold: 0.68,
            ambiguity_margin: 0.0,
        };
        let references = vec![
            reference(1, 10, at(away(PROBE, 0.40))),
            reference(2, 20, at(away(PROBE, 0.401))),
        ];

        let outcome = recognize(&at(PROBE), &references, &settings);

        assert!(
            matches!(outcome, Outcome::Assigned { .. }),
            "ohne Spielraum wird entschieden: {outcome:?}"
        );
    }

    // face-recognition AC-4: Eine Person mit sehr vielen Referenzen wird nicht
    // mehrfach gezählt; die Mehrdeutigkeit bezieht sich auf Personen.
    #[test]
    fn ambiguity_counts_persons_not_references() {
        let settings = RecognitionSettings::default();
        let references = vec![
            reference(1, 10, at(away(PROBE, 0.40))),
            reference(1, 11, at(away(PROBE, 0.41))),
            reference(1, 12, at(away(PROBE, 0.42))),
        ];

        let outcome = recognize(&at(PROBE), &references, &settings);

        assert!(
            matches!(outcome, Outcome::Assigned { .. }),
            "eine Person, drei Gesichter ist nicht mehrdeutig: {outcome:?}"
        );
    }

    // cli-pipeline-correctness AC-7: Bei exakt gleichem Abstand zweier Personen
    // bleibt die Reihenfolge trotz HashMap deterministisch nach Personenkennung.
    #[test]
    fn tie_breaking_is_deterministic_with_hashmap() {
        let settings = RecognitionSettings {
            threshold: 0.68,
            ambiguity_margin: 0.0,
        };
        let same = at(away(PROBE, 0.30));
        let references = vec![
            reference(5, 50, same.clone()),
            reference(2, 20, same.clone()),
            reference(9, 90, same),
        ];

        for _ in 0..10 {
            let outcome = recognize(&at(PROBE), &references, &settings);
            match outcome {
                Outcome::Assigned {
                    person, reference, ..
                } => {
                    assert_eq!(person, PersonId::new(2), "kleinste Personenkennung gewinnt");
                    assert_eq!(reference, FaceId::new(20));
                }
                other => panic!("erwartet Assigned, war {other:?}"),
            }
        }
    }
}
