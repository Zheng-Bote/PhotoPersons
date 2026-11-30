Dritte Vorabversion. Korrigiert wird eine falsche Aussage über `export`; an den Grenzen
aus 0.1.1 ändert sich nichts.

## Neu in 0.1.2

`photopersons export --help` sagte bis einschließlich 0.1.1:

```
Schreibt den Bestand als JSON an den genannten Pfad.
```

Seit dem Plugin-System aus 0.1.1 stimmt das nicht mehr: Mit `[plugins] export` schreibt
ein Plugin das Format. Jetzt steht dort:

```
Schreibt den Bestand an den genannten Pfad.

Das Format ist JSON, solange kein Ausgabe-Plugin konfiguriert ist (`[plugins] export`).
```

Dieselbe Aussage war an drei weiteren Stellen falsch und ist mitkorrigiert: im
Doc-Kommentar an `ExportService::run`, im `export`-Abschnitt des README und in der
Architekturdokumentation.

**Warum das ein eigenes Release braucht.** Die Korrektur entstand nach v0.1.1 (#52, #53).
Bis 0.1.2 trugen die Pakete deshalb den alten Satz. Das war die einzige Abweichung im
ausgelieferten Programm; Notizen und Prüfdateien änderten sich zusätzlich.

Mehr ist nicht drin. Der Unterschied zu 0.1.1 ist eine Textzeile in der Hilfe, ein
Doc-Kommentar und die Versionsnummer; kein Verhalten hat sich geändert.

## Unverändert aus 0.1.1

`scan`, `detect`, `embed`, `cluster`, `assign-cluster`, `persons`, `recognize`,
`rename-person`, `merge-persons`, `export`. Das Ausgabeformat kommt weiterhin aus dem
Kern (JSON) oder aus einem Plugin. Vollständig lokal, SQLite (Schema 6), ONNX Runtime
statisch eingebunden.

## Pakete

| Datei | Plattform |
|---|---|
| `photopersons-0.1.2-aarch64-apple-darwin.tar.gz` | macOS auf Apple Silicon |
| `photopersons-0.1.2-x86_64-unknown-linux-gnu.tar.gz` | Linux x86_64 |
| `photopersons_0.1.2_amd64.deb` | Debian/Ubuntu amd64 |
| `photopersons.rb` | Homebrew-Formel mit passender Prüfsumme |
| `SHA256SUMS` | Prüfsummen aller Dateien |

Auch 0.1.2 entstand im ersten Lauf des Release-Workflows, ohne Nacharbeit. Die vier
Prüfsummen in `SHA256SUMS` stimmen mit den von GitHub gemeldeten Prüfsummen der Dateien
überein.

**Die Modelle sind nicht enthalten** — weder im Tarball noch im `.deb`. `detect` und
`embed` brauchen sie; Pfade und Herkunft stehen in `NOTICE` und im README.

Das macOS-Binary ist nicht signiert. `xattr -d com.apple.quarantine <pfad>` entfernt das
Quarantäne-Merkmal; ohne diesen Schritt verweigert Gatekeeper den Start.

## Was **nicht** gemessen ist — der Grund für „pre-release"

Gegenüber 0.1.1 unverändert; dieses Release hat keine Funktion hinzugefügt und keine
Messung ersetzt:

- **Erkennungsqualität.** Es gibt keinen Fotobestand mit bekannten Identitäten. Die
  Schwelle 0,68 ist aus der gemessenen Lücke (0,60–0,75) abgeleitet, nicht belegt.
- **`hdbscan_min_faces = 200`** ist gesetzt, nicht gemessen.
- **Die Plugin-ABI ist gegen drei eigene Fixtures geprüft**, nicht gegen eine fremde
  Komponente.

## Prüfungen

```
sdd gate pre-release                   0 error, 0 warn   (lokal auf dem Merge-Commit 25aa07c)
cargo test --workspace --all-targets   29 Suiten, 269 Tests, 0 Fehler (3 ignoriert)
cargo clippy --workspace --all-targets 0 Befunde
Artefakte                              von CI gebaut, Prüfsummen gegengeprüft
```

Der Test, der den Hilfetext prüft, entstand erst mit der Korrektur (#52). Bei 0.1.1 gab
es ihn nicht: Der Satz stand seit dem `export`-Feature in der Hilfe — aus der Zeit vor den
Plugins, als er noch stimmte. Mit dem Plugin-System wurde er falsch, und es fiel nicht auf,
weil kein Test den Hilfetext las. Das Paket ließ sich also grün bauen und sagte trotzdem
etwas Falsches.

