//! Gruppierung von Gesichtern nach Ähnlichkeit.
//!
//! Zwei Verfahren, beide als reine Funktionen über eine Distanzfunktion:
//!
//! - **DBSCAN** — dichtebasiert mit *festem* Radius. Einfach, deterministisch,
//!   und es braucht genau einen Parameter, der zur Datenlage passen muss.
//! - **HDBSCAN** — dichtebasiert mit *variabler* Dichte. Findet enge und weite
//!   Gruppen nebeneinander, ohne dass ein Radius beiden gerecht werden muss:
//!   Kernabstände, gegenseitige Erreichbarkeit, Minimalbaum, Einzelverknüpfungs-
//!   Hierarchie, Auswahl nach Stabilität.
//!
//! Beide rechnen die Distanz auf Abruf und legen **keine** Distanzmatrix an:
//! Bei 100.000 Gesichtern wären das 5 · 10⁹ Werte, also 20 GB. Der Preis ist
//! quadratische Laufzeit — bewusst, siehe Nicht-Ziele im PRD.
//!
//! Rauschen ist ein Ergebnis, kein Rest: Ein Gesicht, das zu keiner Gruppe
//! passt, bleibt ohne Gruppe. Es in die nächstbeste zu drücken würde die
//! Gruppierung unbrauchbar machen, ohne dass es auffällt.

// Zähler und Größen sind ganzzahlig, Stabilitäten nicht. Die Umrechnung nach
// f32 ist bewusst: Sie beschreibt eine Rangfolge, keine Messgröße in Einheiten.
#![allow(clippy::cast_precision_loss)]

use std::collections::VecDeque;

use crate::embedding::Embedding;
use crate::ids::FaceId;

/// Das Verfahren der Gruppierung.
///
/// Beide Verfahren arbeiten dichtebasiert, unterscheiden sich aber darin, was
/// „dicht" heißt: DBSCAN braucht einen absoluten Radius, HDBSCAN misst relativ
/// zur Umgebung. Das Agglomerative-Verfahren aus `data/prompt.md` ist optional
/// und nicht umgesetzt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Method {
    /// Dichtebasiert mit festem Radius.
    Dbscan,
    /// Dichtebasiert mit variabler Dichte.
    ///
    /// Das ist die Vorgabe: Auf größeren Beständen braucht es keinen Radius,
    /// der zur Datenlage passen muss. Für kleine Bestände greift der Rückfall
    /// in [`effective_method`].
    #[default]
    Hdbscan,
}

impl std::fmt::Display for Method {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Dbscan => f.write_str("dbscan"),
            Self::Hdbscan => f.write_str("hdbscan"),
        }
    }
}

/// Entscheidet, welches Verfahren tatsächlich läuft.
///
/// HDBSCAN leitet die Dichte aus den Daten ab. Bei wenigen Punkten ist die
/// Hierarchie zu dünn: Die Einzelverknüpfung springt über eine Brücke zwischen
/// zwei Gruppen, und Gesichter, die nachweislich verschiedene Personen zeigen,
/// landen in einer Gruppe. Gemessen auf 20 echten Gesichtern
/// (`docs/notes/measurement-2026-11-28.md`): HDBSCAN erzeugte in jeder
/// geprüften Einstellung falsche Gruppen, DBSCAN keine.
///
/// Deshalb fällt HDBSCAN unterhalb von `min_faces` auf DBSCAN zurück. `0`
/// schaltet den Rückfall ab — dann läuft HDBSCAN auch bei kleinen Beständen,
/// und wer das will, hat den Befund bewusst verworfen.
///
/// Die Entscheidung ist absichtlich eine reine Funktion: Sie hängt von drei
/// Zahlen ab und von nichts sonst, und damit lässt sich prüfen, was an den
/// Grenzen passiert.
#[must_use]
pub const fn effective_method(requested: Method, faces: usize, min_faces: usize) -> Method {
    match requested {
        Method::Dbscan => Method::Dbscan,
        Method::Hdbscan => {
            if min_faces > 0 && faces < min_faces {
                Method::Dbscan
            } else {
                Method::Hdbscan
            }
        }
    }
}

/// Ab welchem Kosinusabstand zwei Vektoren als identisch gelten.
const DUPLICATE_EPSILON: f32 = 1.0e-6;

/// Ab welcher Gruppe eine Gruppe als Gruppe gilt.
///
/// Einzelne Gesichter und Paare sind selten eine Person, sondern meist
/// Fehlerkennungen oder Bilder mit genau zwei Aufnahmen. Beide Verfahren nutzen
/// den Wert unterschiedlich: DBSCAN als Kernbedingung, HDBSCAN als
/// Mindestgröße eines Clusters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClusterSettings {
    /// Punkte, die ein Punkt in seiner Nachbarschaft braucht (sich selbst
    /// eingeschlossen), um als Kernpunkt zu gelten.
    pub min_points: usize,
    /// Kleinste zulässige Gruppengröße bei HDBSCAN.
    pub min_cluster_size: usize,
}

impl Default for ClusterSettings {
    fn default() -> Self {
        Self {
            min_points: 3,
            min_cluster_size: 3,
        }
    }
}

/// Ergebnis einer Gruppierung.
///
/// `labels[i]` ist die Gruppe des Punkts `i` oder `None` für Rauschen. Die
/// Gruppen sind von 0 an durchnummeriert und lückenlos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Labels {
    assignments: Vec<Option<usize>>,
}

