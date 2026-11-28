# PhotoPersons

Lokale Gesichtserkennung für große Fotobestände. Kein Netzwerk, keine Cloud,
keine Telemetrie: Fotos, Embeddings und Namen bleiben auf dem Gerät.

Der aktuelle Stand ist das Grundgerüst: Workspace, Schichtgrenzen, Ports,
Konfiguration und Logging. Die Pipeline (Scan, Detektion, Embedding,
Clustering, Zuordnung, Erkennung) entsteht in den folgenden Features; die
Reihenfolge steht in [`docs/notes/roadmap.md`](docs/notes/roadmap.md).

## Bauen und prüfen

```bash
cargo build --workspace
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

Voraussetzung ist Rust 1.85 oder neuer (Edition 2024).

## Benutzen

```bash
photopersons --version
photopersons                      # nutzt die Defaults
photopersons --config meine.toml  # lädt eine Konfiguration
```

Ein Lauf ohne Unterbefehl setzt Logging und Konfiguration auf und meldet das
wirksame Backend. Pipeline-Unterbefehle gibt es noch nicht; sie entstehen mit
ihren Features.

## Konfiguration

TOML, standardmäßig `photopersons.toml` im Arbeitsverzeichnis. Alle Abschnitte
sind optional; fehlende Werte kommen aus sicheren Defaults.

```toml
[database]
path = "photopersons.db"

[models]
detector = "retinaface.onnx"
embedding = "arcface.onnx"

[inference]
backend = "auto"          # auto | cpu | metal | cuda | rocm | openvino

[metadata]
enable_exif = false       # Default: aus

[clustering]
method = "hdbscan"        # hdbscan | dbscan | agglomerative
threshold = 0.45
```

Unbekannte Felder werden abgelehnt statt stillschweigend ignoriert, und eine
ungültige Datei meldet Pfad und Feld.

## Logging

Ausgabe immer auf stderr, damit stdout für Ergebnisse frei bleibt.

```bash
photopersons --log-format text   # Standard
photopersons --log-format json   # eine JSON-Zeile je Ereignis
```

Strukturierte Felder sind auf Kennungen und Zähler beschränkt; Logs enthalten
weder Pfade, Bildinhalte, Embeddings noch Personennamen.

## Aufbau

```
crates/
  domain/                 Fachkern: Kennungen, Wertobjekte, Ports — ohne Infrastruktur
  application/            Anwendungskontext; kennt nur Ports
  infrastructure/         Konfiguration (TOML) und Logging
  adapter-persistence/    Persistenz-Adapter (derzeit flüchtig im Speicher)
  cli/                    Kommandozeile (clap)
```

Abhängigkeiten zeigen ausschließlich nach innen. `crates/domain/tests/arch.rs`
prüft das maschinell: Der Kern darf weder eine Adapter-Crate noch eine
Infrastruktur-Bibliothek importieren.

## Projektregeln

[`constitution.md`](constitution.md) ist das ranghöchste Dokument; Ablauf und
Präzedenz stehen in [`AGENTS.md`](AGENTS.md). Gearbeitet wird auf
`feature/<slug>` mit Pull Request, geprüft mit `sdd lint` und
`sdd gate pre-merge`.

## Lizenz

MIT oder Apache-2.0, nach Wahl des Nutzers.
