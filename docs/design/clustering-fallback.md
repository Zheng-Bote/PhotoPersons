---
feature: clustering-fallback
status: implemented
archive-after:
touches:
  - crates/**
  - README.md
---

# Tech Spec — Sichtbarer Rückfall von HDBSCAN auf DBSCAN (`clustering-fallback`)

Setzt das PRD `docs/prd/clustering-fallback.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Eine Entscheidung, drei Stellen:

```text
[clustering] hdbscan_min_faces     (Konfiguration, Vorgabe 200)
        │
        ▼
domain::cluster::effective_method(requested, faces, min_faces) -> Method
        │                                   (reine Funktion, const fn)
        ▼
application::ClusterService::run       wählt das Verfahren, protokolliert den Rückfall
        │
        ├── adapter-sqlite: clusters.method = tatsächliches Verfahren
        └── cli: Zeile `verfahren:` mit Grund
```

`effective_method` ist eine `const fn` über drei Zahlen. Das ist Absicht: Die Entscheidung soll nicht von Datenbank, Konfiguration oder Log abhängen, damit sie in vier Zeilen prüfbar ist — inklusive beider Seiten des Grenzwerts.

## Schnittstellen

**Kern:**

```rust
pub const fn effective_method(requested: Method, faces: usize, min_faces: usize) -> Method
```

Regel:

- `requested == Dbscan` → `Dbscan` (unverändert).
- `requested == Hdbscan` und `min_faces > 0` und `faces < min_faces` → `Dbscan`.
- sonst → `Hdbscan`.

`min_faces == 0` schaltet den Rückfall ab. Das ist die einzige Ausnahme, und sie ist explizit: Wer HDBSCAN auf einem kleinen Bestand will, schreibt es hin.

**Konfiguration:**

```toml
[clustering]
hdbscan_min_faces = 200   # 0 schaltet den Rückfall ab
```

Validierung: `1` wird abgelehnt (`entweder 0 oder mindestens 2`) — ein Rückfall ab einem Gesicht ist keine Regel, sondern ein Tippfehler.

**Zusammenfassung** (`ClusterSummary`): neue Felder `requested: Method` und `method: Method`, dazu `fell_back()`. Bestehende Felder unverändert.

**CLI-Ausgabe** — bei Rückfall:

```text
verfahren:   dbscan (angefordert hdbscan, zu wenige gesichter für eine stabile hierarchie)
```

ohne Rückfall:

```text
verfahren:   hdbscan
```

**Log:** eine `warn!`-Zeile mit `requested`, `actual`, `faces`, `min_faces`. Bewusst `warn` und nicht `info`: Es ist eine Abweichung von der Anforderung, und sie soll auch bei `RUST_LOG=warn` sichtbar sein.

## Datenmodell

Keine Schema-Änderung. `clusters.method` bekommt lediglich den tatsächlich ausgeführten Wert — die Spalte existierte bereits.

Das ist die dritte Sichtbarkeitsstufe: Wer später fragt, womit eine Gruppe entstanden ist, liest den tatsächlichen Wert, nicht den gewünschten.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `effective_method` mit `faces < min_faces` bzw. `>= min_faces`; `ClusterService` verwendet das Ergebnis | `cluster::tests::fallback_applies_below_the_minimum`, `application/tests/cluster.rs::{fallback_switches_to_dbscan_on_small_bestand, hdbscan_runs_above_the_minimum}` |
| AC-2 | `min_faces == 0` schaltet den Rückfall ab | `cluster::tests::zero_minimum_disables_the_fallback`, `application/tests/cluster.rs::zero_minimum_keeps_hdbscan`, `cli/tests/cluster.rs::zero_minimum_reports_plain_hdbscan` |
| AC-3 | `ClusterSummary::{requested, method, fell_back}`, `warn!` im Dienst, `clusters.method` = ausgeführtes Verfahren, CLI-Zeile | `application/tests/cluster.rs::{fallback_switches_to_dbscan_on_small_bestand, fallback_is_logged}`, `cli/tests/cluster.rs::output_names_the_effective_method` |
| AC-4 | `effective_method` gibt bei `Dbscan` unverändert zurück; `ClusterService` verzweigt nicht | `cluster::tests::dbscan_is_never_redirected`, `application/tests/cluster.rs::requested_dbscan_is_untouched` |
| AC-5 | `Clustering::hdbscan_min_faces` mit Vorgabe 200 und Prüfung auf `!= 1` | `config::tests::{clustering_fallback_default_is_documented, clustering_fallback_value_is_validated}` |

## Sicherheit

Nicht berührt. Kein Netzwerk, keine Dateien, keine neuen Abhängigkeiten im Produktivcode. `tracing-subscriber` kommt als Dev-Abhängigkeit der Anwendungsschicht hinzu, damit ein Test die Log-Zeile prüfen kann.

## Offene Punkte

- **Die Schwelle 200 ist gesetzt, nicht gemessen.** Aus 20 Gesichtern lässt sich ableiten, dass HDBSCAN dort versagt, nicht ab wann es zuverlässig ist. 200 ist konservativ: Bei 50 Personen mit je vier Gesichtern liegt man darunter, bei einem echten Bestand weit darüber. Eine belastbare Kurve bräuchte mehrere Bestände mit bekannten Personen.
- **Der Rückfall benutzt den DBSCAN-Schwellwert unverändert.** Wer `threshold = 0.45` konfiguriert hat und auf den Rückfall trifft, bekommt DBSCAN mit 0,45 — auf den gemessenen Daten funktioniert das (Plateau 0,45–0,75), aber es ist Zufall, dass die Vorgabe passt. Ein eigener Schwellwert für den Rückfall wäre eine weitere Stellschraube; solange niemand sie braucht, ist eine weniger besser.
- **Nur HDBSCAN fällt zurück.** Ein Rückfall in die andere Richtung (DBSCAN → HDBSCAN bei großem Bestand) wäre übergriffig: Wer DBSCAN wählt, will einen festen Radius.
- **Der Rückfall ist pro Lauf.** Wächst der Bestand über die Schwelle, läuft beim nächsten `cluster` HDBSCAN — und kann die Gruppen anders schneiden. Das ist die bestehende Eigenschaft „ein Lauf clustert neu" und bleibt so.
- **Gemessen nach dem Umbau:** Auf den 20 echten Gesichtern mit `method = "hdbscan"` läuft jetzt DBSCAN — 0 Verletzungen statt 1–2, Trennlücke +0,412 statt +0,07, und das nächste Rauschgesicht liegt 0,778 statt 0,149 von einer Gruppe entfernt. Der Rückfall behebt genau den gemessenen Defekt.
