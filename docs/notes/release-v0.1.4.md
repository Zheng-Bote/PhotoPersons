Fünfte Vorabversion. Neu sind die dritte Plugin-Kategorie, ein Benchmark-Gerüst und
Grenzen, die je Kategorie gesetzt werden. Dazu ein Probelauf für `recognize` und ein Bau
in einem Schritt.

## Neu in 0.1.4

### Das Embedding-Verfahren als Plugin

```toml
[plugins]
embedding = "/pfad/zu/plugin.wasm"            # leer = eingebautes ArcFace
embedding_model = "/pfad/zu/gewichten.onnx"   # optional, für den Gast
```

Der Kern dekodiert das Foto und richtet den Ausschnitt an; der Gast bekommt 112 × 112
Pixel als RGB-Bytes und gibt 512 Werte zurück. **Warum kein ganzes Bild:** Ausrichten ist
Geometrie des Kerns — zwei Umsetzungen davon ergäben Vektoren, die sich unterscheiden,
ohne dass es auffällt. Und Dekodieren kostet 35 ms je Foto; ein Gast mit Bild erbte diesen
Fehler und bräuchte zusätzlich einen Dekodierer.

Der Host glaubt dem Gast nichts: Dimension, Endlichkeit und Nullvektor werden geprüft, der
Vektor wird auf Länge eins normiert.

**Der Preis, gemessen.** Ein Gast, der die Gewichte selbst ausführt, rechnet richtig —
derselbe Ausschnitt ergibt denselben Vektor wie im Kern (Kosinusabstand −3 · 10⁻⁷) —, ist
aber rund sechsmal langsamer: 845 ms je Gesicht gegen 137 ms auf der CPU und 75,6 ms mit
CoreML. Dazu braucht er über 1 GB Speicher. Die Kategorie tauscht Tempo gegen
Austauschbarkeit; wer sie einschaltet, tut das für ein anderes Modell.

### Grenzen je Plugin-Kategorie

Eine gemeinsame Grenze wird immer von der anspruchsvollsten Kategorie regiert: Export
braucht Kilobytes, Embedding über ein Gigabyte. Seit dieser Version lassen sich die
Grenzen einzeln setzen:

```toml
[plugins]
fuel = 100000000          # Rückfall für alle Kategorien
memory_mb = 64            # Rückfall

[plugins.limits.embedding]
fuel = 50000000000        # gemessen: 29,2 Mrd. je embed
memory_mb = 1536          # gemessen: 1031 MB Untergrenze
```

