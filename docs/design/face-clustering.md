---
feature: face-clustering
status: implemented
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - sdd.config.yaml
---

# Tech Spec — Gesichter gruppieren (`face-clustering`)

Setzt das PRD `docs/prd/face-clustering.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Die Verfahren liegen als reine Funktionen im Kern, der Bestand im Adapter:

```text
crates/cli ──► application::ClusterService ──► domain::cluster (dbscan, hdbscan)
                     │                                ▲
                     └── adapter-sqlite ──────────────┘  (Vektoren lesen, Gruppen schreiben)
```

Warum im Kern und nicht im Adapter: Eine Dichtegruppierung über eine Distanzfunktion hat mit Datenbank, Dateisystem und Inferenz nichts zu tun. Sie ist damit ohne Adapter prüfbar — und das ist nötig, weil die Verfahren nur gegen Daten mit bekannter Gruppierung sinnvoll prüfbar sind.

**Distanz auf Abruf.** Beide Verfahren bekommen `Fn(usize, usize) -> f32` statt einer Matrix. Bei 100.000 Gesichtern wären das 5 · 10⁹ Werte (20 GB); so bleibt der Speicher linear. Der Preis ist quadratische Laufzeit — bewusst, siehe PRD.

**DBSCAN.** Standardverfahren: Kernpunkte mit mindestens `min_points` Nachbarn im Radius `eps`, Expansion über Kernpunkte, Randpunkte gehören zur Gruppe, die sie zuerst erreicht. `min_points` zählt den Punkt selbst mit (wie im Originalpapier).

**HDBSCAN.** Fünf Schritte:

1. **Kernabstand** je Punkt: Abstand zum `min_points`-ten Nachbarn.
2. **Gegenseitige Erreichbarkeit** `max(kern_a, kern_b, distanz)` — Dichte wird relativ zur Umgebung gemessen, nicht gegen einen absoluten Radius.
3. **Minimalbaum** über die gegenseitige Erreichbarkeit (Prim, dicht, O(n²)).
4. **Hierarchie**: Kanten aufsteigend nach Abstand verschmelzen, also absteigend nach λ = 1/Abstand; Union-Find baut den Baum.
5. **Auswahl nach Stabilität** („excess of mass"): Ein Knoten lebt von seiner Geburts-λ bis zum ersten inneren Zerfall; seine Stabilität ist Größe × Spanne. Ein Kind, das nur ein einzelner Punkt ist, zerfällt nie und trägt nichts bei. Gewählt wird der Knoten, wenn seine Stabilität die Summe seiner Kinder übersteigt, sonst die Kinder.

## Schnittstellen

**Kern** (`domain::cluster`):

| Typ / Funktion | Bedeutung |
|---|---|
| `cosine_distance(&Embedding, &Embedding) -> f32` | `1 − Skalarprodukt`, Bereich 0..2. Keine Dimensionsprüfung: `Embedding` lässt nur 512 Werte zu. |
| `dbscan(n, eps, settings, distance)` | Festes Radiusverfahren. |
| `hdbscan(n, settings, distance)` | Variables Dichteverfahren. |
| `Labels` | Zuordnung je Punkt (`None` = Rauschen), Gruppen, Größen, Rauschzahl. |
| `ClusterSettings { min_points, min_cluster_size }` | Kernbedingung und Mindestgröße. |
| `Method { Dbscan, Hdbscan }` | Wählbares Verfahren. |

**Port** `ClusterStore`: `embeddings_for_clustering(model)`, `replace_clusters(model, method, clusters)`, `clusters(model)`.

**CLI:**

```text
photopersons [--config <PFAD>] [--log-format text|json] [-v|--verbose] cluster
```

Ausgabe: `gesichter`, `gruppen`, `größte`, `rauschen`.

**Konfiguration** (`[clustering]`):

```toml
[clustering]
method = "hdbscan"        # hdbscan | dbscan
threshold = 0.45          # Kosinusabstand; nur bei dbscan als Radius
min_points = 3
min_cluster_size = 3
```

Validierung: `threshold` in 0..2, `min_points > 0`, `min_cluster_size ≥ 2`. `agglomerative` ist aus der Aufzählung entfernt: Ein Wert, den das Programm nicht kennt, ist ein Fehler — kein stiller Rückfall.

## Datenmodell

Schema-Version 4, additiv:

```sql
CREATE TABLE clusters (
    id         INTEGER PRIMARY KEY,
    model      TEXT    NOT NULL,
    method     TEXT    NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE cluster_members (
    cluster_id INTEGER NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
    face_id    INTEGER NOT NULL REFERENCES faces(id) ON DELETE CASCADE,
    PRIMARY KEY (cluster_id, face_id)
);
```

Ein Lauf löscht die Gruppen des Modells und schreibt sie neu — in einer Transaktion, damit ein Abbruch keine halbe Gruppierung hinterlässt. Rauschgesichter bekommen **keine** Zeile; ihre Abwesenheit ist die Aussage.

Gruppen werden nach Größe absteigend gespeichert: Die größte bekommt die kleinste Kennung und steht beim Ansehen vorn.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `cosine_distance` über das Skalarprodukt normalisierter Vektoren | `cluster::tests::{cosine_distance_matches_known_values, cosine_distance_is_symmetric_and_bounded}` |
| AC-2 | `dbscan` mit Kernbedingung `>= min_points` und Expansion | `cluster::tests::{dbscan_finds_separated_groups, invalid_radius_is_rejected, empty_input_is_empty_result}` |
| AC-3 | Expansion über eine Warteschlange; Randpunkte werden zugeordnet, ohne weiterzuführen | `cluster::tests::dbscan_chains_through_dense_regions` |
| AC-4 | `hdbscan` ohne Radius; Vergleich mit `dbscan` bei gleicher Einstellung | `cluster::tests::hdbscan_needs_no_radius_across_densities` |
| AC-5 | Kernabstände, gegenseitige Erreichbarkeit, Minimalbaum, EOM-Auswahl; Sonderfall gleicher Vektoren | `cluster::tests::{hdbscan_finds_groups_and_noise, identical_vectors_form_one_group, single_point_is_noise, fewer_points_than_min_size_is_noise, hdbscan_is_deterministic}`, `application/tests/cluster.rs::hdbscan_runs_without_threshold` |
| AC-6 | `Clustering` in der Konfiguration mit Validierung; `Method` kennt nur zwei Werte | `config::tests::{clustering_parameters_are_read_from_the_file, clustering_defaults_are_usable, unknown_clustering_method_is_rejected}`, `cli/tests/cluster.rs::{unknown_method_is_rejected, invalid_threshold_is_rejected}` |
| AC-7 | `replace_clusters` löscht je Modell und schreibt neu; Gruppen tragen Gesichts-Kennungen | `application/tests/cluster.rs::{run_stores_groups_and_replaces_on_second_run, stored_groups_carry_face_ids, largest_group_comes_first}`, `cli/tests/cluster.rs::cluster_run_is_repeatable` |
| AC-8 | `ClusterService` zählt; CLI druckt vier Zeilen, Pfade nur auf `debug` | `application/tests/cluster.rs::{summary_counts_noise_separately, empty_store_yields_empty_summary}`, `cli/tests/cluster.rs::summary_counts_and_quiet_log` |

## Sicherheit

- **Rein lokal und offline:** kein Modell, kein Netz, keine Datei — nur Vektoren aus der Datenbank.
- **Keine Bilder:** Die Gruppierung sieht ausschließlich Vektoren und Kennungen.
- **Pfade nur im ausführlichen Log:** Der Dienst protokolliert Zahlen; Pfade kommen hier gar nicht vor.
- **Determinismus als Eigenschaft:** Zwei Läufe auf demselben Bestand ergeben dieselben Gruppen und dieselben Nummern. Das ist getestet — wer Gruppierungen vergleicht, muss sich nicht mit Zufall auseinandersetzen.
- **Kein `unsafe`, keine neuen Abhängigkeiten.**

## Offene Punkte

- **Gleiche Abstände sind für HDBSCAN ein Sonderfall.** Sind alle Punkte gleich weit voneinander entfernt, hat die Hierarchie keine Stufen: Alle Knoten haben dieselbe Stabilität, und die Auswahl würde die Wurzel nehmen und alles verschmelzen. In den Tests wird das mit ungleichmäßigen Abständen umgangen; lauter identische Vektoren werden als eigener Fall abgefangen (eine Gruppe). Teilweise identische Vektoren (zwei gleiche, ein anderer) sind nicht abgefangen — das Verhalten ist dann von der Reihenfolge im Baum abhängig. Für echte Embeddings ist das unwahrscheinlich, für Duplikatfotos aber möglich; ein eigener Schritt müsste die Kernabstände dort um einen Mindestwert anheben.
- **Quadratische Laufzeit.** 100.000 Gesichter heißt rund 10¹⁰ Abstandsberechnungen; auf einem Kern sind das Stunden. Ein Index (HNSW, LSH) ist der nächste Schritt, wenn das stört — mit eigener Messung und eigener Entscheidung.
- **`threshold` wirkt nur bei `dbscan`.** Bei `hdbscan` bleibt der Wert unbenutzt; er wird trotzdem validiert, weil ein unsinniger Wert auf einen Denkfehler hinweist.
- **Keine Stabilität über Läufe.** Zwei Läufe vergeben dieselben Nummern nur bei gleichem Bestand; nach einem `scan` verschieben sich Kennungen, und die Gruppierung wird insgesamt neu berechnet. Eine stabile Identität von Gruppen braucht Namen — das ist `person-assignment`.
- **Nur mit dem Fixture-Vektor durchgespielt.** Die Kette läuft mit echtem Detektor (RetinaFace ResNet50, 20 Gesichter aus 26 Fotos) bis zum Clustering; die Trennschärfe ist damit nicht belegt, weil das Embedding-Fixture allen Gesichtern denselben Vektor gibt. Das braucht echte ArcFace-Gewichte und ist im PRD als Nicht-Ziel benannt.