/// Fehler eines austauschbaren Gruppierungsverfahrens.
///
/// Zwei Varianten, weil der Unterschied für den Aufrufer zählt: `Invalid` heißt,
/// das Verfahren hat geantwortet und die Antwort taugt nicht; `Failed` heißt, es
/// hat nicht geantwortet (Datei fehlt, Limit gerissen, Gast abgebrochen).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClusteringError {
    /// Die Anfrage oder die Antwort ist unbrauchbar.
    Invalid(String),
    /// Das Verfahren konnte nicht laufen.
    Failed(String),
}

impl std::fmt::Display for ClusteringError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(reason) => write!(f, "ungültige gruppierung: {reason}"),
            Self::Failed(reason) => write!(f, "gruppierung fehlgeschlagen: {reason}"),
        }
    }
}

impl std::error::Error for ClusteringError {}

impl Labels {
    /// Legt ein Ergebnis an.
    #[must_use]
    pub fn new(assignments: Vec<Option<usize>>) -> Self {
        Self { assignments }
    }

    /// Baut ein Ergebnis aus der Antwort eines austauschbaren Verfahrens.
    ///
    /// Die Punkte stehen in der Reihenfolge, in der sie übergeben wurden; die
    /// Antwort trägt Kennungen und darf umsortiert sein. Zugeordnet wird über die
    /// Kennung, nicht über die Position.
    ///
    /// Geprüft wird, statt repariert zu werden — eine Antwort, die ein Gesicht
    /// vergisst oder erfindet, würde sonst stille, aber falsche Gruppen ergeben:
    ///
    /// - ein Gesicht, das nicht übergeben wurde, ist ein Fehler,
    /// - ein Gesicht, das zweimal genannt wird, ist ein Fehler,
    /// - ein Gesicht ohne Zuordnung in der Antwort ist ein Fehler,
    /// - Gruppen, die nicht lückenlos ab 0 nummeriert sind, sind ein Fehler.
    ///
    /// # Errors
    ///
    /// Liefert [`ClusteringError::Invalid`] mit der betroffenen Kennung.
    pub fn from_answers(
        points: &[FaceId],
        answers: &[(FaceId, Option<u32>)],
    ) -> Result<Self, ClusteringError> {
        let expected: std::collections::HashSet<FaceId> = points.iter().copied().collect();
        let mut by_face: std::collections::HashMap<FaceId, Option<u32>> =
            std::collections::HashMap::with_capacity(answers.len());

        for (face, group) in answers {
            if !expected.contains(face) {
                return Err(ClusteringError::Invalid(format!(
                    "das verfahren nennt ein unbekanntes gesicht: {face}"
                )));
            }
            if by_face.insert(*face, *group).is_some() {
                return Err(ClusteringError::Invalid(format!(
                    "das verfahren nennt gesicht {face} zweimal"
                )));
            }
        }

        let mut assignments = Vec::with_capacity(points.len());
        for face in points {
            let Some(group) = by_face.get(face) else {
                return Err(ClusteringError::Invalid(format!(
                    "das verfahren nennt gesicht {face} nicht"
                )));
            };
            assignments.push(
                group
                    .map(|group| {
                        usize::try_from(group).map_err(|_| {
                            ClusteringError::Invalid(format!(
                                "die gruppennummer {group} ist zu groß für diesen rechner"
                            ))
                        })
                    })
                    .transpose()?,
            );
        }

        // Lücken würden gespeicherte Gruppen stillschweigend umnummerieren:
        // Aus 0, 2 würde 0, 1, und niemand merkte, dass eine Gruppe fehlt.
        let mut used: Vec<u32> = answers.iter().filter_map(|(_, group)| *group).collect();
        used.sort_unstable();
        used.dedup();
        for (expected, found) in used.iter().enumerate() {
            if u32::try_from(expected).ok() != Some(*found) {
                return Err(ClusteringError::Invalid(format!(
                    "die gruppen sind nicht lückenlos nummeriert: erwartet {expected}, gefunden {found}"
                )));
            }
        }

        Ok(Self { assignments })
    }

    /// Alle Punkte ohne Gruppe.
    #[must_use]
    pub fn noise() -> Self {
        Self {
            assignments: Vec::new(),
        }
    }

    /// Die Zuordnung je Punkt.
    #[must_use]
    pub fn assignments(&self) -> &[Option<usize>] {
        &self.assignments
    }

    /// Die Gruppe eines Punkts; `None` heißt Rauschen.
    #[must_use]
    pub fn group_of(&self, point: usize) -> Option<usize> {
        self.assignments.get(point).copied().flatten()
    }

    /// Anzahl der Gruppen.
    #[must_use]
    pub fn group_count(&self) -> usize {
        self.assignments
            .iter()
            .flatten()
            .max()
            .map_or(0, |highest| highest + 1)
    }

    /// Größe jeder Gruppe, aufsteigend nach Gruppennummer.
    #[must_use]
    pub fn group_sizes(&self) -> Vec<usize> {
        let mut sizes = vec![0_usize; self.group_count()];
        for group in self.assignments.iter().flatten() {
            sizes[*group] += 1;
        }
        sizes
    }

    /// Punkte je Gruppe; Rauschen bleibt außen vor.
    #[must_use]
    pub fn groups(&self) -> Vec<Vec<usize>> {
        let mut groups = vec![Vec::new(); self.group_count()];
        for (point, group) in self.assignments.iter().enumerate() {
            if let Some(group) = group {
                groups[*group].push(point);
            }
        }
        groups
    }

