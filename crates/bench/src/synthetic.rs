//! Feste Vektoren für die Cluster-Stufe.
//!
//! Die Cluster-Stufe soll ohne Modell und ohne Bestand laufen (AC-5). Echte
//! Gesichter aus `Examples/` gäben 20 Vektoren — zu wenige für eine
//! Durchsatzaussage bei 2.000 Punkten. Also synthetische Daten, aber mit festem
//! Startwert: zweimal derselbe Lauf ergibt zweimal dieselben Gruppen.
//!
//! **Was hier nicht gemessen wird.** Die Verteilung ist idealisiert (eine
//! Person ist ein Punkt mit isotroper Streuung); echte Gesichter haben
//! Ausreißer. Die Zahl ist eine Laufzeitmessung, keine Qualitätsaussage — der
//! Unterschied steht schon in `docs/notes/measurement-2026-11-28.md`.

// Der Generator rechnet in `f64` und gibt `f32` aus, weil der Kern `f32`
// speichert. Beide Umwandlungen sind hier beabsichtigt und verlustarm: Die
// Mantisse von `f64` trägt 53 Bit, die Ausgabe braucht 24.
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]

use photopersons_domain::EMBEDDING_DIMENSIONS;

/// Startwert des Generators.
///
/// Sichtbar und fest, nicht zufällig gezogen: Wer den Wert ändert, ändert die
/// Daten und damit die Zahl.
pub const SEED: u64 = 0x5EED_2026;

/// Personen im synthetischen Bestand.
pub const PERSONS: usize = 50;

/// Streuung je Gesicht, als Anteil des Basisvektors.
///
/// Gemessen (Unit-Test in diesem Modul): Kosinusabstand innerhalb einer Person
/// 0,0064 bis 0,0067, zwischen Personen ab 1,0042. Die Größenordnung entspricht
/// der Lücke, die `docs/notes/measurement-2026-11-28.md` auf echten Gesichtern
/// gefunden hat (0,45 bis 0,75) — nur enger, weil die Streuung idealisiert ist.
const PERTURBATION: f64 = 0.08;

/// Ein linearer Kongruenzgenerator.
///
/// Kein Anspruch auf statistische Güte — er soll reproduzierbar sein und
/// gleichmäßig genug für Vektoren, die niemand modelliert.
#[derive(Debug, Clone, Copy)]
struct Generator(u64);

impl Generator {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Der nächste Wert in `[-1, 1)`.
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // Die oberen 53 Bit sind die brauchbaren; der Rest ist Rauschen der
        // Arithmetik.
        let mantissa = (self.0 >> 11) as f64;
        mantissa / SCALE - 1.0
    }
}

/// 2^52 als Gleitkommazahl: der Nenner, der die Mantisse auf `[0, 1)` bringt.
const SCALE: f64 = (1_u64 << 52) as f64;

/// Erzeugt `faces` normalisierte Vektoren, verteilt auf [`PERSONS`] Personen.
///
/// Bei gleichem Argument immer dieselben Werte: Der Generator startet bei
/// [`SEED`], und die Reihenfolge hängt allein an der Schleife.
#[must_use]
pub fn vectors(faces: usize) -> Vec<Vec<f32>> {
    let mut generator = Generator::new(SEED);
    let per_person = faces.div_ceil(PERSONS).max(1);
    let mut result = Vec::with_capacity(faces);

    while result.len() < faces {
        // Eine Person: ein Basisvektor, darum streuen ihre Gesichter.
        let base = unit(&mut generator);
        for _ in 0..per_person {
            if result.len() == faces {
                break;
            }
            let noise = unit(&mut generator);
            let mixed: Vec<f64> = base
                .iter()
                .zip(&noise)
                .map(|(value, jitter)| value + jitter * PERTURBATION)
                .collect();
            result.push(normalize(&mixed));
        }
    }
    result
}

/// Ein zufälliger Vektor auf der Einheitskugel.
fn unit(generator: &mut Generator) -> Vec<f64> {
    let values: Vec<f64> = (0..EMBEDDING_DIMENSIONS)
        .map(|_| generator.next())
        .collect();
    normalize(&values).into_iter().map(f64::from).collect()
}

/// Skaliert auf Länge eins und wandelt nach `f32`.
fn normalize(values: &[f64]) -> Vec<f32> {
    let length = values.iter().map(|value| value * value).sum::<f64>().sqrt();
    let divisor = if length > 0.0 { length } else { 1.0 };
    values
        .iter()
        .map(|value| (value / divisor) as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kosinusabstand zweier normalisierter Vektoren.
    fn distance(left: &[f32], right: &[f32]) -> f32 {
        let dot: f32 = left.iter().zip(right).map(|(a, b)| a * b).sum();
        1.0 - dot
    }

    /// Die Streuung, die der Generator erzeugt, in Zahlen.
    ///
    /// Kein Akzeptanzkriterium: Der Test hält fest, was die Vektoren tun, damit
    /// die Cluster-Zahl lesbar bleibt. Verschiebt jemand `PERTURBATION`, zeigt
    /// er hier, wohin — und nicht erst beim Blick auf eine unerklärliche
    /// Gruppierung.
    #[test]
    fn spread_stays_in_the_documented_order() {
        let faces = vectors(200);
        let per_person = 200_usize.div_ceil(PERSONS).max(1);

        let mut intra_min = f32::INFINITY;
        let mut intra_max = f32::NEG_INFINITY;
        for pair in faces.windows(2).take(per_person - 1) {
            let gap = distance(&pair[0], &pair[1]);
            intra_min = intra_min.min(gap);
            intra_max = intra_max.max(gap);
        }

        let mut inter_min = f32::INFINITY;
        for person in 1..4 {
            let left = &faces[0];
            let right = &faces[person * per_person];
            inter_min = inter_min.min(distance(left, right));
        }

        println!("innerhalb: {intra_min:.4} – {intra_max:.4}; zwischen: ab {inter_min:.4}");
        assert!(
            intra_max < 0.05,
            "Gesichter derselben Person liegen zu weit auseinander: {intra_max}"
        );
        assert!(
            inter_min > 0.85,
            "Personen liegen zu nah beieinander: {inter_min}"
        );
    }
}
