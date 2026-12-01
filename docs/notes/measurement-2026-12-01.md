# Messung: Durchsatz der Pipeline, 2026-12-01

Erste Zahlen aus `photopersons-bench`, dem Benchmark-Gerüst aus dem Feature `bench`
(Issue #73). Dazu eine Messung, die **nicht** im Gerüst steckt: was es kostet, Daten
über die Wasm-Grenze eines Plugins zu reichen.

Maschine: macOS, Apple Silicon (aarch64), 10 Kerne, Rust 1.100, Release-Profil ohne
LTO. Korpus: 25 JPEG und ein HEIC aus `Examples/`. Modelle: RetinaFace ResNet50 und
ArcFace LResNet100E-IR, dieselben wie in `make models`.

## Was jetzt wiederholbar ist

```bash
make bench                 # Median über drei Läufe, CoreML-Bau
make bench BACKEND=cpu     # derselbe Lauf, portabler Bau
make bench REPEATS=5
```

| Stufe | CoreML | CPU | Verhältnis |
|---|---|---|---|
| scan (26 Dateien, Prüfsummen) | 45,0 ms · 1,7 ms/Datei | 41,9 ms · 1,6 ms/Datei | — |
| decode (26 Fotos, 1 fehlgeschlagen) | 912,1 ms · 35,1 ms/Foto | 910,7 ms · 35,0 ms/Foto | — |
| detect (26 Fotos) | 2 149,7 ms · **82,7 ms/Foto** | 8 589,0 ms · **330,3 ms/Foto** | **4,0 ×** |
| embed (20 Gesichter) | 1 512,4 ms · **75,6 ms/Gesicht** | 2 748,7 ms · **137,4 ms/Gesicht** | 1,8 × |
| cluster (2 000 Vektoren, HDBSCAN) | 2 226,8 ms · 1,1 ms/Vektor | 2 217,8 ms · 1,1 ms/Vektor | — |
| Modellstart (einmal je Lauf) | 1 216 ms | 54 ms | 22 × |

Dekodierung und Clustering sind backendunabhängig — sie rechnen nicht auf dem Modell.
Detektion und Embedding sind es nicht, und der Unterschied ist der Grund, warum
`make` mit CoreML baut.

**Der Modellstart kehrt sich um:** CoreML kompiliert das Netz beim ersten Laden
(1,2 s), die CPU liest die Gewichte (54 ms). Bei 26 Fotos zahlt sich das nicht aus;
bei 100 000 schon. Für einen Lauf über 26 Fotos ist die Zahl „82,7 ms je Foto" also
ehrlich erst ab dem zweiten Foto.

### Der alte Wert ist reproduziert

`docs/notes/measurement-2026-11-28.md` nennt **331 ms je Foto** für die Detektion.
Der neue Lauf im portablen Bau misst **330,3 ms**. Die Differenz ist Rundung, nicht
Fortschritt: Die Zahl von damals war ein CPU-Wert, und sie war richtig. Was fehlte,
war der Vergleich daneben — und der heißt 82,7 ms.

Das ist der Nutzen des Gerüsts in einem Satz: Eine Zahl von 2026-11-28 ließ sich
nicht nachrechnen, ohne ein Wegwerf-Crate zu schreiben. Jetzt genügt `make bench`
und ein Blick auf die Zeile `backend` im Kopf.

## Was das Gerüst nicht misst: die Plugin-Grenze

Für die drei offenen Kategorie-Features (Detektor, Embedding, Metadaten) ist die
entscheidende Zahl nicht die der Pipeline, sondern die der Grenze: Was kostet es,
Daten in eine Wasm-Komponente zu reichen? Am 2026-12-01 mit einem Wegwerf-Crate
außerhalb des Repos gemessen — Wasmtime 51 (dieselbe Version wie der Host), ein
Gast mit `list<u8>` rein und raus.

| Nutzlast | kopieren | hin und zurück | Fuel je Aufruf |
|---|---|---|---|
| 112×112×3 `f32` (150 KB, ein Ausschnitt) | 0,007 ms | 0,008 ms | 228 |
| 640×640×3 `u8` (1,2 MB, Detektor-Eingabe) | 0,040 ms | 0,073 ms | 228 |
| JPEG Median (3,1 MB) | 0,060 ms | 0,120 ms | 228 |
| JPEG Maximum (10,6 MB) | 0,315 ms | 0,648 ms | 228 |

**Der Transport ist kein Problem.** Ein 10,6-MB-Foto durch die Grenze kostet 0,3 ms —
gegen 82,7 ms Detektion sind das 0,4 %. Die ABI darf große Nutzlasten tragen; die
Frage ist nur, *was* drinsteht.

**Zwei Grenzen aus `photopersons.toml` sind zu klein, und niemand hat es gemerkt:**

1. `fuel = 100000000`. Gemessen gegen Rechenlast: **rund 1,57 Mio Fuel je
   Millisekunde**, stabil über drei Größenordnungen (6,7 ms · 67 ms · 335 ms).
   Die Vorgabe entspricht damit **etwa 64 ms Rechenzeit**. Jedes Plugin, das ein
   Modell ausführt, wird abgebrochen, bevor es fertig ist.
2. `memory_mb = 64`. Ein 12-MP-Foto sind roh 36 MB; mit Puffern und einem Tensor
   reicht das nicht. Gemessen: 60 MB Nutzlast gehen durch, 70 MB werden abgewiesen.

Beides ist keine Vermutung, sondern der Zweck der Zahlen — nur eben nie gegen echte
Arbeit kalibriert. Es zu ändern ist eine Entscheidung für das jeweilige
Kategorie-Feature, nicht für dieses Werkzeug.

## Der Gast, der ein Modell selbst ausführt

Für die Embedding-Kategorie (`embedding-plugin`, #75) war die Frage nicht die Pipeline,
sondern der Gast: Kann eine WASI-Komponente ein Modell rechnen, und was kostet das?

Gemessen mit derselben Datei, die der Kern benutzt (`arcfaceresnet100-8.onnx`, 248 MB),
in einer Komponente unter Wasmtime 51, Eingabe `[1, 3, 112, 112] f32`.

| Variante | ms je Gesicht | Speicher | Vektor |
|---|---|---|---|
| ort + CoreML (der Kern) | **75,6** | — | Referenz |
| ort CPU (der Kern portabel) | **137,4** | — | gleich |
| tract nativ | ~512 | — | nicht verglichen |
| tract in wasm, **ohne** SIMD | ~3 747 | > 1 GB | gleich |
| tract in wasm, **mit** SIMD | **~845** | > 1 GB | Kosinusabstand −3 · 10⁻⁷ |

Vier Dinge, die daraus folgen:

1. **Es geht.** `tract-onnx` übersetzt nach `wasm32-wasip2`; die Komponente ist 18,5 MB ohne
   Gewichte. Der Gast rechnet richtig: derselbe Ausschnitt ergibt denselben Vektor wie der
   Kern, die größte Einzelabweichung ist 4,7 · 10⁻⁵ — Gleitkommarauschen, keine Abweichung
   im Verfahren.
2. **SIMD ist Pflicht, nicht Kür.** Ohne `+simd128` ist der Gast 4,3-mal langsamer (3 747 ms
   gegen 845 ms). Das ist keine Optimierung, die man später nachholt; ohne sie ist die
   Kategorie unbrauchbar.
3. **Speicher ist die harte Grenze.** Eingegrenzt auf ein Megabyte: bei **1030 MB** bricht
   der Gast beim Laden ab, bei **1031 MB** läuft er. Die Vorgabe `memory_mb = 64` liegt um
   den Faktor 16 darunter. `photopersons.toml` steht seit Issue #77 auf **1536** —
   Untergrenze plus rund 50 % Spielraum. Der Code-Default bleibt 64; er ist der sichere Wert
   für alle, die keine Datei mitgeben (Verfassung, Security 7).
4. **Das Modell geht durch die Grenze.** Die Sandbox gibt dem Gast kein Dateisystem, also
   reicht der Host die 248 MB als Bytes herein: 1,25 s Ladezeit je Start. Das ist der Preis
   dafür, dass Gewichte zur Laufzeit aus der Konfiguration kommen (Architektur 4) und nicht
   in die Komponente wandern.

**Die ABI-Entscheidung folgt daraus, nicht aus dem Tempo.** Weil Dekodieren 35 ms je Foto
kostet und Ausrichten Geometrie des Kerns ist, bekommt der Gast einen fertigen Ausschnitt
(37 632 Bytes) statt eines Bildes (bis 10,6 MB). Durch die Grenze kostet er 0,007 ms — die
Entscheidung ist also nicht knapp, sie ist eindeutig.

### Rot-Probe

Alle sieben Akzeptanzkriterien wurden gegen den Zustand vor ihrer Umsetzung rot gesehen:

| Kriterium | Eingriff | Ergebnis |
|---|---|---|
| AC-1 | Verzweigung fest auf den eingebauten Weg | rot |
| AC-2 | Ausschnittgröße auf 56 statt 112 | rot (9 408 statt 37 632 Bytes) |
| AC-3 | Längenmeldung ohne Zahlen | rot |
| AC-4 | Endlichkeitsprüfung abgeschaltet | rot |
| AC-5 | Normierung entfernt | rot |
| AC-6 | Fehlertext ohne Plugin-Pfad | rot |
| AC-7 | `load`-Fehler verschluckt | rot |

## Grenzen dieser Messung

- **26 Fotos.** Das reicht für den Durchsatz je Einheit, nicht für eine Aussage über
  100.000 Fotos. Eine Hochrechnung von 82,7 ms × 100 000 = 2,3 Stunden ist eine
  Rechnung, keine Messung.
- **Eine Maschine, ein Bau.** Zwei Zahlen sind nur vergleichbar, wenn Bauart,
  Backend und Modelle gleich sind. Der Kopf der Ausgabe nennt genau diese drei.
- **Kein Qualitätsanteil.** Das Gerüst misst Dauer. Es sagt nichts über Trefferquote,
  nichts über den richtigen Schwellwert und nichts über `hdbscan_min_faces`; diese
  Lücken stehen unverändert in `docs/arc42.md`, Abschnitt 11.
- **Keine Zeitgrenze als Test.** Die sieben Tests des Gerüsts prüfen die Form, nicht
  die Uhr — jede andere Entscheidung wäre auf fremder Hardware rot, ohne etwas zu
  sagen.
- **Die Plugin-Zahlen sind nicht reproduzierbar.** Das Mess-Crate lag unter `/tmp`
  und ist nicht im Repo. Wer sie wiederholen will, braucht ein WIT mit
  `list<u8> -> list<u8>` und einen Host, der `Store::set_fuel` vor dem
  Instanziieren setzt — sonst scheitert schon das Anlegen an `OutOfFuel`. Als Stufe
  gehören diese Zahlen in das Kategorie-Feature, wo die ABI tatsächlich entsteht.

## Folgerungen

1. **Regel 8 hat jetzt einen Maßstab.** `make bench` liefert je Stufe eine Zahl, die
   sich nachrechnen lässt; der Vergleichsstand steht oben.
2. **CoreML halbiert bis viertelt die heißen Stufen** — und der Gewinn liegt ganz in
   `detect`. Das ist die Bestätigung der Entscheidung, `make` mit dem Feature zu
   bauen, und die Begründung, warum der Benchmark sie kennt.
3. **Die Detektion bleibt der Engpass**, bei CoreML wie bei der CPU. Wer die Laufzeit
   für 100.000 Fotos halbieren will, arbeitet dort.
4. **Vor dem Detektor-Plugin steht eine Machbarkeitsfrage**, keine Durchsatzfrage:
   `ort` lässt sich nicht nach wasm übersetzen, ein Gast bräuchte tract oder candle
   ohne CoreML und ohne Threads. Der Transport ist billig — ob die Rechnung trägt,
   ist offen.
5. **Fuel und Speicher der Plugins brauchen neue Vorgaben**, sobald eine Kategorie
   ein Modell ausführt. Heute sind beide Werte zu klein für jede Inferenz.
