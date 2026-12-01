---
feature: bench
status: archived
archive-after:
touches:
  - crates/bench/**
  - Cargo.toml
  - Cargo.lock
  - Makefile
  - README.md
  - docs/prd/**
  - docs/design/**
  - docs/notes/**
release: 0.1.4
---

# Tech Spec — Benchmark-Gerüst für die Pipeline (`bench`)

Setzt das PRD `docs/prd/bench.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie
präzisieren, nie lockern.

## Architektur

Ein neues Crate `crates/bench` (Paket `photopersons-bench`) mit Bibliothek und Binary. Es ist
ein **Werkzeug, kein Layer**: Es hängt an den Adaptern, weil es sie messen soll, und der Kern
bekommt keine neue Abhängigkeit. `crates/domain` und `crates/application` bleiben unberührt —
`cargo tree --package photopersons-domain` ändert sich nicht, und der Architekturwächter
(`crates/domain/tests/arch.rs`) bleibt grün, ohne angefasst zu werden.

```text
corpus (Examples/, sortiert)
   │
   ├─ scan    FsPhotoSource::list + hash_all          Einheit: Datei
   ├─ decode  vision::decode(bytes, format)           Einheit: Datei
   ├─ detect  OnnxDetector::detect(ImageRef)          Einheit: Datei
   ├─ embed   FaceEmbedder::embed(ImageRef, face)     Einheit: Gesicht
   └─ cluster domain::dbscan / hdbscan                Einheit: Vektor
```

Die Reihenfolge ist fest und folgt der Pipeline. Sie ist keine Abhängigkeitskette, mit einer
Ausnahme: `embed` braucht die Gesichter aus `detect`. Läuft `detect` nicht, wird `embed`
übersprungen — mit diesem Grund, nicht mit einem leeren Ergebnis.

**Warum `detect` die Datei bekommt und nicht das dekodierte Bild.** Weil der Port es so
verlangt: `FaceDetector::detect` nimmt `ImageRef`, also die kodierten Bytes, und dekodiert
selbst. Ein Benchmark, der die Dekodierung herausrechnet, misst einen Aufruf, den die
Pipeline nie macht. Dieselbe Überlegung gilt für `embed`: Es dekodiert das Foto je Gesicht
erneut — das ist der heutige Ist-Zustand, und genau deshalb ist die Zahl für die
Embedding-Kategorie interessant.

## Schnittstellen

### Bibliothek

Damit die Akzeptanzkriterien prüfbar sind, liegt die Logik in der Bibliothek und `main.rs`
bleibt Abbildung von Argumenten auf Aufrufe und Ausgabe (`constitution.md`, Architektur 8).

```rust
/// Eine Stufe des Laufs, in fester Reihenfolge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage { Scan, Decode, Detect, Embed, Cluster }

/// Das Ergebnis einer Stufe über alle Wiederholungen.
#[derive(Debug, Clone)]
pub struct StageReport {
    pub stage: Stage,
    /// Versuchte Einheiten (Dateien, Gesichter, Vektoren).
    pub items: u64,
    /// Einheiten, die einzeln scheiterten; sie beenden die Stufe nicht.
    pub failed: u64,
    pub repeats: u32,
    /// Median über die Wiederholungen; `None`, wenn übersprungen.
    pub median_ms: Option<f64>,
    pub per_item_ms: Option<f64>,
    pub best_ms: Option<f64>,
    /// Grund des Überspringens; `None`, wenn gelaufen.
    pub skipped: Option<String>,
}

/// Kopf des Berichts: womit wurde gemessen, nicht was.
#[derive(Debug, Clone)]
pub struct Environment {
    pub version: &'static str,
    pub platform: String,
    pub backend: String,
    pub repeats: u32,
    pub corpus: String,
    pub files: u64,
    pub models: String,
}

pub struct BenchRequest {
    pub corpus: PathBuf,
    pub repeats: u32,
    pub cluster_faces: usize,
}

pub fn run(request: &BenchRequest, config: &Config) -> Result<Report, BenchError>;
```

`StageReport` trägt `best_ms` zusätzlich zum Median, weil der Median allein nicht zeigt, ob
die Maschine während des Laufs gestört war. Der **berichtete** Wert ist der Median (AC-7);
`best_ms` ist Kontext.

### CLI

```text
photopersons-bench [--config <TOML>] [--corpus <DIR>] [--repeats N]
                   [--cluster-faces N] [--stage <NAME>]... [--json]
```

| Argument | Vorgabe | Bedeutung |
|---|---|---|
| `--config` | `photopersons.toml` | Modelle, Backend, Clustering-Einstellungen |
| `--corpus` | `Examples` | Eingabesatz |
| `--repeats` | `3` | Wiederholungen je Stufe; Median wird berichtet |
| `--cluster-faces` | `2000` | synthetische Vektoren für die Cluster-Stufe |
| `--stage` | alle | Stufe wiederholbar; für eine einzelne Messung |
| `--json` | aus | maschinenlesbare Ausgabe |

### Ausgabe

```text
photopersons-bench 0.1.3
plattform   macos aarch64, 10 kerne
backend     auto → coreml
korpus      26 dateien aus Examples
modelle     retinaface_r50.onnx, arcfaceresnet100-8.onnx (geladen in 2100 ms)
wiederholungen 3

stufe     einheiten  fehlgeschlagen  median      je einheit  bester
scan            26               0    12,4 ms      0,48 ms   12,1 ms
decode          26               1   915,4 ms     35,2 ms  910,0 ms
detect          26               1  4238,0 ms    163,0 ms 4200,0 ms
embed           20               0  1780,0 ms     89,0 ms 1760,0 ms
cluster       2000               0   480,0 ms      0,24 ms  470,0 ms
```

Die Zeile `backend` nennt den verlangten **und** den gewählten Ausführungsort
(`auto → coreml`), weil `auto` allein nichts über die gemessene Zahl sagt. Die Zeile
`modelle` nennt die Ladezeit getrennt: Sie ist Startkosten und gehört nicht in die Stufe
`embed`, sonst verdeckt ein 2-Sekunden-Modellstart eine 89-Millisekunden-Zahl.

## Datenmodell

Keine Änderung an Bestand, Schema oder Konfiguration. Der Lauf öffnet keine Datenbank.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test (`crates/bench/tests/harness.rs`) |
|---|---|---|
| AC-1 | `Stage` als feste Aufzählung, `run` erzeugt je Stufe genau einen Bericht in dieser Reihenfolge | `stages_run_in_pipeline_order` |
| AC-2 | `detect`/`embed` prüfen die Modelldatei vor dem Laden und setzen `skipped` mit Pfad | `missing_model_skips_the_stage_and_names_the_path` |
| AC-3 | `corpus::list` sortiert nach Dateinamen; `scan`/`decode` öffnen nur lesend | `corpus_is_sorted_and_untouched` |
| AC-4 | `Report::to_json` mit fester Feldmenge je Stufe | `json_field_set_is_stable` |
| AC-5 | `synthetic::vectors` mit festem Startwert; `cluster` zweimal → gleiche Gruppen | `cluster_is_reproducible_without_models` |
| AC-6 | `Environment` im Kopf, in Tabelle und JSON | `environment_header_names_version_platform_backend_repeats` |
| AC-7 | `report::median` als berichteter Wert | `median_ignores_a_single_outlier` |

**AC-4 wurde gegenüber dem PRD präzisiert:** Das Feld `failed` gehört zur Feldmenge. Ohne es
wäre eine Stufe mit einer unlesbaren Datei nicht von einer sauberen zu unterscheiden — der
Lauf über `Examples/` hat genau eine solche (das HEIC-Foto). `items` bleibt die Zahl der
versuchten Einheiten, `failed` die der gescheiterten; die Summe ist die Zahl der Dateien.

### Was die Tests nicht prüfen

Keine Millisekundenzahl. Ein Test, der `median_ms > 0` prüft, wäre grün, sobald irgendetwas
gerechnet wurde, und ein Test auf eine Obergrenze wäre auf fremder Hardware rot. Geprüft
wird, dass die Stufen laufen, ihre Einheiten zählen und die Ausgabeform stimmt — die Zahl
selbst ist der Zweck des Werkzeugs, nicht seine Zusicherung.

Jeder Test in `crates/bench/tests/harness.rs` wurde gegen den Zustand vor seiner Umsetzung
rot gesehen; das Ergebnis steht in der Messnotiz.

**Die Tests erzeugen ihre Bilder selbst.** Zwei 1×1-PNG als Bytefolge im Quelltext, kein
Griff nach `Examples/`: Dieses Verzeichnis ist **nicht versioniert** (`constitution.md`,
Security 8), und ein Test, der ohne den lokalen Bestand nicht läuft, prüft in CI nichts —
er überspringt sich selbst, und das ist die Art grüner Test, die nichts fängt. Der erste
CI-Lauf dieses Features ist genau daran gescheitert; nachgeprüft wurde die Korrektur, indem
`Examples/` vor dem Testlauf weggeschoben wurde.

## Korpus und synthetische Vektoren

**Korpus.** `corpus::list` liest das Verzeichnis, filtert über `ImageFormat::from_extension`
(lowercase), sortiert nach Dateiname und liefert Pfad und Format. `Examples/` enthält 25 JPEG
und ein HEIC; das HEIC ist nicht dekodierbar (`docs/arc42.md`, Risiken) und erscheint deshalb
als `failed` in `decode`, `detect` und `embed` — nicht als Abbruch.

**Synthetische Vektoren.** 50 Personen mit je `cluster_faces / 50` Gesichtern, 512
Dimensionen, erzeugt von einem festen linearen Kongruenzgenerator (Startwert
`0x5EED_2026`, damit der Wert im Code sichtbar ist). Jede Person hat einen Basisvektor auf
der Einheitskugel, jedes Gesicht eine Störung von 0,08 in eine eigene Richtung. Die
Abstände, die daraus folgen, hält ein Unit-Test in `synthetic.rs` fest; damit ist der Lauf
reproduzierbar (AC-5) und die Verteilung belegt statt behauptet.

## Fehlerbehandlung

| Fall | Verhalten |
|---|---|
| Korpusverzeichnis fehlt | Abbruch mit Pfad, Rückgabewert ≠ 0 |
| Konfiguration fehlt/ungültig | Abbruch mit Pfad und Feld (`ConfigError`) |
| Modelldatei fehlt | Stufe übersprungen, Grund und Pfad im Bericht |
| Modell lädt nicht | Stufe übersprungen, Meldung des Adapters im Grund |
| eine Datei ist unlesbar | `failed += 1`, Stufe läuft weiter |
| Stufe ergibt 0 Einheiten | keine Dauer berichtet, Grund „keine Einheiten" |

Ein leeres Ergebnis ist ein Ergebnis und wird als solches benannt — dieselbe Regel, die
`clustering-plugin` für Rauschen aufgestellt hat.

## Sicherheit

- Der Lauf liest nur unter dem übergebenen Korpuspfad (Security 5) und schreibt keine Datei.
- Die Ausgabe nennt Dateinamen und Zahlen, keine Bildinhalte, keine Embeddings, keine
  Personennamen (Security 3). Die Cluster-Stufe benutzt synthetische Vektoren, sieht also
  keine echten Gesichter.
- Kein Netzwerkzugriff (Security 1). Die Modelle werden, wenn vorhanden, lokal geladen.

## Offene Punkte

- **Die Übersetzung `Config` → `DetectorSettings`/`EmbedderSettings` wird dupliziert.** Sie
  steht heute privat in `crates/cli/src/lib.rs` (`detector_settings`, `embed`). Ein
  gemeinsamer Ort wäre `crates/infrastructure`, das dann aber an `photopersons-adapter-vision`
  hinge — eine neue Kante in der Schichtung für 35 Zeilen. Die Duplizierung ist hier das
  kleinere Übel; wer sie auflöst, tut das in einem eigenen Feature mit eigener Entscheidung.
- **Kein Gate.** Dieses Feature liefert die Zahl. Ob ein Rückgang den Merge blockiert, ist
  eine eigene Entscheidung (ADR) und braucht eine belastbare Schwelle über mehrere Läufe.
- **Der Korpus ist klein.** 26 Fotos reichen für Durchsatz je Einheit, nicht für eine
  Aussage über 100.000 Fotos. Die Hochrechnung steht in der Messnotiz als Hochrechnung, nicht
  als Messung.
- **Ein Lauf je Maschine.** Ein Vergleich zwischen Maschinen braucht dieselbe Bauart
  (Release, gleiches Backend, gleiche Modelle); der Kopf der Ausgabe nennt die Angaben, die
  dafür nötig sind, aber ein automatischer Abgleich fehlt bewusst.
