# PhotoPersons

Lokale Gesichtserkennung für große Fotobestände. Kein Netzwerk, keine Cloud,
keine Telemetrie: Fotos, Embeddings und Namen bleiben auf dem Gerät.

Die Pipeline läuft Ende-zu-Ende: erfassen, Gesichter finden, Vektoren
berechnen, gruppieren, Personen benennen, neue Fotos zuordnen, ausgeben.
Stand und Grenzen stehen in [`docs/notes/status-2026-11-29.md`](docs/notes/status-2026-11-29.md),
die Architektur in [`docs/arc42.md`](docs/arc42.md).

## Installieren

Fertige Pakete hängen am [Release](https://github.com/Zheng-Bote/PhotoPersons/releases).
**Die Modelle sind nicht im Paket enthalten** — weder im Tarball noch im `.deb`.
Das Programm startet ohne sie, aber `detect` und `embed` brauchen sie; woher sie
kommen, steht unter [Modelle](#modelle).

**macOS (Apple Silicon):**

```bash
curl -LO https://github.com/Zheng-Bote/PhotoPersons/releases/latest/download/photopersons-0.1.4-aarch64-apple-darwin.tar.gz
curl -LO https://github.com/Zheng-Bote/PhotoPersons/releases/latest/download/SHA256SUMS
shasum -a 256 -c SHA256SUMS --ignore-missing
tar -xzf photopersons-0.1.4-aarch64-apple-darwin.tar.gz
sudo install -m 755 photopersons-0.1.4-aarch64-apple-darwin/photopersons /usr/local/bin/
```

Das Binary ist nicht signiert. macOS hängt beim Herunterladen ein
Quarantäne-Merkmal an; ohne Signatur verweigert Gatekeeper den Start. Wer dem
Archiv aus dem Release traut, entfernt es ausdrücklich:

```bash
xattr -d com.apple.quarantine /usr/local/bin/photopersons
```

Ohne diesen Schritt meldet macOS „kann nicht geöffnet werden, da der Entwickler
nicht verifiziert werden kann" — das ist die Signaturlücke, kein Fehler des
Programms.

**Debian und Ubuntu:**

```bash
curl -LO https://github.com/Zheng-Bote/PhotoPersons/releases/latest/download/photopersons_0.1.4_amd64.deb
sudo dpkg -i photopersons_0.1.4_amd64.deb
```

Das Paket bindet die glibc der Bauumgebung. Auf einem älteren System fehlt eine
Symbolversion, und `dpkg` bricht mit einer Abhängigkeitsmeldung ab — dann hilft
nur ein eigener Bau auf der Zielplattform.

**Homebrew** ist vorbereitet, aber noch nicht verfügbar: Es gibt keinen Tap. Die
Formel liegt jedem Release als `photopersons.rb` bei und wird in einen Tap
kopiert, sobald es einen gibt.

**Aus dem Quelltext** geht immer:

## Bauen und prüfen

Unter **macOS** genügt ein Aufruf. Er baut das Release-Binary, lädt die Modelle
in `models/` und prüft ihre Prüfsumme:

```bash
make                 # bauen + Modelle
make models          # nur Modelle (vorhandene werden geprüft, nicht neu geladen)
make models-verify   # nur prüfen, nichts laden
make check           # fmt, clippy, alle Tests
make run ARGS="detect"   # Binary mit photopersons.toml starten
make build BACKEND=cpu   # ohne CoreML bauen, wie es der Release-Workflow tut
```

`make` erkennt `arm64` und `x86_64`; die Modelle sind architekturunabhängig,
nur das Cargo-Ziel hängt an der CPU. **Linux** ist im Makefile vorbereitet,
aber noch nicht angebunden — dort baut weiterhin `cargo build --release`.

**CoreML ist der Standard auf macOS** (`BACKEND=metal`). GPU-Backends sind
Cargo-Features, also eine Entscheidung beim Bauen (ADR 0001): `make` baut mit
`photopersons-adapter-vision/coreml`. Auf acht Fotos gemessen: 1,94 s gegen
2,85 s auf der CPU, gleiche Treffer und gleiche Zuversicht. Die Artefakte am
Release sind **ohne** CoreML gebaut; wer gleiche Zahlen will, nimmt
`BACKEND=cpu`. `inference.backend = "auto"` wählt automatisch, was der Bau
enthält — `metal` zu verlangen, ohne es gebaut zu haben, ist ein Fehler mit
Hinweis, kein stiller Rückfall.

Der von Hand verstreute Weg, den `make` zusammenfasst:

```bash
cargo build --workspace
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

Voraussetzung ist Rust 1.85 oder neuer (Edition 2024). Unter macOS braucht es
**macOS 13.4 oder neuer**: Die vorgebaute ONNX Runtime verlangt diese
Mindestversion, `.cargo/config.toml` setzt sie.

### Standard-Konfiguration

[`photopersons.toml`](photopersons.toml) liegt im Repo und verbindet die Teile:
Datenbank unter `data/`, Modelle unter `models/`, sonst die Voreinstellungen.
Ohne `--config` liest das Programm **keine** Datei, sondern nur die eingebauten
Defaults — der Aufruf lautet also immer:

```bash
photopersons --config photopersons.toml scan ~/Bilder
```

Die Pfade darin gelten relativ zum Arbeitsverzeichnis, nicht zur
Konfigurationsdatei.

Ein eigenes Paket baut `tools/package.sh` — dasselbe Werkzeug, das der
Release-Workflow benutzt:

```bash
cargo build --release --workspace
tools/package.sh --binary target/release/photopersons \
                 --version 0.1.4 \
                 --target aarch64-apple-darwin \
                 --out dist
```

Für einen Linux-Zweig entsteht zusätzlich ein `.deb`. Zwei Läufe über dasselbe
Binary ergeben bytegleiche Dateien.

### Durchsatz messen

Die Verfassung verlangt einen Durchsatzvergleich für Bestände über 100.000 Fotos
(Strikte Regeln 8). Den Maßstab dafür liefert `photopersons-bench`: ein Lauf über
einen festen Eingabesatz, je Stufe eine Zahl.

```bash
make bench                       # Median über drei Läufe, CoreML-Bau
make bench REPEATS=5             # mehr Wiederholungen
make bench BACKEND=cpu           # portabler Bau, wie das Release
```

Gemessen wird über `Examples/`, sortiert gelesen. Ohne `make models` werden
`detect` und `embed` **übersprungen und der Grund genannt** statt zu scheitern —
`scan`, `decode` und `cluster` laufen weiter:

```text
stufe     einheiten  fehlgeschlagen       median   je einheit     bester
scan             26               0      49,0 ms       1,9 ms    38,9 ms
decode           26               1     902,0 ms      34,7 ms   900,9 ms
detect           26               1    2120,9 ms      81,6 ms  2118,9 ms
embed            20               0    1471,1 ms      73,6 ms  1470,1 ms
cluster        2000               0    2241,4 ms       1,1 ms  2239,5 ms
```

Berichtet wird der **Median** der Wiederholungen, nicht das Mittel: Ein einzelner
Ausreißer verschiebt ihn nicht. Der Kopf nennt Version, Plattform, Backend und
die Ladezeit der Modelle — zwei Zahlen sind nur vergleichbar, wenn Bauart,
Backend und Modelle gleich sind.

Einzelne Stufe oder maschinenlesbar:

```bash
photopersons-bench --config photopersons.toml --stage cluster --json
```

`cluster` läuft ohne Modell und ohne Bestand auf festen synthetischen Vektoren
(2000 Stück, fester Startwert) — und liefert bei gleicher Eingabe dieselben
Gruppen. Was der Lauf **nicht** sagt: nichts über Trefferquoten. Das Gerüst
misst Dauer, nicht Qualität.

## Benutzen

```bash
photopersons --version
photopersons                      # nutzt die Defaults
photopersons --config meine.toml  # lädt eine Konfiguration
photopersons scan ~/Bilder        # erfasst den Bestand
```

Ein Lauf ohne Unterbefehl setzt Logging und Konfiguration auf und meldet das
wirksame Backend. `scan` erfasst Bilddateien, `detect`, `embed` und `cluster`
führen durch die Pipeline, `assign-cluster` und `persons` machen aus Gruppen
benannte Personen, `recognize` ordnet neue Gesichter zu, `export` schreibt den
Bestand (JSON oder das Format eines Plugins).

### Fotobestand erfassen

```bash
photopersons scan ~/Bilder ~/Sicherung
```

Der Befehl durchläuft die Verzeichnisse rekursiv, erkennt JPG, JPEG, PNG, WEBP,
HEIF und HEIC (TIFF und AVIF zusätzlich), bildet je Datei einen SHA-256 und legt
alles in SQLite ab. Dieselbe Datei unter mehreren Pfaden zählt einmal; die
Zusammenfassung nennt, wie oft sie doppelt gefunden wurde.

```text
gefunden:       12480
neu:            11903
geändert:       12
unverändert:    512
duplikate:      53
fehlgeschlagen: 0
```

Ein zweiter Lauf liest unveränderte Dateien nicht erneut: Größe und
Änderungszeit genügen zur Entscheidung. Ein Abbruch ist unkritisch — was
geschrieben ist, bleibt, der nächste Lauf ergänzt den Rest.

Das Standard-Log nennt Zahlen, keine Pfade. Mit `--verbose` erscheinen die
Pfade, damit sich Fehler zuordnen lassen.

### Gesichter erkennen

```bash
photopersons detect
```

Der Befehl geht den Bestand durch und untersucht jedes Foto, für das dieses
Modell noch keine Gesichter gespeichert hat. Ein zweiter Lauf ist deshalb
billig: Bereits untersuchte Fotos werden übersprungen.

```text
untersucht:     11903
gesichter:      24017
übersprungen:   0
fehlgeschlagen: 0
```

Je Gesicht werden Bereich, Zuversicht und die fünf Landmarken gespeichert —
kein Bildausschnitt. Ein anderes Modell erzeugt eigene Einträge; die Herkunft
bleibt damit nachvollziehbar.

### Embeddings berechnen

```bash
photopersons embed
```

Für jedes erkannte Gesicht wird ein 512-dimensionaler Vektor berechnet, an Augen,
Nase und Mundwinkeln ausgerichtet und auf Länge eins skaliert. Der Vektor ist
die Grundlage für Clustering und Wiedererkennung.

```text
berechnet:        24017
übersprungen:     0
ohne landmarken:  0
fehlgeschlagen:   0
```

**Ausgerichtet, nicht zugeschnitten.** ArcFace erwartet 112×112-Ausschnitte mit
festen Landmarkenpositionen. Ein unausgerichteter Rechteckschnitt liefert einen
Vektor, der plausibel aussieht und nichts bedeutet — solche Vektoren entstehen
hier nicht: Gesichter ohne Landmarken werden gezählt und übergangen.

Ein zweiter Lauf ist billig: Was schon einen Vektor hat, wird übersprungen. Jedes
Foto wird dabei nur einmal gelesen, auch wenn mehrere Gesichter darauf warten.

### Gesichter gruppieren

```bash
photopersons cluster
```

Gruppiert die Vektoren nach Ähnlichkeit und speichert die Gruppen. Eine Gruppe
ist noch keine Person — sie hat eine Nummer und eine Größe, keinen Namen.

```text
gesichter:   24017
gruppen:     312
größte:      1841
rauschen:    1204
```

**Rauschen bleibt Rauschen.** Ein Gesicht, das zu keiner Gruppe passt, bekommt
keine. Es in die nächstbeste Gruppe zu drücken wäre unsichtbar falsch — eine
verwechselte Person fällt niemandem auf.

Zwei Verfahren stehen zur Wahl:

- `hdbscan` (Vorgabe) — dichtebasiert mit **variabler** Dichte. Braucht keinen
  Radius; findet enge und weite Gruppen nebeneinander.
- `dbscan` — dichtebasiert mit festem Radius `threshold`. Einfacher, aber der
  Radius muss zur Datenlage passen.

**Kleine Bestände laufen automatisch mit `dbscan`.** Unterhalb von
`hdbscan_min_faces` (Vorgabe 200) ist die Dichtehierarchie zu dünn: Auf einem
gemessenen Bestand mit 20 Gesichtern erzeugte HDBSCAN in jeder Einstellung
Gruppen, die zwei Personen zusammenwarfen — darunter zwei Gesichter **aus
demselben Foto**. DBSCAN lieferte dort vier stabile Gruppen ohne eine einzige
falsche Zusammenführung.

Der Rückfall ist nicht still. Die Ausgabe sagt es:

```text
verfahren:   dbscan (angefordert hdbscan, zu wenige gesichter für eine stabile hierarchie)
```

Wer HDBSCAN auch bei wenigen Gesichtern will, setzt `hdbscan_min_faces = 0`.

Ein Lauf clustert den ganzen Bestand neu und ersetzt die vorherigen Gruppen.

### Personen benennen

```bash
photopersons assign-cluster 7 "Anna"   # Gruppe benennen
photopersons persons                   # Personen mit Zählern
photopersons rename-person 1 "Anna B." # umbenennen
photopersons merge-persons 1 2         # 2 in 1 überführen
```

Eine Gruppe bekommt einen Namen und wird damit eine Person. Ein bereits
vergebener Name hängt die Gruppe an die bestehende Person, statt eine zweite mit
demselben Namen anzulegen.

```text
  id  name                gesichter   fotos
   1  Anna                      184     102
   2  Bernd                      61      54
```

**Ein Name überlebt das Neuclustern.** Gruppen sind Momentaufnahmen: `cluster`
löscht sie und legt sie mit neuen Kennungen neu an. Eine Person und ihre
Gesichter bleiben bestehen; der Lauf meldet jede Person, deren Gesichter in
keiner Gruppe mehr liegen. Automatisch neu zugeordnet wird dabei nichts — das
tut `recognize`, mit Schwellwert und nachvollziehbarer Entscheidung (siehe
unten).

Namen werden exakt verglichen: „Anna“ und „anna“ sind zwei Personen. Wer
Schreibweisen zusammenführen will, benutzt `merge-persons` — ausdrücklich,
nicht als Nebenwirkung.

### Neue Gesichter zuordnen

```bash
photopersons recognize
```

Ordnet Gesichter, die noch zu keiner Person gehören, einer bekannten Person zu —
wenn der Abstand innerhalb der Schwelle liegt. Jede Zuordnung merkt sich ihren
Grund: den Abstand und das Referenzgesicht.

```text
betrachtet:   1204
zugeordnet:    871
mehrdeutig:     23
unbekannt:     310
übersprungen:    0
```

**Die Schwelle ist begründet, nicht gemessen.** Vorgabe ist `0,68`, die Mitte
der gemessenen Lücke zwischen 0,60 und 0,75 (190 Paare aus 20 Gesichtern, siehe
`docs/notes/measurement-2026-11-28.md`). Ob der Wert bei tausenden Personen und
anderem Licht trägt, ist **nicht gemessen** — dafür bräuchte es einen Bestand mit
bekannten Identitäten, den es nicht gibt.

**Im Zweifel wird nicht zugeordnet.** Liegen zwei Personen enger als
`ambiguity_margin` (Vorgabe 0,02) beieinander, ist das kein Ergebnis, sondern ein
Münzwurf; das Gesicht wird als mehrdeutig gezählt. Der Grund steht so im PRD: Eine
falsch zugeordnete Person fällt niemandem auf, eine unzugeordnete schon.

Ein Lauf fasst nur offene Gesichter an. Bereits zugeordnete bleiben unberührt. Unbekannte
Gesichter werden nicht zu einer neuen Person — das ist `cluster` plus `assign-cluster`.

**Erst proben, dann schreiben.** `recognize` ändert den Bestand, sobald es läuft. Wer das
Werkzeug zum ersten Mal auf ein Archiv richtet oder die Schwelle nachjustiert, kann das
vorher durchrechnen lassen:

```bash
photopersons recognize --dry-run
```

```text
betrachtet:   1204
zugeordnet:    871
...
probelauf:    ja — nichts geschrieben
```

Der Probelauf rechnet wie der echte Lauf — dieselbe Schwelle, dieselbe
Mehrdeutigkeitsprüfung, dieselben Referenzen — und schreibt nichts. Die Zahlen sind
deshalb vergleichbar: Ein Probelauf mit 0,68 und einer mit 0,75 zeigen, was sich ändert,
ohne den Bestand zweimal zu verändern. Die Zeile `probelauf:` erscheint immer, auch wenn
nichts zuzuordnen war; beim echten Lauf fehlt sie.

Was er **nicht** zeigt: welche Person einem Gesicht zugeordnet würde. Das wäre ein
Bericht mit Personennamen, und die gehören nicht auf die Standardausgabe.

**Erkannte Gesichter werden nicht selbst zur Referenz** (`references = "assigned"`).
Sonst schriebe ein Lauf das Ergebnis des vorigen fort: Im Test wurde ein im ersten Lauf
unbekanntes Gesicht im zweiten zugeordnet, allein weil die Zuordnung aus Lauf eins zur
Referenz geworden war. Zwei Läufe über denselben Bestand ergäben damit verschiedene
Ergebnisse. Wer mehr Reichweite will, setzt `references = "all"` — und nimmt in Kauf,
dass eine einmal falsche Zuordnung weitere nachzieht.

### Bestand ausgeben

```bash
photopersons export personen.json
```

Schreibt den Bestand an den genannten Pfad: je Person Kennung, Name, Anzahl
Gesichter und die Fotos mit ihren Dateipfaden. Das Format ist JSON, solange kein
Ausgabe-Plugin konfiguriert ist (siehe [Ausgabe-Plugins](#ausgabe-plugins)).

```json
{
  "version": 1,
  "persons": [
    {
      "id": 1,
      "name": "Anna",
      "faces": 184,
      "photos": [
        { "id": 7, "paths": ["/fotos/2025-01-01_161231_001.jpg"] }
      ]
    }
  ]
}
```

**Die Ausgabe ist reproduzierbar.** Derselbe Bestand ergibt bytegleich dieselbe
Datei — kein Zeitstempel, Personen nach Kennung, Fotos nach Kennung, Pfade
alphabetisch. Damit lässt sich ein Export versionieren und vergleichen.

Ein Foto mit zwei Fundstellen erscheint als ein Foto mit beiden Pfaden. Personen
ohne Fotos erscheinen mit leerer Liste; der Bestand wird gezeigt, nicht gefiltert.

Das Zielverzeichnis muss existieren — es wird nicht angelegt. Ein Tippfehler im
Pfad soll auffallen, nicht still einen Verzeichnisbaum erzeugen.

Im Export stehen **keine** Vektoren, keine Bildbereiche und keine EXIF-Daten.
Enthalten sind Personennamen und Dateipfade; das ist der Zweck des Befehls und
zugleich der Grund, ihn nur dorthin zu schreiben, wo er hin soll.

### Ausgabe-Plugins

Das Ausgabeformat lässt sich austauschen, ohne den Kern zu ändern: Ein Plugin ist
eine `.wasm`-Komponente, die das Dokument bekommt und eine Zeichenkette
zurückgibt.

```toml
[plugins]
export = "/pfad/zu/export-csv.wasm"   # leer = eingebautes JSON
# Grenzen: gemeinsame Vorgabe, oder je Kategorie unter [plugins.limits]
fuel = 100000000                       # Rechenzeitgrenze je Aufruf
memory_mb = 64                         # genügt für einen Formatter
```

**Ein Plugin kann nur rechnen.** Kein Dateisystem, kein Netz, keine
Umgebungsvariablen, kein Zugriff auf den Bestand — es sieht genau das Dokument,
das es formatieren soll. Zwei Grenzen greifen: Rechenzeit (Fuel) und Speicher;
ein Plugin, das eine überschreitet, wird abgebrochen, und die Meldung nennt das
Limit.

Ein Beispiel liegt unter [`plugins/export-csv/`](plugins/README.md): CSV mit
Kopfzeile. Wie man es baut und wie man ein eigenes schreibt, steht dort.

Die Schnittstelle steht in [`wit/formatter.wit`](wit/formatter.wit) — sie ist die
Wahrheit über die ABI, nicht die Dokumentation daneben.

### Gruppierungs-Plugins

Auch das Verfahren der Gruppierung lässt sich austauschen. Ein Plugin bekommt
Verfahren, Einstellungen und die Vektoren als Werte und antwortet mit Gruppen je
Gesicht; es sieht keine Pfade, keinen Bestand und keine Bilddaten.

```toml
[plugins]
clustering = "/pfad/zu/cluster-demo.wasm"   # leer = dbscan/hdbscan im Kern

[plugins.limits.clustering]
memory_mb = 256                             # Vektoren brauchen Platz
```

`fuel` und `memory_mb` in `[plugins]` sind der **Rückfall** für alle Kategorien;
`[plugins.limits.<kategorie>]` setzt sie einzeln (ADR 0002). Für Gruppierung ist
die Vorgabe im Code (64 MB) bei großen Beständen **zu klein**: Bei 512 Dimensionen
braucht ein Gesicht rund 2 KB, also 100.000 Gesichter etwa 200 MB. Reicht der
Speicher nicht, ruft der Kern das Plugin gar nicht erst auf und nennt Bestand,
Bedarf und Grenze — statt mitten im Gast abzubrechen.

**Der Preis der Kategorie:** Ein Gruppierungs-Plugin *sieht die Embeddings*.
Das sind biometrische Daten, und sie gehen an eine Komponente, die nicht zum
Kern gehört. Sie bleibt im selben Prozess und hat keinen Datei-, Netz- oder
Umgebungszugriff — aber wer ein fremdes Plugin einträgt, sollte wissen, was es
zu sehen bekommt. Ohne Eintrag sieht es nichts: Die eingebauten Verfahren rechnen
im Kern.

Die Antwort trägt Gesichtskennungen, keine Positionen. Ein Plugin darf die Liste
umsortieren; der Kern ordnet über die Kennungen zu und bricht ab, wenn ein
Gesicht fehlt, doppelt oder unbekannt ist — statt eine Lücke still zu schließen.

Ein Beispiel liegt unter [`plugins/cluster-demo/`](plugins/README.md); die
Schnittstelle steht in [`wit/clusterer.wit`](wit/clusterer.wit).

### Embedding-Plugins

Das Verfahren, das aus einem Gesicht einen Vektor macht, lässt sich ebenfalls
austauschen. Der Kern dekodiert das Foto und richtet den Ausschnitt an; der Gast
bekommt 112 × 112 Pixel als RGB-Bytes und gibt 512 Werte zurück.

```toml
[plugins]
embedding = "/pfad/zu/embed-demo.wasm"        # leer = eingebautes ArcFace
embedding_model = "/pfad/zu/gewichten.onnx"   # optional, für den Gast

[plugins.limits.embedding]
fuel = 50000000000                            # Inferenz braucht viel Fuel
memory_mb = 1536                              # ein Modell braucht über 1 GB
```

**Ausrichtung bleibt im Kern.** Das ist die wichtigste Eigenschaft der
Schnittstelle: Gäbe man dem Gast das Rohbild, müsste er die Landmarken selbst auf
die Vorlage abbilden — und zwei Umsetzungen derselben Geometrie ergeben Vektoren,
die sich unterscheiden, ohne dass es auffällt. So sieht jedes Plugin denselben
Ausschnitt, den auch das eingebaute Verfahren sieht.

**Der Preis ist gemessen, nicht geschätzt.** Ein Gast, der die Gewichte selbst
ausführt, ist deutlich langsamer als der Kern:

| Variante | ms je Gesicht | Speicher |
|---|---|---|
| eingebaut, CoreML | 75,6 | — |
| eingebaut, CPU | 137,4 | — |
| tract im Gast (SIMD) | ~845 | > 1 GB |

Der Vektor selbst stimmt: derselbe Ausschnitt ergibt denselben Vektor wie im Kern
(Kosinusabstand −3 · 10⁻⁷). Die Kategorie tauscht Bequemlichkeit gegen
Austauschbarkeit — wer sie einschaltet, tut das für ein anderes Modell, nicht für
Tempo.

**Grenzen, gemessen:** Ein Gast, der ArcFace unter tract selbst ausführt, bricht
bei 1030 MB ab und läuft ab 1031 MB; er verbraucht 19,8 Mrd. Fuel für `load` und
29,2 Mrd. je `embed`. Die Vorgabe im Code (64 MB, 100 Mio. Fuel) reicht dafür
nicht. `photopersons.toml` setzt deshalb unter `[plugins.limits.embedding]`
**1536 MB und 50 Mrd. Fuel** — Untergrenze plus Spielraum.

**Warum je Kategorie und nicht gemeinsam:** Eine gemeinsame Grenze wird immer von
der anspruchsvollsten Kategorie regiert. Stünde `memory_mb` für alle auf 1536,
dürfte ein Export-Plugin 1,5 GB belegen, obwohl es ein paar Kilobyte braucht. Bei
Fuel ist es deutlicher: Der Verbrauch je Millisekunde unterscheidet sich je Last um
Faktor 22, eine gemeinsame Zahl wäre für die eine Kategorie zu klein und für die
andere zu groß. Entschieden in [ADR 0002](docs/adr/0002-grenzen-je-plugin-kategorie.md).

Reißt ein Gast seine Grenze, wird er abgebrochen; die Meldung nennt Plugin, Grenze
und Wert.

**Was der Gast sieht:** einen Ausschnitt eines Gesichts — biometrisches Material.
Es bleibt im Prozess und auf dem Gerät, aber ein fremdes Plugin liest es. Ohne
Eintrag in `[plugins]` passiert nichts davon.

Ein Prüfplugin liegt unter [`plugins/embed-demo/`](plugins/README.md); die
Schnittstelle steht in [`wit/embedder.wit`](wit/embedder.wit).

## Modelle

**Ein Modell wird nicht mitgeliefert** — weder im Repository noch im Paket. Es
muss als ONNX-Datei vorliegen; die Pfade stehen in `models.detector` und
`models.embedding`. Fehlt eine Datei, endet der Befehl mit einer Meldung, die
den erwarteten Pfad nennt. Herkunft und Lizenz der Gewichte stehen in
[`NOTICE`](NOTICE).

### Herunterladen

`make models` lädt beide Dateien nach `models/` und prüft sie gegen die
Prüfsumme unten. Von Hand geht es genauso:

```bash
mkdir -p models
curl -fL -o models/retinaface_r50.onnx \
  https://huggingface.co/nakamura196/retinaface-r50-onnx/resolve/main/retinaface_r50.onnx
curl -fL -o models/arcfaceresnet100-8.onnx \
  https://huggingface.co/onnxmodelzoo/arcfaceresnet100-8/resolve/main/arcfaceresnet100-8.onnx
```

| Rolle | Datei | Größe | SHA-256 |
|---|---|---|---|
| Detektor | `retinaface_r50.onnx` | 104 MiB | `ea3f7d12894980d52d3fd7f3f5cab463d48e9cfbcc06f40616bdeeab3e3f31d1` |
| Embedding | `arcfaceresnet100-8.onnx` | 249 MiB | `f3a6bc281e72f88862f5748b53be3d76b3b48f8f1ab1f4a537941bdc4e1b01da` |

Prüfen:

```bash
shasum -a 256 models/*.onnx     # macOS
sha256sum models/*.onnx         # Linux
```

**Herkunft und Lizenz.** Der Detektor ist ein ONNX-Export der Referenzfamilie
[`biubug6/Pytorch_Retinaface`](https://github.com/biubug6/Pytorch_Retinaface)
(ResNet50, MIT), veröffentlicht als
[`nakamura196/retinaface-r50-onnx`](https://huggingface.co/nakamura196/retinaface-r50-onnx).
Eingabe `[1,3,H,W]` BGR mit Mittelwert 104/117/123, Ausgaben `loc`, `conf`
(Softmax) und `landms` — das passt zu den Voreinstellungen in `[detector]`.
Das Embedding-Modell ist LResNet100E-IR aus dem
[ONNX Model Zoo](https://huggingface.co/onnxmodelzoo/arcfaceresnet100-8)
(Apache-2.0), Eingabe `[1,3,112,112]`, Ausgabe 512 Werte.

**Was hier geprüft wurde und was nicht.** Beide Dateien laden mit diesem
Stand und laufen auf Apple Silicon über CoreML; `scan` → `detect` → `embed` →
`cluster` lief auf einem echten Foto durch (ein Gesicht, Zuversicht 0,9983,
ein 512er-Vektor). Nicht gemessen: Trefferquote über einen Bestand, Laufzeit,
und ob diese Gewichte die beste Wahl sind. Ein Modell aus einer anderen Linie
braucht andere Werte in `[detector]`, aber keinen anderen Code — siehe
`confidence` und `channel_order` unten.

**Pflicht bei Weitergabe:** Wer ein Modell einsetzt oder weitergibt, prüft
dessen Lizenz selbst. Diese README nennt nur, was belegt ist.

**Bauen braucht Netz.** ONNX Runtime wird beim Bauen nachgeladen; ohne Netz
schlägt `cargo build` fehl (siehe `docs/adr/0001`).

GPU-Backends sind opt-in:

```bash
cargo build --release -p photopersons-cli --features photopersons-adapter-vision/coreml
```

Ohne das Feature läuft alles auf der CPU; `inference.backend = "metal"` verlangt
es ausdrücklich.

## Konfiguration

TOML, per `--config <pfad>` übergeben. Alle Abschnitte sind optional; fehlende
Werte kommen aus sicheren Defaults. Ohne `--config` gilt ausschließlich das
Eingebaute — es wird keine Datei gesucht, auch keine `photopersons.toml` im
Arbeitsverzeichnis. Der Hilfetext von `--config` sagt es, die Pfade in
[`photopersons.toml`](photopersons.toml) sind der vorgesehene Ausgangspunkt.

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
method = "hdbscan"        # hdbscan | dbscan
threshold = 0.45          # Kosinusabstand; nur bei dbscan als Radius
min_points = 3
min_cluster_size = 3
hdbscan_min_faces = 200   # darunter läuft dbscan; 0 = kein Rückfall

[recognition]
threshold = 0.68          # Kosinusabstand, bis zu dem zugeordnet wird
ambiguity_margin = 0.02   # Mindestabstand zur zweiten Person; 0 = immer entscheiden
references = "assigned"   # assigned = nur benannte Gesichter; all = auch erkannte

[plugins]
export = ""               # Pfad zu einer Ausgabe-Komponente; leer = JSON
clustering = ""            # Pfad zu einer Gruppierungs-Komponente; leer = Kern
embedding = ""             # Pfad zu einer Embedding-Komponente; leer = ArcFace
embedding_model = ""      # Gewichte für die Komponente; leer = der Gast bekommt keine
fuel = 100000000          # Rechenzeitgrenze je Aufruf — Rückfall für alle Kategorien
memory_mb = 64            # Speicher des Gasts — Rückfall

[plugins.limits.embedding]
# Gemessen: load 19,8 Mrd. Fuel, embed 29,2 Mrd.; Speicher ab 1031 MB.
fuel = 50000000000
memory_mb = 1536

[embedding]
size = 112
mean = [127.5, 127.5, 127.5]   # ArcFace-Referenz
std = [127.5, 127.5, 127.5]
dimensions = 512

[detector]
size = 640
mean = [104.0, 117.0, 123.0]  # in der Reihenfolge von channel_order
std = [1.0, 1.0, 1.0]
score_threshold = 0.5
nms_iou = 0.4
max_faces = 750
strides = [8, 16, 32]
min_sizes = [[16.0, 32.0], [64.0, 128.0], [256.0, 512.0]]
aspect_ratios = [1.0]
variance = [0.1, 0.2]
confidence = "softmax"    # softmax | logits
channel_order = "bgr"     # rgb | bgr
```

Der `[detector]`-Abschnitt beschreibt das Modell: Größe, Normalisierung,
Schwellwerte, Anker-Layout und zwei Angaben, die leicht zu übersehen sind und
die Zahlen still verfälschen:

- **`confidence`** — liefert das Modell bereits Wahrscheinlichkeiten (`softmax`)
  oder rohe Logits (`logits`)? Die Referenzfamilie aus
  [`biubug6/Pytorch_Retinaface`](https://github.com/biubug6/Pytorch_Retinaface)
  endet mit Softmax. Wer hier das Falsche einträgt, bekommt Zuversichten um 0,7
  statt 0,99 — plausible Zahlen, falsche Skala.
- **`channel_order`** — liest das Modell BGR (wie OpenCV, Standard der
  Referenzfamilie) oder RGB? `mean` gilt in derselben Reihenfolge.

Beide sind keine Feinheiten: Sie entscheiden, ob eine Schwelle von 0,9 etwas
findet oder nichts. Die Defaults passen zur Referenzfamilie.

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
  application/            Anwendungsfälle; kennen nur Ports
  infrastructure/         Konfiguration (TOML) und Logging
  adapter-persistence/    Bestand im Arbeitsspeicher (Tests, Werkzeuge)
  adapter-sqlite/         Bestand in SQLite
  adapter-scan/           Dateisystem: Bilder finden, hashen, lesen
  adapter-vision/         Dekodierung, Vorverarbeitung, ONNX-Inferenz
    fixtures/             Fixture-Modell für die Tests (keine Gewichte)
  adapter-plugin/         Plugin-Host: lädt WASI-Komponenten unter Wasmtime
  cli/                    Kommandozeile (clap)
  bench/                  Benchmark-Gerüst (`make bench`)

wit/                      die Plugin-Schnittstellen (formatter, clusterer, embedder)
plugins/                  Beispiel- und Prüfplugins; eigene Crates außerhalb des Workspace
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

Apache-2.0; der Text liegt in [`LICENSE`](LICENSE). Bestandteile Dritter und die
Herkunft der Modelle stehen in [`NOTICE`](NOTICE). Was sich zwischen zwei
Versionen geändert hat, steht in [`CHANGELOG.md`](CHANGELOG.md) — die Langfassung
jeder Version in `docs/notes/release-<version>.md`.

Das Werkzeug ist für nicht-kommerzielle Nutzung vorgesehen. Diese Angabe
bestimmt die Wahl der Modelle, nicht die Lizenz des Codes: Die verbreiteten
RetinaFace-Gewichte aus `deepinsight/insightface` sind auf Forschung
beschränkt, die aus `biubug6/Pytorch_Retinaface` stehen unter MIT.