    /// Anzahl der Punkte ohne Gruppe.
    #[must_use]
    pub fn noise_count(&self) -> usize {
        self.assignments
            .iter()
            .filter(|group| group.is_none())
            .count()
    }

    /// Größe der größten Gruppe.
    #[must_use]
    pub fn largest_group(&self) -> usize {
        self.group_sizes().into_iter().max().unwrap_or(0)
    }
}

/// Der Kosinusabstand zweier normalisierter Vektoren.
///
/// Bei Vektoren der Länge eins ist das Skalarprodukt der Kosinus; der Abstand
/// ist `1 − Kosinus`. Wertebereich 0 bis 2: 0 heißt gleich, 1 rechtwinklig,
/// 2 entgegengesetzt. Weichen die Dimensionen voneinander ab, liefert die
/// Funktion deterministisch den Maximalabstand `2.0`.
#[must_use]
pub fn cosine_distance(left: &Embedding, right: &Embedding) -> f32 {
    if left.values().len() != right.values().len() {
        return 2.0;
    }
    let dot: f32 = left
        .values()
        .iter()
        .zip(right.values())
        .map(|(a, b)| a * b)
        .sum();

    (1.0 - dot).clamp(0.0, 2.0)
}

/// Gruppiert Punkte nach Dichte mit festem Radius.
///
/// `distance(i, j)` muss eine Metrik auf `0..n` sein; `eps` ist der größte
/// Abstand, der noch als Nachbarschaft gilt. `settings.min_points` zählt den
/// Punkt selbst mit.
///
/// # Errors
///
/// Liefert eine Meldung, wenn `eps` nicht positiv oder endlich ist.
pub fn dbscan<F>(
    n: usize,
    eps: f32,
    settings: ClusterSettings,
    distance: F,
) -> Result<Labels, String>
where
    F: Fn(usize, usize) -> f32,
{
    if !eps.is_finite() || eps <= 0.0 {
        return Err(format!(
            "Der Radius muss positiv und endlich sein, war {eps}."
        ));
    }
    if n == 0 {
        return Ok(Labels::new(Vec::new()));
    }
    let min_points = settings.min_points.max(1);

    let neighbours_of = |point: usize| -> Vec<usize> {
        (0..n)
            .filter(|other| distance(point, *other) <= eps)
            .collect()
    };

    let mut labels = vec![None; n];
    let mut visited = vec![false; n];
    let mut next_group = 0_usize;

    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;

        let neighbours = neighbours_of(start);
        if neighbours.len() < min_points {
            // Kein Kernpunkt: bleibt vorerst ohne Gruppe. Wird er später von
            // einem Kernpunkt erreicht, bekommt er dort seine Gruppe.
            continue;
        }

        labels[start] = Some(next_group);
        let mut queue: VecDeque<usize> = neighbours.into_iter().filter(|p| *p != start).collect();

        while let Some(point) = queue.pop_front() {
            if !visited[point] {
                visited[point] = true;
                let own = neighbours_of(point);
                // Nur Kernpunkte erweitern die Gruppe; Randpunkte gehören dazu,
                // führen aber nicht weiter.
                if own.len() >= min_points {
                    for candidate in own {
                        if !visited[candidate] {
                            queue.push_back(candidate);
                        }
                    }
                }
            }
            if labels[point].is_none() {
                labels[point] = Some(next_group);
            }
        }

        next_group += 1;
    }

    Ok(Labels::new(labels))
}

/// Gruppiert Punkte nach Dichte mit variabler Dichte (HDBSCAN).
///
/// Ablauf: Kernabstände, gegenseitige Erreichbarkeit, Minimalbaum,
/// Einzelverknüpfungs-Hierarchie, Auswahl nach Stabilität („excess of mass").
///
/// # Errors
///
/// Liefert eine Meldung, wenn ein Parameter unbrauchbar ist.
pub fn hdbscan<F>(n: usize, settings: ClusterSettings, distance: F) -> Result<Labels, String>
where
    F: Fn(usize, usize) -> f32,
{
    if n == 0 {
        return Ok(Labels::new(Vec::new()));
    }
    let min_points = settings.min_points.clamp(1, n);
    let min_cluster_size = settings.min_cluster_size.max(2);

    if n < min_cluster_size {
        return Ok(Labels::new(vec![None; n]));
    }

    // 1. Kernabstand: Abstand zum `min_points`-ten Nachbarn (sich selbst
    //    eingeschlossen, also der (min_points−1)-te echte Nachbar).
    let core = core_distances(n, min_points, &distance);

    // 2. Gegenseitige Erreichbarkeit: Der größere der beiden Kernabstände
    //    und der Abstand selbst. Das ist der Kern von HDBSCAN — dichte Regionen
    //    werden relativ zu ihrer Umgebung gemessen, nicht gegen einen
    //    absoluten Radius.
    let mutual = |left: usize, right: usize| -> f32 {
        core[left].max(core[right]).max(distance(left, right))
    };

    // 3. Minimalbaum über die gegenseitige Erreichbarkeit (Prim, dicht).
    let tree = minimum_spanning_tree(n, &mutual);

    // Sonderfall: lauter gleiche Vektoren. Die Dichte wäre unendlich, die
    // Hierarchie hat keine Stufen — HDBSCAN könnte daraus nichts ableiten.
    // Alle Gesichter gehören dann zu einer Gruppe; das ist die einzige
    // Auslegung, die nicht willkürlich ist.
    //
    // Die Schranke ist nicht null, sondern `DUPLICATE_EPSILON`: Zwei
    // normierte Vektoren aus derselben Datei ergeben beim Skalarprodukt
    // 0,99999994 statt exakt 1,0 — ein Abstand von 6 · 10⁻⁸.
    if !tree.is_empty() && tree.iter().all(|edge| edge.weight <= DUPLICATE_EPSILON) {
        return Ok(Labels::new(if n >= min_cluster_size {
            vec![Some(0); n]
        } else {
            vec![None; n]
        }));
    }

    // 4. Hierarchie und Auswahl.
    Ok(Labels::new(extract_eom(n, &tree, min_cluster_size)))
}

