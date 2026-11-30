---
feature: clustering-plugin
status: archived
archive-after:
touches:
  - wit/clusterer.wit
  - crates/domain/**
  - crates/application/**
  - crates/adapter-plugin/**
  - crates/infrastructure/**
  - crates/cli/**
  - plugins/**
  - docs/prd/**
  - docs/design/**
  - docs/notes/**
  - README.md
  - docs/arc42.md
release: 0.1.3
---

# Tech Spec — Clustering als Plugin-Kategorie (`clustering-plugin`)

Setzt das PRD `docs/prd/clustering-plugin.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Der Anwendungsfall kannte das Verfahren bisher als freie Funktion. Er bekommt einen
Port, den wahlweise der eingebaute Code oder ein Plugin belegt:

```text
cli::cluster
  └─► ClusterService ──► ClusterStore (Bestand)
        └─► Option<&dyn Clusterer>
              ├─ None            → domain::cluster::{dbscan,hdbscan}   (wie heute)
              └─ WasmClusterer   → wit/clusterer.wit → Wasmtime        (adapter-plugin)
```

`domain` bleibt frei von Wasmtime: Der Port steht in `ports.rs`, die Laufzeit im
Adapter. Der bestehende Architekturtest (`crates/domain/tests/arch.rs`) prüft, dass
`adapter-plugin` nicht in `domain` oder `application` auftaucht — er bleibt unverändert
gültig.

**Die Rückfallregel bleibt im Kern.** `effective_method` entscheidet vor dem Aufruf,
welches Verfahren läuft; das Plugin bekommt das Ergebnis dieser Entscheidung, nicht die
Anfrage. So bleibt die gemessene Regel (`hdbscan_min_faces`) an einer Stelle, und ein
Plugin kann sie nicht umgehen.

## Schnittstellen

### Port (`crates/domain/src/ports.rs`)

```rust
pub struct ClusteringRequest<'a> {
    pub method: Method,               // das wirksame Verfahren
    pub threshold: f32,               // Kosinusabstand
    pub settings: ClusterSettings,    // min_points, min_cluster_size
    pub points: &'a [(FaceId, Embedding)],
}

pub trait Clusterer: Send + Sync {
    fn method_name(&self) -> &str;
    fn cluster(&self, request: ClusteringRequest<'_>)
        -> Result<Labels, ClusteringError>;
}
```

`Labels` bleibt die gemeinsame Form: Ein Plugin liefert nichts, was der Kern nicht auch
selbst erzeugen könnte.

### Prüfung der Antwort (`crates/domain/src/cluster.rs`)

```rust
impl Labels {
    pub fn from_answers(
        points: &[FaceId],
        answers: &[(FaceId, Option<u32>)],
    ) -> Result<Self, ClusteringError>;
}
```

Geprüft wird, statt repariert zu werden:

| Fall | Ergebnis |
|---|---|
| Gesicht in der Antwort, das nicht übergeben wurde | `Invalid`, Meldung nennt die Kennung |
| Gesicht zweimal in der Antwort | `Invalid`, Meldung nennt die Kennung |
| Gesicht fehlt in der Antwort | `Invalid`, Meldung nennt die Kennung |
| Gruppennummern mit Lücke (0, 2) | `Invalid`, Meldung nennt die Lücke |

Die Zuordnung erfolgt über die **Kennung**, nicht über die Position: Ein Plugin darf
die Liste umsortieren, ohne dass Gruppen verrutschen. Das ist AC-2 und der Grund, warum
die Antwort Kennungen trägt statt nur Indizes.

### WIT (`wit/clusterer.wit`)

```wit
package photopersons:clusterer@0.1.0;

interface types {
  enum method { dbscan, hdbscan }
  record settings { min-points: u32, min-cluster-size: u32, threshold: f32 }
  record point { face: u64, values: list<f32> }
  record assignment { face: u64, group: option<u32> }
}

world clusterer {
  use types.{method, settings, point, assignment};
  export cluster: func(method: method, settings: settings, points: list<point>)
    -> result<list<assignment>, string>;
}
```

Eigene ABI-Version `photopersons:clusterer@0.1.0`, unabhängig von
`photopersons:formatter@0.1.0`: Zwei Kategorien dürfen sich einzeln weiterentwickeln.
`option<u32>` ist die WIT-Form von `None` = Rauschen; Gruppen werden ab 0 lückenlos
nummeriert.

### Konfiguration (`crates/infrastructure/src/config.rs`)

```toml
[plugins]
clustering = "/pfad/zu/cluster.wasm"   # leer = eingebautes Verfahren
fuel = 100000000
memory_mb = 256                        # Vektoren brauchen Platz
```

`fuel` und `memory_mb` gelten weiter für beide Kategorien. Die Validierung prüft jetzt
beide Pfade: Ist irgendeine Kategorie gesetzt, müssen Fuel und Speicher größer als null
sein.

### Speichergrenze (AC-4)

`WasmClusterer` rechnet **vor** dem Aufruf:

```text
bedarf ≈ punkte × (dimension × 4 Byte + 16 Byte Kennung/Rahmen)
```

Übersteigt der Bedarf `memory_mb`, wird das Plugin nicht aufgerufen; die Meldung nennt
Bestand, Bedarf und Grenze. Das ist eine Schätzung, keine Zusage — sie ist bewusst
großzügig, damit der Abbruch im Gast die Ausnahme bleibt. Der Grund steht in der
Lehre aus `plugin-system`: Grenzen werden am Zustand erkannt, nicht am Fehlertext eines
Abbruchs.

Bei 512 Dimensionen sind das rund 2 KB je Gesicht: 10.000 Gesichter ≈ 20 MB,
100.000 Gesichter ≈ 200 MB. Deshalb steht im README ein eigener Absatz, und die Vorgabe
bleibt bei 64 MB, also ausdrücklich zu klein für große Bestände — wer ein Plugin
konfiguriert, muss die Grenze setzen.

## Datenmodell

Keine Änderung. `clusters.method` speichert künftig auch den Namen eines Plugins
(`WasmClusterer::method_name`), damit nachvollziehbar bleibt, womit eine Gruppe
entstanden ist.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `Labels::from_answers` prüft Kennungen und Nummerierung | `domain`: `labels_from_answers_*` (vier Fälle) |
| AC-2 | Antwort wird über `FaceId` zugeordnet; WIT trägt Kennungen | `domain`: `answers_are_matched_by_id_not_position`; `adapter-plugin`: `groups_reach_the_host` |
| AC-3 | `Invalid` mit Kennung; `ClusterService` speichert erst nach Erfolg | `domain`: drei Fehlerfälle; `application`: `failed_clusterer_persists_nothing` |
| AC-4 | Vorabprüfung gegen `memory_mb` | `adapter-plugin`: `too_large_store_is_refused_before_the_call` |
| AC-5 | `clusterer: None` → unveränderter Pfad | `application`: `without_plugin_the_builtin_runs`; `cli`: `cluster_without_plugin_reports_method` |

## Sicherheit

- Ein Clustering-Plugin erhält **Embeddings** — biometrische Daten. Es läuft im selben
  Prozess, ohne Datei-, Netz- oder Umgebungszugriff; dieselbe `WasiCtx` wie beim
  Formatter. Damit gilt: nichts verlässt das Gerät, aber ein Plugin *sieht* die
  Vektoren. Das steht im README, nicht nur im PRD.
- Fuel und Speicher wie beim Formatter; zusätzlich die Vorabprüfung, damit ein großer
  Bestand nicht in einen Abbruch mitten im Gast läuft.
- Logs nennen Plugin-Pfad, Verfahren und Zahlen — keine Vektoren
  (`constitution.md`, Security 3).

## Offene Punkte

- **Eine ABI-Version je Kategorie** (hier `@0.1.0`) ist die naheliegende Wahl, aber
  nicht entschieden: Ob es je eine gemeinsame Version über alle Kategorien geben soll,
  ist eine Frage für das nächste Feature.
- **`min_points` und `min_cluster_size` sind Kernbegriffe.** Ein Spectral-Verfahren
  kennt sie nicht. Sie stehen trotzdem in der Schnittstelle, weil sie heute aus der
  Konfiguration kommen und ein Plugin sie ignorieren darf — ignorieren ist erlaubt,
  umdeuten nicht.
- **Die Speicherschätzung ist grob.** Sie zählt Rahmen und Kennungen pauschal mit
  16 Byte. Für eine echte Zusage bräuchte es eine Messung mit großen Beständen; die
  gibt es nicht, und sie ist hier nicht versprochen.
