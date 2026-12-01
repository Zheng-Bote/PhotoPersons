---
feature: embedding-plugin
status: archived
archive-after:
touches:
  - wit/**
  - crates/adapter-plugin/**
  - crates/cli/**
  - crates/infrastructure/**
  - plugins/**
  - photopersons.toml
  - README.md
  - docs/prd/**
  - docs/design/**
  - docs/notes/**
release: 0.1.4
---

# Tech Spec — Embedding als Plugin-Kategorie (`embedding-plugin`)

Setzt das PRD `docs/prd/embedding-plugin.md` um. Die Verfassung hat Vorrang; diese Tech Spec
darf sie präzisieren, nie lockern.

## Architektur

```text
Bildbytes ──► decode ──► align (Landmarken → Vorlage) ──► Ausschnitt 112×112 RGB
                                                              │
                                                              ▼  37 632 Bytes
                                                     [ Gast: load, embed ]
                                                              │
                                                              ▼  512 f32
                              prüfen, normieren ──► Embedding ──► Bestand
```

Der erste Teil ist derselbe Code, den `ArcFaceEmbedder` benutzt: `decode`, `Similarity::to_template`,
`crop_aligned`. Der Adapter bindet `photopersons-adapter-vision` ein, statt die Geometrie ein
zweites Mal zu schreiben — **eine** Umsetzung der Ausrichtung ist die Bedingung dafür, dass
ein Plugin-Vektor und ein Kern-Vektor vergleichbar bleiben.

Das ist eine waagerechte Kante zwischen zwei Adaptern. Sie ist bewusst: Die Alternative wäre
ein neuer Port `FaceAligner` im Kern für eine Funktion, die der Kern schon hat. Die
Schichtregel verbietet nur Abhängigkeiten nach außen aus Kern und Anwendung; zwischen
Adaptern ist sie hier der kürzere Weg zu einer Wahrheit.

## Schnittstellen

### WIT

```wit
package photopersons:embedder@0.1.0;

interface types {
  record settings { size: u32, dimensions: u32 }
}

world embedder {
  use types.{settings};
  export load: func(model: list<u8>, settings: settings) -> result<u32, string>;
  export embed: func(crop: list<u8>) -> result<list<f32>, string>;
}
```

**Warum `embed` Rohbytes nimmt und keine normalisierten `f32`.** Wie ein Modell seine Eingabe
normalisiert, weiß das Modell. Der Kern liefert `(pixel)`, nicht `(pixel − mean) / std`; ein
anderes Modell mit anderem Mittelwert wäre sonst gezwungen, die Werte zurückzurechnen. Roh
sind es außerdem 37 KB statt 150 KB.

**Warum `load` die Dimension zurückgibt.** Der Host kennt die erwartete Dimension aus der
Konfiguration. Weicht sie ab, ist das ein Konfigurationsfehler, der beim Start auffällt — und
nicht bei jedem Gesicht erneut.

### Rust

```rust
pub struct EmbedSettings {
    pub size: u32,
    pub dimensions: usize,
    pub fuel: u64,
    pub memory_bytes: usize,
}

impl WasmEmbedder {
    pub fn load(
        path: impl AsRef<Path>,
        model_bytes: &[u8],
        model_label: &str,
        settings: EmbedSettings,
    ) -> Result<Self, PluginError>;

    pub fn path(&self) -> &Path;
}

impl FaceEmbedder for WasmEmbedder { /* embed, model_name */ }
```

Neue Fehlervariante `PluginError::NotReady { path, reason }`: Die Komponente lädt, aber `load`
im Gast scheitert. Der Unterschied zu `NotAComponent` ist der Unterschied zwischen „kein
Plugin" und „Plugin ohne Modell" — beide enden anders im Protokoll.

### CLI

```rust
pub fn select_embedder(config: &Config) -> Result<Box<dyn FaceEmbedder>, CliError>;
```

Öffentlich, damit die Wahl prüfbar ist: Ob ein Plugin benutzt wird, sieht im Protokoll sonst
gleich aus, egal was passiert (AC-1).

## Lebensdauer: der Unterschied zu den anderen Kategorien

Formatter und Gruppierung bauen je Aufruf einen frischen `Store`. Das ist möglich, weil ihr
Zustand klein ist. Ein Embedding-Gast lädt Gewichte von hunderten Megabyte; ein frischer
`Store` je Gesicht wäre kein Plugin, sondern ein Bremsklotz.

`WasmEmbedder` hält deshalb **einen** `Store` samt Instanz in einem `Mutex` über seine
Lebensdauer. Die Sandbox bleibt dieselbe — keine Verzeichnisse, keine Umgebung, keine
Argumente, gleiche Grenzen —, sie lebt nur länger. Fuel wird vor jedem Aufruf neu gesetzt.

Die Folge, die im PRD steht: Zwei Plugins in einem Lauf teilen sich keine Instanz, aber ein
Plugin sieht alle Gesichter eines Laufs nacheinander. Ein Gast, der Zustand zwischen Aufrufen
sammelt, kann das tun; das ist bei einem Modell sogar erwünscht und bei einem Formatter
verboten.

## Modellname

`<plugin-stem>+<modell-stem>`, etwa `embed-demo+arcfaceresnet100-8`. Der Name landet an jedem
gespeicherten Vektor und entscheidet, welche Vektoren vergleichbar sind. Zwei Plugins mit
demselben Dateinamen, aber verschiedenen Gewichten dürfen nicht dieselben Vektoren erzeugen
und sich für gleich halten.

## Prüfungen im Host

| Prüfung | Warum hier und nicht im Gast |
|---|---|
| Dimension gleich `settings.dimensions` | Ein Gast kann sich irren; die Zahl steht in der Konfiguration |
| alle Werte endlich | `NaN` in einem Vektor vergiftet jeden späteren Abstandsvergleich |
| Länge ungleich null | Aus dem Nullvektor lässt sich kein Winkel bilden; `Embedding::new` prüft das nicht |
| Normierung auf eins | „Über den Winkel vergleichen" ist eine Zusage des Kerns, kein Plugin-Vertrag |

`Embedding::new` prüft zusätzlich gegen `EMBEDDING_DIMENSIONS` (512). Beide Prüfungen bleiben:
Die eine achtet auf die Konfiguration, die andere auf die Konstante des Kerns. Sie
überschneiden sich, widersprechen sich aber nie — 512 ist die Vorgabe für beide.

## Datenmodell

Keine Änderung. Neue Konfigurationsschlüssel:

```toml
[plugins]
embedding = ""            # Pfad zur Komponente; leer = eingebautes ArcFace
embedding_model = ""      # Gewichte für die Komponente; leer = der Gast bekommt keine
```

`embedding_model` ist getrennt von `models.embedding`, weil ein Plugin ein **anderes** Modell
benutzen darf als der Kern. Das ist der Zweck der Kategorie.

## Grenzen

Die Vorgaben `fuel = 100_000_000` (rund 64 ms) und `memory_mb = 64` reichen für keinen Gast,
der ein Modell ausführt. Gemessen: tract + ArcFace braucht mehr als 1 GB. Wer die Kategorie
nutzt, hebt `memory_mb` in seiner Konfiguration an — und hebt sie damit für alle Plugins an.
Das steht in der README als Satz, nicht als Fußnote, weil es die Sandbox aller Kategorien
betrifft.

Ein Gast, der die Grenze reißt, bekommt eine Meldung, die Limit und Plugin nennt
(`failure_message`, dieselbe Einordnung wie bei den anderen Kategorien: über den
`Store`-Zustand, nicht über den Fehlertext — der unterscheidet sich je Plattform).

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | Verzweigung in `select_embedder`; kaputtes Plugin ist ein Fehler | `cli`: `plugin_is_chosen_when_configured_and_builtin_otherwise`, `broken_plugin_does_not_fall_back_silently` |
| AC-2 | `crop_aligned` mit `self.size`, Rohbytes an den Gast | `adapter-plugin`: `crop_reaches_the_plugin_in_the_declared_size` |
| AC-3 | Längenprüfung in `accept` | `adapter-plugin`: `wrong_dimension_is_rejected` |
| AC-4 | Endlichkeits- und Nullprüfung in `accept` | `adapter-plugin`: `non_finite_and_zero_vectors_are_rejected` |
| AC-5 | Division durch die Norm in `accept` | `adapter-plugin`: `vector_is_normalized_to_unit_length` |
| AC-6 | Fehlertext mit Pfad; `failure_message` für Trap | `adapter-plugin`: `plugin_error_and_fuel_limit_are_reported_with_the_plugin` |
| AC-7 | `NotReady` aus `load` | `adapter-plugin`: `failing_load_is_an_error_at_start`, `mismatched_dimension_at_load_is_an_error_at_start` |

Alle sieben wurden gegen den Zustand vor ihrer Umsetzung rot gesehen; die Ergebnisse stehen in
der Messnotiz.

## Das Prüfplugin

`plugins/embed-demo/` rechnet kein Embedding. Es streut die Ausschnitt-Bytes in einen Vektor,
damit der Host etwas Geprüftes prüfen kann. Damit **ein** Fixture alle Ablehnungen abdeckt,
wählt das erste Byte der übergebenen Gewichte den Fall (`d` falsche Länge, `n` NaN, `z`
Nullvektor, `e` Fehlermeldung, `l` Endlosschleife, `f` `load` scheitert).

Das ist ein Prüfmittel, kein Beispiel: Wer ein Plugin schreiben will, liest
`plugins/README.md` und nicht diesen Schalter. Der Schalter steht dort trotzdem — ein
Fixture mit versteckten Fällen wäre ein Test, der sich selbst nicht erklären kann.

## Offene Punkte

- **Ein echtes Embedding-Plugin fehlt als Beispiel.** Der tract-Gast aus der Messung liegt
  nicht im Repo: 18,5 MB Komponente, mehr als 1 GB Speicher, rund 845 ms je Gesicht. Er wäre
  als Beispiel teurer als der Nutzen; die Zahlen und der Aufbau stehen in der Notiz.
- **Das Modell geht einmal durch die Grenze.** 248 MB, gemessen 1,25 s Ladezeit. Bei jedem
  Start. Ein Zwischenspeicher auf der Platte wäre eine eigene Entscheidung — er müsste
  fragen, ob der Gast ihn lesen darf, und die Sandbox sagt nein.
- **Ein Gast kann ein schlechtes Modell liefern.** Die Gruppen zeigen es, keine Zahl. Ob das
  Werkzeug eine Qualitätsprüfung braucht, ist eine eigene Frage.
- **Kein Detektor-Plugin.** `ort` übersetzt nicht nach wasm; ob tract dort trägt, ist nicht
  gemessen. Der Detektor ist der Engpass — dort zählt jede Millisekunde doppelt.
