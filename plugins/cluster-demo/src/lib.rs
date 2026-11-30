//! Beispiel für ein Gruppierungs-Plugin.
//!
//! **Kein Referenzverfahren.** Es ist absichtlich primitiv: Einfachverknüpfung
//! über den Abstand zum ersten Gesicht jeder Gruppe. Es soll die Schnittstelle
//! belegen, nicht gute Gruppen liefern — dafür gibt es `dbscan` und `hdbscan`
//! im Kern.
//!
//! Was es zeigt:
//!
//! - Die Anfrage kommt vollständig an: Verfahren, Einstellungen, alle Vektoren.
//! - Die Antwort trägt Gesichtskennungen; die Reihenfolge darf sich ändern.
//! - Rauschen ist `None`, kein leerer Eintrag und keine Auslassung.
//!
//! Bauen: `cargo build --target wasm32-wasip2 --release` (siehe
//! `plugins/README.md`).

wit_bindgen::generate!({
    world: "clusterer",
    path: "../../wit/clusterer.wit",
});

struct Demo;

/// Kosinusabstand zweier Vektoren.
///
/// Die Vektoren kommen normalisiert aus dem Kern; eine erneute Normierung wäre
/// hier eine zweite Wahrheit über dieselbe Größe.
fn distance(left: &[f32], right: &[f32]) -> f32 {
    let dot: f32 = left.iter().zip(right).map(|(a, b)| a * b).sum();
    (1.0 - dot).clamp(0.0, 2.0)
}

impl Guest for Demo {
    fn cluster(
        _method: Method,
        settings: Settings,
        points: Vec<Point>,
    ) -> Result<Vec<Assignment>, String> {
        if points.is_empty() {
            return Ok(Vec::new());
        }

        // Ein Vektor mit falscher Länge würde jede Distanz verfälschen; das
        // Plugin meldet es, statt zu raten.
        let dimensions = points[0].values.len();
        for point in &points {
            if point.values.len() != dimensions {
                return Err(format!(
                    "gesicht {} hat {} werte statt {dimensions}",
                    point.face,
                    point.values.len()
                ));
            }
        }

        // Erste Näherung: jedes Gesicht schließt sich der ersten Gruppe an,
        // deren erstes Gesicht nah genug ist; sonst wird es selbst eines.
        let mut leaders: Vec<usize> = Vec::new();
        let mut groups: Vec<Option<u32>> = Vec::with_capacity(points.len());
        for (index, point) in points.iter().enumerate() {
            let mut found = None;
            for (group, leader) in leaders.iter().enumerate() {
                if distance(&points[*leader].values, &point.values) <= settings.threshold {
                    found = Some(u32::try_from(group).unwrap_or(u32::MAX));
                    break;
                }
            }
            let group = match found {
                Some(group) => group,
                None => {
                    leaders.push(index);
                    u32::try_from(leaders.len() - 1).unwrap_or(u32::MAX)
                }
            };
            groups.push(Some(group));
        }

        // Gruppen unter der Mindestgröße sind Rauschen — wie im Kern.
        let mut counts = vec![0_usize; leaders.len()];
        for group in groups.iter().flatten() {
            counts[*group as usize] += 1;
        }
        let minimum = usize::try_from(settings.min_cluster_size).unwrap_or(0).max(1);
        let mut renumber: Vec<Option<u32>> = vec![None; leaders.len()];
        let mut next = 0_u32;
        for (group, count) in counts.iter().enumerate() {
            if *count >= minimum {
                renumber[group] = Some(next);
                next += 1;
            }
        }

        Ok(points
            .iter()
            .zip(groups)
            .map(|(point, group)| Assignment {
                face: point.face,
                group: group.and_then(|group| renumber[group as usize]),
            })
            .collect())
    }
}

export!(Demo);