/// Abstand jedes Punkts zu seinem `k`-ten Nachbarn.
fn core_distances<F>(n: usize, k: usize, distance: &F) -> Vec<f32>
where
    F: Fn(usize, usize) -> f32,
{
    (0..n)
        .map(|point| {
            let mut distances: Vec<f32> = (0..n).map(|other| distance(point, other)).collect();
            distances.sort_by(|left, right| {
                left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal)
            });
            // distances[0] ist der Punkt selbst (0), gesucht ist der k-te
            // Nachbar einschließlich sich selbst.
            distances
                .get(k.saturating_sub(1))
                .copied()
                .unwrap_or(f32::MAX)
        })
        .collect()
}

/// Eine Kante des Minimalbaums.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Edge {
    left: usize,
    right: usize,
    weight: f32,
}

/// Minimalbaum über die gegenseitige Erreichbarkeit (Prim, dicht).
fn minimum_spanning_tree<F>(n: usize, weight: &F) -> Vec<Edge>
where
    F: Fn(usize, usize) -> f32,
{
    let mut in_tree = vec![false; n];
    let mut best = vec![(f32::INFINITY, 0_usize); n];
    let mut edges = Vec::with_capacity(n.saturating_sub(1));

    best[0] = (0.0, 0);
    for _ in 0..n {
        // Nächsten noch nicht aufgenommenen Punkt wählen.
        let mut chosen = None;
        let mut chosen_weight = f32::INFINITY;
        for point in 0..n {
            if !in_tree[point] && best[point].0 < chosen_weight {
                chosen = Some(point);
                chosen_weight = best[point].0;
            }
        }
        let Some(point) = chosen else { break };

        in_tree[point] = true;
        // Die erste Aufnahme ist der Startpunkt (`0`) und keine Kante.
        if point != 0 {
            edges.push(Edge {
                left: best[point].1,
                right: point,
                weight: best[point].0,
            });
        }

        for other in 0..n {
            if in_tree[other] {
                continue;
            }
            let candidate = weight(point, other);
            if candidate < best[other].0 {
                best[other] = (candidate, point);
            }
        }
    }

    edges
}

/// Wurzel eines Knotens im Union-Find, mit Pfadverkürzung.
fn find(parent: &mut [usize], mut node: usize) -> usize {
    while parent[node] != node {
        parent[node] = parent[parent[node]];
        node = parent[node];
    }
    node
}

/// Ein Knoten der Hierarchie.
#[derive(Debug)]
struct Node {
    /// Kinder; leer bei einem Blatt (einzelner Punkt).
    children: Vec<usize>,
    /// Zahl der Punkte im Teilbaum.
    size: usize,
    /// λ, bei dem dieser Knoten entstanden ist; `INFINITY` für Blätter.
    lambda_birth: f32,
    /// Beste Auswahl im Teilbaum und die Stabilität, die sie erreicht.
    best_score: f32,
    /// Ob dieser Knoten selbst gewählt wird.
    picked: bool,
}

