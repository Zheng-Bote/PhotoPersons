Vierte Vorabversion. Neu ist eine zweite Plugin-Kategorie: Das Gruppierungsverfahren
lässt sich austauschen. Die Grenzen aus 0.1.2 bleiben.

## Neu in 0.1.3

```bash
photopersons cluster                # gruppiert wie bisher, im Kern
```

Bisher war das Verfahren fest eingebaut: `dbscan` und `hdbscan` lagen als Funktionen im
Kern, und `ClusterService` rief sie direkt auf. Jetzt gibt es einen Port dafür, und ein
Plugin kann ihn belegen:

```toml
[plugins]
clustering = "/pfad/zu/cluster-demo.wasm"   # leer = dbscan/hdbscan im Kern
memory_mb = 256                             # Vektoren brauchen Platz
```

**Ein Plugin kann nur rechnen.** Kein Dateisystem, kein Netz, keine Umgebungsvariablen,
kein Zugriff auf den Bestand — es bekommt Verfahren, Einstellungen und die Vektoren und
gibt Gruppen zurück. Dieselben Grenzen wie bei Ausgabe-Plugins: Rechenzeit (Fuel) und
Speicher.

**Der Preis der Kategorie, ausgesprochen.** Ein Gruppierungs-Plugin *sieht die
Embeddings*. Das sind biometrische Daten. Sie bleiben im Prozess — das Plugin läuft im
selben Binary, ohne Netz —, aber wer ein fremdes Plugin einträgt, sollte wissen, was es
zu sehen bekommt. Ohne Eintrag sieht es nichts: Dann rechnen `dbscan` und `hdbscan` im
Kern, unverändert und so schnell wie bisher.

**Was geprüft wird, statt repariert.** Die Antwort trägt Gesichtskennungen, keine
Positionen — ein Plugin darf die Liste umsortieren. Fehlt ein Gesicht, kommt es doppelt,
ist es unbekannt oder sind die Gruppennummern nicht lückenlos, bricht der Lauf ab und
nennt es. Ein stilles Auffüllen würde Gruppen erfinden, die niemand angeordnet hat.

**Zu groß ist zu groß.** Bei 512 Dimensionen braucht ein Gesicht rund 2 KB: 10.000
Gesichter etwa 20 MB, 100.000 etwa 200 MB. Reicht `memory_mb` nicht, ruft der Kern das
Plugin gar nicht erst auf und nennt Bestand, Bedarf und Grenze — statt mitten im Gast
abzubrechen.

Die Schnittstelle steht in [`wit/clusterer.wit`](https://github.com/Zheng-Bote/PhotoPersons/blob/v0.1.3/wit/clusterer.wit),
Paket `photopersons:clusterer@0.1.0` — getrennt von der Formatter-ABI, damit sich eine
Kategorie weiterentwickeln kann, ohne die andere zu brechen. Ein Beispiel mit
Einfachverknüpfung liegt unter `plugins/cluster-demo/`.

## Unverändert aus 0.1.2

`scan`, `detect`, `embed`, `cluster`, `assign-cluster`, `persons`, `recognize`,
`rename-person`, `merge-persons`, `export`. Ausgabe weiterhin JSON oder ein Plugin.
Vollständig lokal, SQLite (Schema 6), ONNX Runtime statisch eingebunden.

**Drei Kategorien sind noch keine Plugins:** Detektor, Embedding und Metadaten. Detektor
und Embedding liegen auf dem heißen Pfad — dort steht vor der Mechanik eine Messung,
sonst wäre die Durchsatzzusage nicht zu halten. Das ist Absicht, keine Vergesslichkeit.

## Pakete

| Datei | Plattform |
|---|---|
| `photopersons-0.1.3-aarch64-apple-darwin.tar.gz` | macOS auf Apple Silicon |
| `photopersons-0.1.3-x86_64-unknown-linux-gnu.tar.gz` | Linux x86_64 |
| `photopersons_0.1.3_amd64.deb` | Debian/Ubuntu amd64 |
| `photopersons.rb` | Homebrew-Formel mit passender Prüfsumme |
| `SHA256SUMS` | Prüfsummen aller Dateien |

**Die Modelle sind nicht enthalten** — weder im Tarball noch im `.deb`. `detect` und
`embed` brauchen sie; Pfade und Herkunft stehen in `NOTICE` und im README.

Das macOS-Binary ist nicht signiert. `xattr -d com.apple.quarantine <pfad>` entfernt das
Quarantäne-Merkmal; ohne diesen Schritt verweigert Gatekeeper den Start.

## Was **nicht** gemessen ist — der Grund für „pre-release"

Gegenüber 0.1.2 unverändert; dieses Release hat keine Messung ersetzt:

- **Erkennungsqualität.** Es gibt keinen Fotobestand mit bekannten Identitäten. Die
  Schwelle 0,68 ist aus der gemessenen Lücke (0,60–0,75) abgeleitet, nicht belegt.
- **`hdbscan_min_faces = 200`** ist gesetzt, nicht gemessen.
- **Die Clustering-ABI ist gegen eine eigene Beispiel-Komponente geprüft**, nicht gegen
  ein fremdes Verfahren. Die Speicherschätzung ist gerechnet, nicht gegen einen großen
  Bestand gemessen.
- **Die Plugin-ABI für die Ausgabe** ist weiterhin gegen drei eigene Fixtures geprüft.

## Prüfungen

```
sdd gate pre-release                   0 error, 0 warn   (lokal auf dem Merge-Commit)
cargo test --workspace --all-targets   30 Suiten, 287 Tests, 0 Fehler
cargo clippy --workspace --all-targets 0 Befunde
Artefakte                              von CI gebaut, Prüfsummen gegengeprüft
```

Diese Notes stehen im Repository (`docs/notes/release-v0.1.3.md`). Der Release-Workflow
nimmt die Datei, wenn es sie gibt, und fällt sonst auf die automatische Commit-Liste
zurück. Bis 0.1.2 gab es diesen Weg nicht.

**Beim ersten Versuch hat er nicht gegriffen.** Der Workflow baute den Pfad mit
`${TAG#v}` — `release-0.1.3.md` ohne führendes `v` —, die Datei heißt aber
`release-v0.1.3.md`. Der `-f`-Test scheiterte, der Rückfall trat ein, und das Release
trug die Commit-Liste. Der Fehler ist behoben (das `v` bleibt im Namen), und ein Test
füllt jetzt die Pfadvorlage aus dem Workflow aus und gleicht sie mit den Dateien im
Repo ab — der alte Zustand macht ihn rot.

Die Lehre ist dieselbe wie bei 0.1.0: Ein Workflow, der nur in CI läuft, ist ungeprüft,
bis er gelaufen ist. Der Rückfall hat immerhin verhindert, dass das Release scheitert;
falsch war nicht das Verhalten, sondern die Annahme, es sei schon geprüft.
