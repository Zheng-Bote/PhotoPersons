# Beispiel-Plugins

Vier kleine Gäste, die den Plugin-Host prüfen. Sie sind **eigene Crates außerhalb
des Workspace** (`[workspace]` in ihrer `Cargo.toml`), damit `cargo test` im
Hauptprojekt nicht versucht, sie für `wasm32-wasip2` zu bauen.

| Verzeichnis | Zweck |
|---|---|
| `export-csv/` | Gibt den Bestand als CSV aus — das Beispiel für ein echtes Plugin |
| `export-fs/` | Versucht, eine Datei zu schreiben, und muss scheitern — Gegenprobe für die Sandbox |
| `foreign-abi/` | Bietet eine andere Schnittstelle an — Gegenprobe für die ABI-Prüfung |
| `cluster-demo/` | Gruppiert über `wit/clusterer.wit` — das Beispiel für eine zweite Kategorie |
| `embed-demo/` | Prüft die Embedding-Kategorie über `wit/embedder.wit` — kein Modell, kein Embedding |

## Bauen

Voraussetzung: das Ziel `wasm32-wasip2`.

```bash
rustup target add wasm32-wasip2

for plugin in export-csv export-fs foreign-abi cluster-demo embed-demo; do
    ( cd "plugins/$plugin" && cargo build --target wasm32-wasip2 --release )
done
```

Die gebauten Komponenten heißen `photopersons_plugin_<name>.wasm`. Für die Tests
liegen sie als Fixtures unter `crates/adapter-plugin/fixtures/`:

```bash
cp plugins/export-csv/target/wasm32-wasip2/release/photopersons_plugin_export_csv.wasm \
   crates/adapter-plugin/fixtures/export-csv.wasm
cp plugins/export-fs/target/wasm32-wasip2/release/photopersons_plugin_export_fs.wasm \
   crates/adapter-plugin/fixtures/export-fs.wasm
cp plugins/foreign-abi/target/wasm32-wasip2/release/photopersons_plugin_foreign_abi.wasm \
   crates/adapter-plugin/fixtures/foreign-abi.wasm
cp plugins/cluster-demo/target/wasm32-wasip2/release/photopersons_plugin_cluster_demo.wasm \
   crates/adapter-plugin/fixtures/cluster-demo.wasm
cp plugins/embed-demo/target/wasm32-wasip2/release/photopersons_plugin_embed_demo.wasm \
   crates/adapter-plugin/fixtures/embed-demo.wasm
```

## Warum die Fixtures eingecheckt sind

Weil die Tests sonst ein Wasm-Ziel und einen eigenen Bau brauchten. Ein
eingechecktes Binary kann veralten — deshalb liegt der Quelltext daneben, und
der Test prüft, dass die Fixture noch läuft. Was sie tut, steht in `src/lib.rs`;
wenn sich das WIT ändert, muss sie neu gebaut werden, sonst schlägt der Test mit
einer Meldung über die Schnittstelle fehl.

## Ein eigenes Plugin schreiben

```bash
cargo new --lib mein-plugin
cd mein-plugin
```

`Cargo.toml`:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
wit-bindgen = "0.63"
```

`src/lib.rs`:

```rust
wit_bindgen::generate!({
    world: "formatter",
    path = "../../wit/formatter.wit",   // Pfad zur Schnittstelle
});

struct Mein;

impl Guest for Mein {
    fn format(document: Document) -> Result<String, String> {
        Ok(format!("{} personen\n", document.persons.len()))
    }
}