/// Baut die Hierarchie aus dem Minimalbaum und wählt Gruppen (EOM).
fn extract_eom(n: usize, tree: &[Edge], min_cluster_size: usize) -> Vec<Option<usize>> {
    if tree.is_empty() {
        return vec![None; n];
    }

    // Kanten absteigend nach λ = 1/Gewicht, also aufsteigend nach Gewicht:
    // Die engsten Verbindungen zuerst, sie bilden die tiefsten Knoten.
    let mut edges: Vec<Edge> = tree.to_vec();
    edges.sort_by(|left, right| {
        left.weight
            .partial_cmp(&right.weight)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // Jeder Punkt beginnt als eigener Knoten.
    let mut nodes: Vec<Node> = (0..n)
        .map(|_| Node {
            children: Vec::new(),
            size: 1,
            lambda_birth: f32::INFINITY,
            best_score: 0.0,
            picked: false,
        })
        .collect();

    // Union-Find über Knotenindizes.
    let mut parent: Vec<usize> = (0..n).collect();

    for edge in edges {
        let left = find(&mut parent, edge.left);
        let right = find(&mut parent, edge.right);
        if left == right {
            continue;
        }

        let lambda = if edge.weight > 0.0 {
            1.0 / edge.weight
        } else {
            f32::MAX
        };

        let size = nodes[left].size + nodes[right].size;
        nodes.push(Node {
            children: vec![left, right],
            size,
            lambda_birth: lambda,
            best_score: 0.0,
            picked: false,
        });
        let merged = nodes.len() - 1;
        parent.push(merged);
        parent[left] = merged;
        parent[right] = merged;
    }

    // Stabilität: Für jeden Punkt die Spanne in λ, die er in diesem Knoten
    // verbringt, aufsummiert.
    //
    // Ein Punkt, der in einem Kindknoten sitzt, verlässt diesen Knoten, sobald
    // das Kind sich abspaltet — also bei der Geburts-λ des Kindes. Ein Punkt,
    // der als einzelner Blattknoten hängt, war in diesem Knoten zu keinem
    // höheren λ und trägt deshalb nichts bei.
    //
    // Die Summe läuft über die Größe der Kinder, nicht über einzelne Punkte:
    // Innerhalb eines Kindes verlassen alle Punkte den Knoten gleichzeitig.
    for index in 0..nodes.len() {
        if nodes[index].children.is_empty() {
            continue;
        }
        let birth = nodes[index].lambda_birth;
        let mut stability = 0.0_f32;
        for child in nodes[index].children.clone() {
            if nodes[child].children.is_empty() {
                continue;
            }
            let child_birth = nodes[child].lambda_birth;
            if child_birth.is_finite() {
                stability += nodes[child].size as f32 * (child_birth - birth).max(0.0);
            }
        }

        // Auswahl: Entweder dieser Knoten als Gruppe, oder die Summe dessen,
        // was die Kinder bereits gefunden haben — was größer ist, gewinnt.
        let child_sum: f32 = nodes[index]
            .children
            .iter()
            .map(|child| nodes[*child].best_score)
            .sum();

        let eligible = nodes[index].size >= min_cluster_size;
        if eligible && stability > child_sum {
            nodes[index].best_score = stability;
            nodes[index].picked = true;
        } else {
            nodes[index].best_score = child_sum;
            nodes[index].picked = false;
        }
    }

    // Von der Wurzel abwärts die gewählten Knoten einsammeln.
    let selected = collect_selected(&nodes);

    // Punkte den gewählten Gruppen zuordnen. Die Reihenfolge ist stabil:
    // nach kleinster Punktnummer der Gruppe, damit zwei Läufe dieselben
    // Nummern vergeben.
    let mut groups: Vec<Vec<usize>> = selected
        .iter()
        .map(|index| leaves_of(&nodes, *index))
        .collect();
    groups.sort_by_key(|points| points.iter().copied().min().unwrap_or(usize::MAX));

    let mut labels = vec![None; n];
    for (group, points) in groups.iter().enumerate() {
        for point in points {
            labels[*point] = Some(group);
        }
    }

    labels
}

/// Sammelt die gewählten Knoten, von der Wurzel abwärts.
///
/// Ein gewählter Knoten beendet die Suche in seinem Teilbaum: Seine Kinder
/// gehören zu ihm, nicht zu eigenen Gruppen.
fn collect_selected(nodes: &[Node]) -> Vec<usize> {
    let Some(root) = nodes.len().checked_sub(1) else {
        return Vec::new();
    };

    let mut selected = Vec::new();
    let mut stack = vec![root];
    while let Some(index) = stack.pop() {
        if nodes[index].picked {
            selected.push(index);
        } else {
            for child in &nodes[index].children {
                stack.push(*child);
            }
        }
    }
    selected
}

/// Alle Punkte unterhalb eines Knotens.
fn leaves_of(nodes: &[Node], index: usize) -> Vec<usize> {
    let mut points = Vec::new();
    let mut stack = vec![index];
    while let Some(current) = stack.pop() {
        if nodes[current].children.is_empty() {
            points.push(current);
        } else {
            stack.extend(nodes[current].children.iter().copied());
        }
    }
    points.sort_unstable();
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::ModelName;

    fn model() -> ModelName {
        ModelName::new("test.onnx").expect("Modellname")
    }

    /// Füllt einen kurzen Vektor auf die vorgeschriebene Dimension auf.
    ///
    /// Nullen ändern das Skalarprodukt nicht, die Tests bleiben dadurch lesbar,
    /// ohne 512 Werte zu schreiben.
    fn embedding(values: Vec<f32>) -> Embedding {
        let mut full = values;
        full.resize(crate::EMBEDDING_DIMENSIONS, 0.0);
        Embedding::normalized(full, model()).expect("Vektor")
    }

    /// Vektoren auf dem Einheitskreis: `count` Punkte um `angle`.
    fn ring(angle: f32, count: usize) -> Vec<Embedding> {
        (0..count)
            .map(|index| {
                let spread = 0.02 * index as f32;
                embedding(vec![
                    (angle + spread).cos(),
                    (angle + spread).sin(),
                    0.0,
                    0.0,
                ])
            })
            .collect()
    }

    // face-clustering AC-1: Kosinusabstand: gleich 0, rechtwinklig 1,
    // entgegengesetzt 2.
    #[test]
    fn cosine_distance_matches_known_values() {
        let x = embedding(vec![1.0, 0.0, 0.0, 0.0]);
        let same = embedding(vec![2.0, 0.0, 0.0, 0.0]);
        let orthogonal = embedding(vec![0.0, 1.0, 0.0, 0.0]);
        let opposite = embedding(vec![-1.0, 0.0, 0.0, 0.0]);

        assert!(cosine_distance(&x, &same).abs() < 1e-5);
        assert!((cosine_distance(&x, &orthogonal) - 1.0).abs() < 1e-5);
        assert!((cosine_distance(&x, &opposite) - 2.0).abs() < 1e-5);
    }

    // face-clustering AC-1: Der Abstand ist symmetrisch und liegt immer im
    // Bereich 0..2 — die Grundlage jeder Gruppierung ist damit geprüft, nicht
    // angenommen.
    #[test]
    fn cosine_distance_is_symmetric_and_bounded() {
        let a = embedding(vec![0.6, 0.8]);
        let b = embedding(vec![0.8, 0.6]);
        let forward = cosine_distance(&a, &b);
        let backward = cosine_distance(&b, &a);
        assert!((forward - backward).abs() < 1e-6);
        assert!((0.0..=2.0).contains(&forward));
    }

    /// Distanzfunktion über eine Liste von Vektoren.
    fn distances(points: &[Embedding]) -> impl Fn(usize, usize) -> f32 + '_ {
        move |left, right| cosine_distance(&points[left], &points[right])
    }

    // face-clustering AC-2: DBSCAN findet drei klar getrennte Gruppen und
    // markiert den Ausreißer als Rauschen.
    #[test]
    fn dbscan_finds_separated_groups() {
        let mut points = Vec::new();
        points.extend(ring(0.0, 3));
        points.extend(ring(1.0, 3));
        points.extend(ring(2.0, 3));
        // Ein Punkt weit weg von allen.
        points.push(embedding(vec![0.0, 0.0, 1.0, 0.0]));

        let labels = dbscan(
            points.len(),
            0.3,
            ClusterSettings::default(),
            distances(&points),
        )
        .expect("DBSCAN");

        assert_eq!(labels.group_count(), 3, "{:?}", labels.assignments());
        assert_eq!(labels.group_sizes(), vec![3, 3, 3]);
        assert_eq!(labels.noise_count(), 1);
        assert_eq!(labels.group_of(points.len() - 1), None);
    }

    // face-clustering AC-2: Ein Radius von null oder ein negativer Wert ist
    // kein Betriebszustand, sondern ein Konfigurationsfehler.
    #[test]
    fn invalid_radius_is_rejected() {
        let points = ring(0.0, 2);
        assert!(
            dbscan(
                points.len(),
                0.0,
                ClusterSettings::default(),
                distances(&points)
            )
            .is_err()
        );
        assert!(
            dbscan(
                points.len(),
                -0.5,
                ClusterSettings::default(),
                distances(&points)
            )
            .is_err()
        );
    }

    // face-clustering AC-3: Randpunkte gehören zur Gruppe eines Kernpunkts,
    // auch wenn sie selbst keinen Kern bilden — das ist die Verkettung, die
    // DBSCAN von einer reinen Radiusabfrage unterscheidet.
    #[test]
    fn dbscan_chains_through_dense_regions() {
        // Drei Punkte in einer Kette: A–B dicht, B–C dicht, A–C zu weit.
        // A und B sind Kerne (min_points = 2), C ist ein Randpunkt.
        let points = vec![
            embedding(vec![1.0, 0.0, 0.0, 0.0]),
            embedding(vec![1.0, 0.05, 0.0, 0.0]),
            embedding(vec![1.0, 0.10, 0.0, 0.0]),
        ];
        let settings = ClusterSettings {
            min_points: 2,
            min_cluster_size: 2,
        };
        let labels = dbscan(points.len(), 0.06, settings, distances(&points)).expect("DBSCAN");
        assert_eq!(labels.group_count(), 1);
        assert_eq!(labels.group_sizes(), vec![3]);
    }

    // face-clustering AC-5: HDBSCAN findet die Gruppen und lässt den Punkt
    // zwischen ihnen als Rauschen stehen.
    #[test]
    fn hdbscan_finds_groups_and_noise() {
        let mut points = Vec::new();
        points.extend(ring(0.0, 6));
        points.extend(ring(2.4, 6));
        // Zwischen den Gruppen, aber deutlich von beiden entfernt.
        let between = points.len();
        points.push(embedding(vec![1.2_f32.cos(), 1.2_f32.sin(), 0.0, 0.0]));

        let labels =
            hdbscan(points.len(), ClusterSettings::default(), distances(&points)).expect("HDBSCAN");

        assert_eq!(labels.group_count(), 2, "{:?}", labels.assignments());
        // Die Gruppen sind vollständig bis auf Randpunkte, die durch den
        // Zwischenpunkt ihren Kernstatus verlieren — das ist gewollt.
        for size in labels.group_sizes() {
            assert!(size >= 4, "Gruppe zu klein: {:?}", labels.group_sizes());
        }
        assert_eq!(
            labels.group_of(between),
            None,
            "der Punkt zwischen den Gruppen ist Rauschen"
        );
    }

    /// Eine Punktwolke um eine Richtung, mit **ungleichmäßigen** Abständen.
    ///
    /// Gleichmäßige Abstände sind für HDBSCAN ein Sonderfall: Alle Punkte
    /// trennen sich dann beim selben Schwellwert, die Hierarchie hat keine
    /// Stufen, und jeder Knoten hätte dieselbe Stabilität. Echte Daten sehen
    /// anders aus — der Test soll das auch tun.
    fn cloud(center: f32, scale: f32) -> Vec<Embedding> {
        const STEPS: [f32; 6] = [0.0, 0.02, 0.05, 0.09, 0.14, 0.20];
        STEPS
            .iter()
            .map(|step| {
                let angle = center + scale * step;
                embedding(vec![angle.cos(), angle.sin(), 0.0, 0.0])
            })
            .collect()
    }

    // face-clustering AC-4: HDBSCAN findet Gruppen unterschiedlicher Dichte mit
    // **einer** Einstellung; DBSCAN braucht je Dichte einen passenden Radius.
    //
    // Das ist der Kern des Unterschieds: DBSCAN verlangt einen absoluten
    // Radius, der zur Datenlage passt. HDBSCAN misst Dichte relativ zur
    // Umgebung und braucht ihn nicht.
    #[test]
    fn hdbscan_needs_no_radius_across_densities() {
        let settings = ClusterSettings::default();
        let radius_for_dense = 0.03;

        // Fall A: enge Wolken (maximaler innerer Abstand rund 0,02).
        let mut dense = cloud(0.0, 1.0);
        dense.extend(cloud(std::f32::consts::PI, 1.0));
        let dense_labels = hdbscan(dense.len(), settings, distances(&dense)).expect("HDBSCAN eng");
        assert_eq!(
            dense_labels.group_count(),
            2,
            "{:?}",
            dense_labels.assignments()
        );

        // Fall B: sechsmal so weite Wolken, gleiche Anzahl Punkte.
        let mut sparse = cloud(0.0, 6.0);
        sparse.extend(cloud(std::f32::consts::PI, 6.0));
        let sparse_labels =
            hdbscan(sparse.len(), settings, distances(&sparse)).expect("HDBSCAN weit");
        assert_eq!(
            sparse_labels.group_count(),
            2,
            "{:?}",
            sparse_labels.assignments()
        );
        assert_eq!(
            sparse_labels.noise_count(),
            0,
            "HDBSCAN erfasst alle Punkte: {:?}",
            sparse_labels.assignments()
        );

        // Derselbe Radius, der die engen Wolken vollständig erfasst, zerfällt
        // die weiten: Ein Teil der Punkte bleibt ohne Gruppe.
        let sparse_dbscan = dbscan(sparse.len(), radius_for_dense, settings, distances(&sparse))
            .expect("DBSCAN weit");
        assert!(
            sparse_dbscan.noise_count() > 0,
            "derselbe Radius muss Punkte der weiteren Gruppen verlieren: {:?}",
            sparse_dbscan.assignments()
        );
    }

    // face-clustering AC-5: Lauter gleiche Vektoren ergeben eine Gruppe — der
    // Sonderfall, den eine Hierarchie ohne Stufen nicht auflösen kann. Er
    // entsteht im Alltag durch dasselbe Foto unter zwei Pfaden.
    #[test]
    fn identical_vectors_form_one_group() {
        let points: Vec<Embedding> = (0..4).map(|_| embedding(vec![1.0, 0.0])).collect();
        let labels =
            hdbscan(points.len(), ClusterSettings::default(), distances(&points)).expect("HDBSCAN");
        assert_eq!(labels.group_count(), 1);
        assert_eq!(labels.group_sizes(), vec![4]);
        assert_eq!(labels.noise_count(), 0);
    }

    // face-clustering AC-5: Ein einzelner Punkt ist keine Gruppe.
    #[test]
    fn single_point_is_noise() {
        let points = ring(0.0, 1);
        let labels =
            hdbscan(points.len(), ClusterSettings::default(), distances(&points)).expect("HDBSCAN");
        assert_eq!(labels.group_count(), 0);
        assert_eq!(labels.noise_count(), 1);
    }

    // face-clustering AC-5: Weniger Punkte als die Mindestgröße ergibt keine
    // Gruppe — und keinen Fehler.
    #[test]
    fn fewer_points_than_min_size_is_noise() {
        let points = ring(0.0, 2);
        let labels =
            hdbscan(points.len(), ClusterSettings::default(), distances(&points)).expect("HDBSCAN");
        assert_eq!(labels.group_count(), 0);
        assert_eq!(labels.noise_count(), 2);
    }

    // face-clustering AC-5: Zwei Läufe ergeben dieselben Gruppen und Nummern —
    // die Reihenfolge hängt an den Punkten, nicht am Zufall.
    #[test]
    fn hdbscan_is_deterministic() {
        let mut points = ring(0.0, 5);
        points.extend(ring(1.3, 5));

        let first = hdbscan(points.len(), ClusterSettings::default(), distances(&points))
            .expect("erster Lauf");
        let second = hdbscan(points.len(), ClusterSettings::default(), distances(&points))
            .expect("zweiter Lauf");

        assert_eq!(first, second);
    }

    // clustering-fallback AC-1: Die Entscheidung liegt an der Grenze genau
    // dort, wo sie soll: unter der Mindestzahl DBSCAN, ab der Mindestzahl
    // HDBSCAN. Beide Seiten des Grenzwerts sind geprüft.
    #[test]
    fn fallback_applies_below_the_minimum() {
        let minimum = 200;
        assert_eq!(
            effective_method(Method::Hdbscan, minimum - 1, minimum),
            Method::Dbscan
        );
        assert_eq!(
            effective_method(Method::Hdbscan, minimum, minimum),
            Method::Hdbscan
        );
        assert_eq!(
            effective_method(Method::Hdbscan, minimum + 1, minimum),
            Method::Hdbscan
        );
    }

    // clustering-fallback AC-2: Null schaltet den Rückfall ab — auch bei
    // einem einzelnen Gesicht bleibt es bei HDBSCAN.
    #[test]
    fn zero_minimum_disables_the_fallback() {
        assert_eq!(effective_method(Method::Hdbscan, 0, 0), Method::Hdbscan);
        assert_eq!(effective_method(Method::Hdbscan, 1, 0), Method::Hdbscan);
    }

    // clustering-fallback AC-4: Ein angefordertes DBSCAN bleibt DBSCAN,
    // unabhängig von der Datenmenge.
    #[test]
    fn dbscan_is_never_redirected() {
        for faces in [0, 1, 199, 200, 100_000] {
            assert_eq!(effective_method(Method::Dbscan, faces, 200), Method::Dbscan);
        }
    }

    // face-clustering AC-2: Ein leerer Bestand ergibt keine Gruppen und keinen
    // Fehler.
    #[test]
    fn empty_input_is_empty_result() {
        let labels = dbscan(0, 0.3, ClusterSettings::default(), |_, _| 0.0).expect("DBSCAN");
        assert_eq!(labels.group_count(), 0);
        assert_eq!(labels.noise_count(), 0);

        let labels = hdbscan(0, ClusterSettings::default(), |_, _| 0.0).expect("HDBSCAN");
        assert_eq!(labels.group_count(), 0);
    }

    // clustering-plugin AC-2: Die Antwort eines Verfahrens wird über die
    // Kennung zugeordnet, nicht über die Position. Ein Plugin darf umsortieren.
    #[test]
    fn answers_are_matched_by_id_not_position() {
        let points = [FaceId::new(11), FaceId::new(12), FaceId::new(13)];
        let answers = [
            (FaceId::new(13), Some(0)),
            (FaceId::new(11), Some(0)),
            (FaceId::new(12), None),
        ];

        let labels = Labels::from_answers(&points, &answers).expect("Antwort");

        assert_eq!(labels.group_of(0), Some(0), "Gesicht 11 gehört in Gruppe 0");
        assert_eq!(labels.group_of(1), None, "Gesicht 12 ist Rauschen");
        assert_eq!(labels.group_of(2), Some(0), "Gesicht 13 gehört in Gruppe 0");
        assert_eq!(labels.group_count(), 1);
    }

    // clustering-plugin AC-1: Ein Gesicht, das nicht übergeben wurde, ist ein
    // Fehler — nicht eine zusätzliche Gruppe.
    #[test]
    fn unknown_face_is_rejected() {
        let points = [FaceId::new(1)];
        let answers = [(FaceId::new(1), Some(0)), (FaceId::new(99), Some(0))];

        let error = Labels::from_answers(&points, &answers).expect_err("unbekanntes Gesicht");
        assert!(error.to_string().contains("99"), "{error}");
    }

    // clustering-plugin AC-1: Ein zweimal genanntes Gesicht ist ein Fehler —
    // die zweite Nennung könnte eine andere Gruppe behaupten.
    #[test]
    fn duplicated_face_is_rejected() {
        let points = [FaceId::new(1), FaceId::new(2)];
        let answers = [
            (FaceId::new(1), Some(0)),
            (FaceId::new(1), Some(1)),
            (FaceId::new(2), Some(1)),
        ];

        let error = Labels::from_answers(&points, &answers).expect_err("doppeltes Gesicht");
        assert!(error.to_string().contains("zweimal"), "{error}");
        assert!(error.to_string().contains('1'), "{error}");
    }

    // clustering-plugin AC-3: Fehlt ein Gesicht in der Antwort, bricht der Lauf
    // ab und nennt es — statt es still als Rauschen zu behandeln.
    #[test]
    fn missing_face_is_rejected() {
        let points = [FaceId::new(1), FaceId::new(2)];
        let answers = [(FaceId::new(1), Some(0))];

        let error = Labels::from_answers(&points, &answers).expect_err("fehlendes Gesicht");
        assert!(error.to_string().contains("nicht"), "{error}");
        assert!(error.to_string().contains('2'), "{error}");
    }

    // clustering-plugin AC-1: Eine Lücke in der Nummerierung wird abgelehnt.
    // Würde sie stillschweigend geschlossen, stünde Gruppe 2 plötzlich als
    // Gruppe 1 im Bestand, und die Zuordnung wäre unbemerkt falsch.
    #[test]
    fn gap_in_group_numbers_is_rejected() {
        let points = [FaceId::new(1), FaceId::new(2)];
        let answers = [(FaceId::new(1), Some(0)), (FaceId::new(2), Some(2))];

        let error = Labels::from_answers(&points, &answers).expect_err("Lücke");
        assert!(error.to_string().contains("lückenlos"), "{error}");
    }

    // wasm-sandbox-hardening AC-5: `from_answers` prüft unbekannte Gesichter in
    // O(N) via HashSet und skaliert sauber auf große Gesichtslisten.
    #[test]
    fn from_answers_scales_linearly_with_many_faces() {
        let count = 20_000_u64;
        let points: Vec<FaceId> = (1..=count).map(FaceId::new).collect();
        let answers: Vec<(FaceId, Option<u32>)> = points
            .iter()
            .rev()
            .enumerate()
            .map(|(index, face)| (*face, Some(u32::try_from(index % 10).expect("gruppe"))))
            .collect();

        let labels = Labels::from_answers(&points, &answers).expect("gültige Antwort");
        assert_eq!(labels.assignments().len(), 20_000);
        assert_eq!(labels.group_count(), 10);

        let mut with_unknown = answers;
        with_unknown.push((FaceId::new(count + 1), Some(0)));
        assert!(Labels::from_answers(&points, &with_unknown).is_err());
    }
}
