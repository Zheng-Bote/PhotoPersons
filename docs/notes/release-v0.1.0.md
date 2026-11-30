Erste Vorabversion. Die Pipeline läuft Ende-zu-Ende und ist geprüft — aber zwei Zusagen
fehlen, deshalb **pre-release** und nicht 0.1.0 als reguläres Release.

## Was funktioniert

```bash
photopersons scan ~/Bilder     # Bestand erfassen
photopersons detect            # Gesichter finden
photopersons embed             # Vektoren berechnen
photopersons cluster           # gruppieren
photopersons assign-cluster 7 "Anna"
photopersons persons
photopersons recognize         # neue Gesichter zuordnen
photopersons export personen.json
```

Dazu `rename-person` und `merge-persons`. Vollständig lokal: kein Netzwerk, keine Cloud,
keine Telemetrie. SQLite als einziger Speicher (Schema 6), ONNX Runtime statisch
eingebunden für RetinaFace und ArcFace.

## Pakete

| Datei | Plattform |
|---|---|
| `photopersons-0.1.0-aarch64-apple-darwin.tar.gz` | macOS auf Apple Silicon |
| `photopersons-0.1.0-x86_64-unknown-linux-gnu.tar.gz` | Linux x86_64 |
| `photopersons_0.1.0_amd64.deb` | Debian/Ubuntu amd64 |
| `photopersons.rb` | Homebrew-Formel mit passender Prüfsumme |
| `SHA256SUMS` | Prüfsummen aller Dateien |

**Die Modelle sind nicht enthalten** — weder im Tarball noch im `.deb`. `detect` und
`embed` brauchen sie; Pfade und Herkunft stehen in `NOTICE` und im README.

Das macOS-Binary ist nicht signiert. Nach dem Herunterladen verweigert Gatekeeper den
Start; `xattr -d com.apple.quarantine <pfad>` entfernt das Merkmal ausdrücklich. Das ist
die Signaturlücke, kein Programmfehler.

## Was gemessen ist

Mit echten Gewichten, 26 Fotos, 20 Gesichter: Clustering ohne eine einzige falsche
Zusammenführung, Trennlücke +0,412. Scan 5.000 Dateien in 0,6 s, Clustering 5.000
Gesichter in 9,3 s. Detektion 331 ms je Foto.

## Was **nicht** gemessen ist — und der Grund für „pre-release"

- **Erkennungsqualität.** Es gibt keinen Fotobestand mit bekannten Identitäten. Die
  Schwelle 0,68 ist aus der gemessenen Lücke (0,60–0,75) abgeleitet, aber Trefferquote
  und Fehlzuordnungsrate sind unbekannt.
- **`hdbscan_min_faces = 200`** ist gesetzt, nicht gemessen.

## Prüfungen

```
sdd gate pre-release                  0 error, 0 warn
cargo test --workspace --all-targets  26 Suiten, 249 Tests, alle grün
cargo clippy --workspace --all-targets 0 Befunde
Artefakte                              von CI gebaut, Prüfsummen gegengeprüft
```

## Dokumentation

- `README.md` — Installation, Befehle, Konfiguration, Grenzen
- `docs/arc42.md` — Architektur (arc42, Stand 0.1.0)
- `docs/archive/` — PRD und Tech Spec der elf Features
- `constitution.md` — die bindenden Regeln
