# Messung: Kette mit echten Gewichten

Stand: 2026-11-28. Gemessen auf Apple Silicon (macOS, aarch64), Rust 1.100,
Release-Bau ohne LTO. Alle Zahlen sind mit dem eigenen Binary erzeugt, nicht
geschätzt.

## Warum diese Messung

Die Tests bis hier prüfen die Kette, nicht ihr Ergebnis: Fixture-Modelle liefern
konstante Tensoren, damit ist die Verarbeitung belegt, aber nicht, ob die
Vektoren Personen trennen. Diese Messung schließt die Lücke für einen
konkreten Bestand — und sie ist der erste Punkt, an dem ein Fehler in der
Vorverarbeitung (Ausrichtung, Normalisierung, Kanalreihenfolge) als „Clustering
funktioniert nicht" sichtbar würde.

## Aufbau

| Teil | Modell | Herkunft |
|---|---|---|
| Detektion | RetinaFace ResNet50 (ONNX, 16800 Anker, 640×640) | `nakamura196/retinaface-r50-onnx`, MIT |
| Embedding | ArcFace R100 / w600k_r50 (ONNX, 112×112 → 512) | `DavidHoa/buffalo_l`, MIT |

Beide Modelle liegen nur lokal unter `/tmp/models`, nicht im Repository
(Lizenz und Größe, siehe `NOTICE`).

Daten: 26 Fotos aus `Examples/`, 20 erkannte Gesichter, ein HEIF-Foto nicht
dekodierbar (erwartet).

Konfiguration: `[detector] confidence = "softmax"`, `channel_order = "bgr"`,
`mean = [104, 117, 123]`; `[embedding]` mit den ArcFace-Vorgaben
(112×112, `(pixel − 127.5) / 127.5`).

## Ergebnis: Die Vektoren trennen Personen

Paarweise Kosinusabstände aller 20 Gesichter (190 Paare):

```text
0.10–0.15   #            1
0.20–0.25   #            1
0.25–0.30   ##           2
0.30–0.35   #####        5
0.35–0.40   ########### 11
0.40–0.45   ############ 12
0.45–0.50   #######      7
0.55–0.60   #            1
0.75–0.80   #            1
0.80–0.85   ########### 11
0.85–0.90   ################ 16
0.90–0.95   ##################### 21
0.95–1.00   ###################### 22
1.00–1.05   ########################### 27
1.05–1.10   #################################### 36
1.10–1.15   ################ 16
```

Klar zweigipflig mit einer **Lücke zwischen 0,60 und 0,75**: Darunter liegen
Paare derselben Person, darüber Paare verschiedener Personen. Das ist die
Eigenschaft, die einen Schwellwert überhaupt begründbar macht.

## Clustering auf dem echten Bestand

Zwei Kennzahlen, die keine Personenetiketten brauchen:

1. **Verletzungen** — zwei Gesichter desselben Fotos gehören zwangsläufig zu
   verschiedenen Personen. Landen sie in derselben Gruppe, ist das nachweislich
   falsch.
2. **Trennlücke** — größter Abstand innerhalb einer Gruppe gegen kleinsten
   Abstand zwischen zwei Gruppen. Positiv heißt: Es gibt einen Schwellwert, der
   alle Gruppen sauber trennt.

DBSCAN, `min_points = 2`:

| `threshold` | Gruppen | Rauschen | Verletzungen | Trennlücke |
|---|---|---|---|---|
| 0,30 | 3 | 13 | 0 | +0,504 |
| 0,35 | 3 | 10 | 0 | +0,366 |
| 0,40 | 5 | 3 | 0 | −0,127 |
| **0,45 – 0,75** | **4** | **3** | **0** | **+0,214** |
| 0,80 | 3 | 3 | 2 | −0,129 |

Das Plateau von 0,45 bis 0,75 liefert **dasselbe Ergebnis** — bei einem
Schwellwert, der irgendwo in der Lücke der Distanzverteilung liegt. Unter 0,40
zerfällt zu viel, ab 0,80 verschmelzen zwei Personen (und die Verletzungen
zeigen es).

DBSCAN, `min_points = 3`: nur 2 Gruppen, 7 Rauschen, keine Verletzungen,
Trennlücke +0,412. Konservativer: Gruppen aus zwei Gesichtern können die
Kernbedingung nicht erfüllen und bleiben Rauschen.

HDBSCAN, alle geprüften Einstellungen (`min_points` 2–5, `min_cluster_size`
2–4): **1 bis 2 Verletzungen**, Trennlücke nur +0,03 bis +0,07, größter Abstand
innerhalb einer Gruppe bis 0,90.