Eine bestehende Konfiguration ohne den neuen Abschnitt verhält sich unverändert. Die
Entscheidung steht in [ADR 0002](https://github.com/Zheng-Bote/PhotoPersons/blob/main/docs/adr/0002-grenzen-je-plugin-kategorie.md).

**Fuel ist keine Zeit.** Gemessen unterscheidet sich der Verbrauch je Millisekunde um
Faktor 22, je nachdem ob der Gast skalar oder mit SIMD rechnet. Eine gemeinsame Zahl wäre
für die eine Kategorie zu klein und für die andere zu groß.

### Probelauf für `recognize`

```bash
photopersons recognize --dry-run
```

Rechnet den Lauf vollständig durch und schreibt nichts. Jede Ausgabe eines Probelaufs trägt
`probelauf: ja — nichts geschrieben`, auch wenn nichts zuzuordnen war; beim echten Lauf
fehlt die Zeile. Ohne diese Kennzeichnung sähe ein Probelauf ohne Treffer aus wie ein echter
Lauf ohne Treffer.

### Durchsatz messen

```bash
make bench
```

Fünf Stufen über einen festen Eingabesatz, je Stufe Einheiten, Median und Median je
Einheit. Damit ist der Durchsatzvergleich aus der Verfassung zum ersten Mal nachrechenbar.
Auf diesem Gerät, 26 Fotos aus `Examples/`:

| Stufe | CoreML | CPU |
|---|---|---|
| decode | 35,1 ms je Foto | 35,0 ms je Foto |
| detect | **82,7 ms je Foto** | **330,3 ms je Foto** |
| embed | 75,6 ms je Gesicht | 137,4 ms je Gesicht |

Der Wert von 331 ms aus der Messung vom 28.11. ist damit reproduziert — er war ein
CPU-Wert und richtig; was fehlte, war der Vergleich daneben.

### Bau in einem Schritt

```bash
make            # bauen, Modelle laden, Prüfsummen prüfen
```

`photopersons.toml` liegt im Repository und verbindet Bau, Modelle und Bestand. Die
Modelle werden mit ihrer SHA-256-Summe geprüft, bevor sie am Zielpfad liegen. CoreML ist
der Standardbau auf macOS: gemessen 1,94 s gegen 2,85 s auf acht Fotos, gleiche Treffer.

## Behoben

- **Der Notizpfad im Release-Workflow.** Der Workflow baute `${TAG#v}` (`release-0.1.3.md`),
  die Datei heißt aber `release-v0.1.3.md`. Der Test dazu prüfte nur, dass eine Zeichenkette
  im Workflow steht — er wurde grün, ohne etwas zu fangen; jetzt füllt er die Pfadvorlage
  aus und gleicht sie mit den Dateien ab.
- **Eine zu kleine Speichergrenze meldete eine falsche Schnittstelle.** Statt
  „Speicherlimit überschritten" kam „spricht nicht die Schnittstelle …: memory minimum size
  of 17 pages exceeds memory limits".
- **Die Grenzprüfung übersprang die Kategorie `embedding`.**
- **Die README behauptete**, `photopersons.toml` werde im Arbeitsverzeichnis automatisch
  gelesen. Der Code liest ohne `--config` keine Datei.

## Unverändert aus 0.1.3

Die Pipeline, die Ports, die Markierung als Vorabversion und der Grund dafür. Wer 0.1.3
benutzt hat, findet alle Befehle unverändert; neu ist, was oben steht.

## Pakete

| Datei | Plattform |
|---|---|
| `photopersons-0.1.4-aarch64-apple-darwin.tar.gz` | macOS auf Apple Silicon |
| `photopersons-0.1.4-x86_64-unknown-linux-gnu.tar.gz` | Linux x86_64 |
| `photopersons_0.1.4_amd64.deb` | Debian/Ubuntu amd64 |
| `photopersons.rb` | Homebrew-Formel mit passender Prüfsumme |
| `SHA256SUMS` | Prüfsummen aller Dateien |

**Die Modelle sind nicht enthalten** — weder im Tarball noch im `.deb`. `detect` und
`embed` brauchen sie; `make models` lädt sie, Pfade und Herkunft stehen in `NOTICE`.

Das macOS-Binary ist nicht signiert. `xattr -d com.apple.quarantine <pfad>` entfernt das
Quarantäne-Merkmal; ohne diesen Schritt verweigert Gatekeeper den Start.

Die Release-Artefakte sind **ohne** CoreML gebaut; wer gleiche Zahlen will, nimmt
`make build BACKEND=cpu`.

## Was **nicht** gemessen ist — der Grund für „pre-release"

Gegenüber 0.1.3 unverändert:

- **Erkennungsqualität.** Es gibt keinen Fotobestand mit bekannten Identitäten. Die
  Schwelle 0,68 ist aus der gemessenen Lücke (0,60–0,75) abgeleitet, nicht belegt.
- **`hdbscan_min_faces = 200`** ist gesetzt, nicht gemessen.
- **Die Embedding-ABI ist gegen ein Prüfplugin geprüft**, nicht gegen ein fremdes Modell.
  Der tract-Gast aus der Messung liegt nicht im Repository.
- **Der Notiz-Weg im Workflow** ist seit 0.1.3 nicht gelaufen; dieser Tag ist der erste
  echte Lauf seit der Korrektur.

## Prüfungen

```
sdd lint                               0 error, 0 warn
sdd gate pre-release                   0 error, 0 warn
cargo test --workspace --all-targets   325 Tests, 0 Fehler (3 ignoriert)
cargo clippy --workspace --all-targets 0 Befunde
```

Einzelheiten in [`CHANGELOG.md`](https://github.com/Zheng-Bote/PhotoPersons/blob/main/CHANGELOG.md).