export!(Mein);
```

Dann in der Konfiguration eintragen:

```toml
[plugins]
export = "/pfad/zu/mein-plugin.wasm"
```

## Das Gruppierungs-Plugin

`cluster-demo/` zeigt die zweite Kategorie. Die Schnittstelle ist eine andere
(`wit/clusterer.wit`, Paket `photopersons:clusterer@0.1.0`), die Mechanik
dieselbe: Anfrage als Wert, Antwort als Wert, gleiche Grenzen, gleiche Sandbox.

```toml
[plugins]
clustering = "/pfad/zu/cluster-demo.wasm"
memory_mb = 256     # Vektoren brauchen Platz; 512 Dimensionen ≈ 2 KB je Gesicht
```

**Was es zu sehen bekommt:** Verfahren, Schwellwert, Dichteinstellungen und alle
Embeddings. Das sind biometrische Daten — sie bleiben im Prozess, aber ein
fremdes Plugin sieht sie. Deshalb ist das Beispiel bewusst dumm: Einfach-
verknüpfung über den Abstand zum Gruppenersten. Es belegt die Schnittstelle,
nicht die Qualität; dafür gibt es `dbscan` und `hdbscan` im Kern.

Die Antwort trägt **Gesichtskennungen**. Ein Plugin darf die Liste umsortieren;
der Kern ordnet über die Kennungen zu. Fehlt ein Gesicht, kommt eines doppelt
oder ist eines unbekannt, bricht der Lauf ab und nennt es — statt eine Lücke
still zu schließen.

## Das Embedding-Plugin

`embed-demo/` prüft die dritte Kategorie. Die Schnittstelle ist wieder eine andere
(`wit/embedder.wit`, Paket `photopersons:embedder@0.1.0`), die Mechanik dieselbe — bis auf
eine Ausnahme: **Der Gast lebt länger.**

Formatter und Gruppierung bekommen je Aufruf einen frischen `Store`. Ein Embedding-Gast
nicht: Er lädt Gewichte von hunderten Megabyte, und ein frischer `Store` je Gesicht wäre kein
Plugin, sondern ein Bremsklotz. Er wird einmal instanziiert und behält seine Sandbox — mit
denselben Grenzen, aber über die Lebensdauer des Adapters.

```toml
[plugins]
embedding = "/pfad/zu/embed-demo.wasm"
memory_mb = 2048     # ein Gast mit Modell braucht mehr als die Vorgabe
```

**Was er zu sehen bekommt:** einen ausgerichteten Ausschnitt, 112 × 112 Pixel als RGB-Bytes.
Kein Bild, keine Pfade, keinen Bestand — Dekodieren und Ausrichten bleiben im Kern. Das ist
die eigentliche Entscheidung der Kategorie: Zwei Umsetzungen derselben Ausrichtung ergäben
Vektoren, die sich unterscheiden, ohne dass es jemand merkt.

**Der Preis:** Ein Gast, der ein Modell selbst ausführt, ist rund sechsmal langsamer als der
Kern (845 ms gegen 137 ms je Gesicht) und braucht über 1 GB Speicher. Der Vektor stimmt
(Kosinusabstand −3 · 10⁻⁷ gegen den Kern); die Kategorie tauscht Tempo gegen
Austauschbarkeit. Zahlen und Aufbau stehen in `docs/notes/measurement-2026-12-01.md`.

**Was `embed-demo` nicht ist:** ein Beispiel für ein Embedding. Es rechnet kein Modell,
sondern streut die Ausschnitt-Bytes in einen Vektor. Es belegt die Schnittstelle und die
Prüfungen des Hosts. Damit ein Fixture alle Ablehnungen abdeckt, wählt das **erste Byte der
übergebenen Gewichte** den Fall:

| erstes Byte | Verhalten |
|---|---|
| leer oder `0` | gültiger Vektor; der erste Wert trägt die Länge des Ausschnitts |
| `d` | Vektor falscher Länge |
| `n` | Vektor mit `NaN` |
| `z` | Nullvektor |
| `e` | Meldung als Fehler |
| `l` | Endlosschleife (prüft die Fuel-Grenze) |
| `s` | blockierendes Schlafen (prüft das WASI-Sleep-Verbot) |
| `m` | erst Speicher-Ablehnung, beim zweiten Aufruf Endlosschleife |
| `f` | `load` scheitert |

Ein Fixture mit versteckten Fällen wäre ein Test, der sich selbst nicht erklären kann —
deshalb steht der Schalter hier.

## Was ein Plugin nicht kann

Kein Dateisystem, kein Netz, keine Umgebungsvariablen, keine Argumente, kein
Zugriff auf den Bestand. Es sieht genau das Dokument, das es formatieren soll.

`export-fs/` probiert es trotzdem — und scheitert. Genau das prüft
`filesystem_access_fails` in `crates/adapter-plugin/tests/host.rs`.