Das ist der auffälligste Befund: **HDBSCAN, die Vorgabe, schneidet auf diesem
Bestand schlechter ab als DBSCAN.** Bei 20 Punkten im 512-dimensionalen Raum
hat die Einzelverknüpfungs-Hierarchie zu wenig Dichte, um eine Brücke zwischen
zwei Personen nicht zu überqueren; ein Gesicht aus einem Foto landet bei einem
Gesicht aus demselben Foto in einer Gruppe. HDBSCAN ist für größere Bestände
gedacht — hier ist die Stichprobe zu klein, um seine Stärke (variable Dichte)
auszuspielen, und seine Schwäche (Verkettung) zeigt sich sofort.

## Skalierung

Mit synthetischen Vektoren (50 Personen, Streuung so gewählt, dass Abstände
innerhalb einer Person 0,13–0,20 und zwischen Personen ab 0,84 liegen — also
etwa die Verhältnisse der echten Daten):

| Gesichter | DBSCAN-Gruppen | Rauschen | Dauer |
|---|---|---|---|
| 200 | 50 (korrekt) | 0 | 0,02 s |
| 500 | 50 (korrekt) | 0 | 0,10 s |
| 1.000 | 50 (korrekt) | 0 | 0,37 s |
| 2.000 | 50 (korrekt) | 0 | 1,48 s |
| 5.000 | 50 (korrekt) | 0 | 9,30 s |

Die Laufzeit ist quadratisch, wie erwartet: fünfmal so viele Punkte, 25-mal so
lange (0,37 s × 25 = 9,25 s). Hochgerechnet auf 100.000 Gesichter sind das rund
**60 Minuten** — ohne Index, bewusst (siehe Nicht-Ziele im PRD).

HDBSCAN braucht auf denselben Daten etwas mehr (2.000 Gesichter: 2,26 s gegen
1,48 s), weil Kernabstände und Minimalbaum zwei quadratische Durchläufe sind.

## Inferenzzeiten

| Schritt | Messung |
|---|---|
| Detektion (RetinaFace R50, 640×640) | 8,6 s für 26 Fotos → **331 ms je Foto** |
| Embedding (ArcFace R100, 112×112) | 41,7 ms je Gesicht (reine Inferenz, CPU) |
| Embedding über die Kette | 1,96 s für 20 Gesichter aus 26 Fotos, davon 0,08 s Modellstart |
| Clustering | siehe oben |

Für 100.000 Fotos mit je einem Gesicht heißt das grob: Detektion 9 Stunden,
Embedding 70 Minuten, Clustering 1 Stunde — auf einem Gerät, ohne GPU. Die
Detektion ist der Engpass, nicht das Clustering.

## Grenzen dieser Messung

- **20 Gesichter aus 26 Fotos.** Das reicht für die Frage „trennen die Vektoren
  überhaupt", nicht für eine Aussage über Trefferquoten. Für belastbare Zahlen
  bräuchte es einen Bestand mit bekannten Personen und mehrere hundert
  Gesichter — und eine rechtliche Grundlage für die Bilder.
- **Das Verletzungskriterium ist ein Proxy.** „Zwei Gesichter aus einem Foto
  sind verschiedene Personen" gilt fast immer — außer bei Spiegelungen und
  Doppelbelichtungen. Es ist ein hartes Kriterium für falsche Zusammenführungen,
  sagt aber nichts über verpasste Zusammenführungen (zwei Fotos derselben
  Person, die getrennt bleiben).
- **Die synthetischen Vektoren sind idealisiert:** Eine Person ist ein Punkt mit
  isotroper Streuung. Echte Gesichter haben Ausreißer (Profil, Unschärfe,
  Sonnenbrille), die hier fehlen. Die Skalierungstabelle ist deshalb eine
  Laufzeitmessung, keine Qualitätsaussage.
- **Nur CPU.** Metal/CoreML ist verdrahtet, aber nicht gemessen; die Zahlen
  gelten für den portablen Standardbau.

## Folgerungen

1. **Die Kette ist in Ordnung.** Ausrichtung, Normalisierung und
   Kanalreihenfolge führen zu Vektoren, die Personen trennen. Der Aufwand in
   `face-embedding` (Landmarken, Ähnlichkeitstransformation, Länge eins) war
   nicht umsonst.
2. **Der Schwellwert ist begründbar:** 0,45 bis 0,75 liefern dasselbe Ergebnis;
   die Mitte (0,60) liegt in der Lücke der Verteilung. Die Vorgabe 0,45 liegt am
   unteren Rand des Plateaus und funktioniert.
3. **Die Vorgabe `hdbscan` ist für kleine Bestände die schlechtere Wahl.** Auf
   20 Gesichtern produziert sie nachweislich falsche Gruppen. Entweder wird die
   Vorgabe `dbscan`, oder HDBSCAN bekommt eine Mindestbestandsgröße, unter der
   es auf DBSCAN zurückfällt. Das ist eine Entscheidung, keine Messung.
4. **Die Detektion ist der Engpass**, nicht das Clustering. Wer die Laufzeit
   für 100.000 Fotos halbieren will, arbeitet an `detect`, nicht an `cluster`.
