---
feature: detector-accuracy
status: implemented
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - tools/**
---

# PRD — Zuversichten und Farbkanäle im Detektor korrigieren (`detector-accuracy`)

## Problem

Bei der ersten Prüfung mit einem echten RetinaFace-Modell (ResNet50, ONNX) sind zwei Abweichungen aufgefallen, die die gespeicherten Werte verfälschen.

**Zuversichten sind falsch skaliert.** Das Modell liefert bereits Softmax-Wahrscheinlichkeiten — `conf` summiert je Anker auf 1. Unser `decode` wendet Sigmoid auf die Differenz der beiden Werte an, also die Formel für rohe Logits. Gemessen auf 26 echten Fotos:

```text
gespeichert:  min 0.691  max 0.731
erwartet:                 ~0.99
```

Ein Schwellwert von 0,5 funktioniert zufällig, weil die Ordnung erhalten bleibt. Ein Schwellwert über 0,73 findet nichts. Jede spätere Entscheidung — Clustering-Schwelle, Zuordnung zu Personen — erbt den Fehler, und er ist unsichtbar: Die Zahlen sehen plausibel aus.

**Farbkanäle sind vertauscht.** Die Referenzimplementierung (`biubug6/Pytorch_Retinaface`) rechnet in BGR, weil sie mit OpenCV liest. Wir übergeben RGB. Auf den Testbildern gemessen: gleiche Gesichterzahl, maximale Zuversicht unterscheidet sich um rund 0,002. Bei ResNet50 also klein, bei kleineren Modellen riskanter. Semantisch ist es falsch, unabhängig von der Wirkung.

Beides sind Eigenschaften des **Modells**, nicht des Codes — und gehören deshalb in die Konfiguration.

## Ziel

`[detector]` bekommt zwei Felder: `confidence` (`softmax` | `logits`) und `channel_order` (`rgb` | `bgr`). Die Defaults entsprechen der Referenzfamilie: `softmax`, `bgr`, Mittelwert 104/117/123. Ein anderes Modell braucht andere Werte, aber keinen anderen Code.

Nach der Änderung stimmen die gespeicherten Zuversichten mit dem Modell überein, und jede Schwelle ist brauchbar.

## Nutzer

- **Menschen mit Fotobestand:** bekommen Zuversichten, denen sie trauen können, und damit Schwellwerte, die sie begründen können.
- **Die folgenden Features:** Clustering und Zuordnung arbeiten mit korrekt skalierten Werten statt mit einer monotonen Verzerrung.
- **Entwickler:** finden die Modellannahmen an einer Stelle in der Konfiguration, statt sie im Code zu suchen.

## Umfang

- `[detector] confidence` und `[detector] channel_order`, beide mit Validierung.
- Defaults für die Referenzfamilie, inklusive `mean = [104, 117, 123]`.
- Vorverarbeitung tauscht die Kanäle gemäß `channel_order`.
- Dekodierung wertet `conf` je nach `confidence` als Softmax-Wahrscheinlichkeit oder als Logits aus.
- Zweites Fixture-Modell mit Softmax-Ausgabe, damit beide Wege ohne fremde Dateien geprüft sind.
- Dokumentation in README und Tech Spec.
- **Nachtrag in der NOTICE** (Modellannahmen neben der Herkunft der Gewichte) nach dem Merge von #17, das die Datei anlegt. Hier bewusst nicht enthalten: Die Datei existiert auf diesem Branch noch nicht, und ein zweiter Entwurf derselben Datei in zwei offenen PRs wäre ein vermeidbarer Konflikt.
- Ein übersprungener Test gegen echte Gewichte, gesteuert über `PHOTOPERSONS_TEST_MODEL`.

## Nicht-Ziele

- **Keine automatische Erkennung des Modus.** Eine Heuristik, die stillschweigend falsch rät, wäre schlimmer als ein expliziter Wert: Der Fehler wäre wieder unsichtbar.
- Keine Änderung an Anker-Layout, NMS oder Schwellwerten. Das eine ist Modellkonfiguration, das andere Verhalten.
- Keine Modellgewichte im Repository.
- **Keine Migration gespeicherter Zuversichten.** Wer bereits mit dem falschen Modus gerechnet hat, muss die Fotos neu untersuchen lassen; das ist ein Befehl, kein Datenumbau. Siehe Offene Punkte.
- Keine Qualitätsbewertung auf WIDER FACE oder ähnlichen Benchmarks.

## Akzeptanzkriterien

- **AC-1** `confidence = "softmax"` übernimmt den Gesichtswert unverändert als Wahrscheinlichkeit; `confidence = "logits"` rechnet ihn über die Differenz der beiden Werte aus. Beide Wege sind gegen Fixture-Modelle geprüft.
- **AC-2** `channel_order = "bgr"` übergibt die Kanäle in der Reihenfolge Blau, Grün, Rot an das Modell, `rgb` in der Reihenfolge Rot, Grün, Blau. Geprüft an einem Bild mit unterscheidbaren Kanälen.
- **AC-3** Ein unbekannter Wert für `confidence` oder `channel_order` führt zu einer Fehlermeldung, die Datei und Feld nennt.
- **AC-4** Die Defaults entsprechen der Referenzfamilie: 640 Pixel, `bgr`, Mittelwert `[104, 117, 123]`, Streuung `[1, 1, 1]`, `softmax`.
- **AC-5** Mit echten Gewichten liefert das Werkzeug Zuversichten über 0,9 auf einem Bild mit klarem Gesicht; der Test läuft nur mit gesetztem `PHOTOPERSONS_TEST_MODEL` und ist sonst übersprungen.

## Abgleich mit der Verfassung

- **Layering:** Die neuen Typen liegen im Vision-Adapter, die Konfiguration in der Infrastruktur, die Abbildung im CLI. Der Kern bleibt unberührt.
- **Austauschbarkeit:** Das ist der Zweck. Modellannahmen werden Konfiguration statt Code (Architektur 3 und 4).
- **Lokal und offline:** unverändert.
- **Datenschutz:** unverändert. Die Zuversichten werden genauer, nicht persönlicher.
- **Rust 2024:** kein `unsafe`, keine neuen Abhängigkeiten.
- **Performance:** unverändert; ein zusätzlicher Kanaltausch im Vorverarbeitungsschritt.
