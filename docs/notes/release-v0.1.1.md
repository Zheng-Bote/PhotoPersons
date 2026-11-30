Zweite Vorabversion. Neu ist das Plugin-System; die Grenzen aus 0.1.0 bleiben.

## Neu in 0.1.1

```bash
photopersons export personen.csv   # Ausgabeformat aus einem Plugin
```

Das Ausgabeformat lässt sich austauschen, ohne den Kern zu ändern: Ein Plugin ist eine
`.wasm`-Komponente, die das Dokument bekommt und eine Zeichenkette zurückgibt.

```toml
[plugins]
export = "/pfad/zu/export-csv.wasm"   # leer = eingebautes JSON
fuel = 100000000                       # Rechenzeitgrenze je Aufruf
memory_mb = 64                         # Speicher des Gasts
```

**Ein Plugin kann nur rechnen.** Kein Dateisystem, kein Netz, keine Umgebungsvariablen,
kein Zugriff auf den Bestand — es sieht genau das Dokument, das es formatieren soll. Zwei
Grenzen greifen: Rechenzeit (Fuel) und Speicher; ein Plugin, das eine überschreitet, wird
abgebrochen, und die Meldung nennt das Limit.

Die Schnittstelle steht in [`wit/formatter.wit`](https://github.com/Zheng-Bote/PhotoPersons/blob/v0.1.1/wit/formatter.wit).
Ein Beispiel mit CSV liegt unter `plugins/export-csv/`.

**Bewusst nur eine Kategorie.** Detektor, Embedding, Clustering und Metadaten sind noch
keine Plugins. Erst wurde eine Kategorie vollständig belegt, damit die ABI-Mechanik steht,
bevor vier weitere Formen entworfen werden.

## Unverändert aus 0.1.0

`scan`, `detect`, `embed`, `cluster`, `assign-cluster`, `persons`, `recognize`,
`rename-person`, `merge-persons`, `export`. Vollständig lokal, SQLite (Schema 6), ONNX
Runtime statisch eingebunden.

## Pakete

| Datei | Plattform |
|---|---|
| `photopersons-0.1.1-aarch64-apple-darwin.tar.gz` | macOS auf Apple Silicon |
| `photopersons-0.1.1-x86_64-unknown-linux-gnu.tar.gz` | Linux x86_64 |
| `photopersons_0.1.1_amd64.deb` | Debian/Ubuntu amd64 |
| `photopersons.rb` | Homebrew-Formel mit passender Prüfsumme |
| `SHA256SUMS` | Prüfsummen aller Dateien |

Zum ersten Mal entstanden die Pakete im Release-Workflow, im ersten Lauf, ohne Nacharbeit.

**Die Modelle sind nicht enthalten** — weder im Tarball noch im `.deb`. `detect` und
`embed` brauchen sie; Pfade und Herkunft stehen in `NOTICE` und im README.

Das macOS-Binary ist nicht signiert. `xattr -d com.apple.quarantine <pfad>` entfernt das
Quarantäne-Merkmal; ohne diesen Schritt verweigert Gatekeeper den Start.

## Was **nicht** gemessen ist — der Grund für „pre-release"

- **Erkennungsqualität.** Es gibt keinen Fotobestand mit bekannten Identitäten. Die
  Schwelle 0,68 ist aus der gemessenen Lücke (0,60–0,75) abgeleitet, nicht belegt.
- **`hdbscan_min_faces = 200`** ist gesetzt, nicht gemessen.
- **Die Plugin-ABI ist gegen drei eigene Fixtures geprüft**, nicht gegen eine fremde
  Komponente.

## Prüfungen

```
sdd gate pre-release                  0 error, 0 warn   (CI, Zweig release/0.1.1)
cargo test --workspace --all-targets  29 Suiten, 268 Tests
cargo clippy --workspace --all-targets 0 Befunde
Artefakte                             von CI gebaut, Prüfsummen und Binary gegengeprüft
```
