---
feature: face-detection
status: implemented
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - sdd.config.yaml
  - README.md
  - docs/adr/**
---

# PRD — Gesichter erkennen (`face-detection`)

## Problem

Der Bestand ist erfasst, aber er enthält nur Dateien: Pfade, Größen, Prüfsummen. Kein Pixel wurde angesehen. Ohne Gesichtsbereiche gibt es nichts, wovon ein Embedding berechnet werden könnte — die gesamte restliche Pipeline hängt an diesem Schritt.

Hier liegt zugleich das größte technische Risiko des Projekts: eine Inferenz-Laufzeit, die auf Apple Silicon über Metal und auf Linux ohne GPU über die CPU läuft, ohne Modelle einzukompilieren. Ein Risiko gehört an den Anfang, nicht ans Ende einer Pipeline, die darauf wartet.

## Ziel

`photopersons detect` findet Gesichter in den Fotos des Bestands und speichert je Gesicht Lage, Größe und Zuversicht. Ein zweiter Lauf überspringt Fotos, die bereits untersucht wurden. Detektor und Backend kommen aus der Konfiguration: Ein anderes Modell oder ein anderes Backend ist eine Konfigurationsänderung, keine Codeänderung.

Nach dem Lauf steht eine Zahl, die die Frage beantwortet, ob die übrigen Features überhaupt etwas zu tun haben: wie viele Gesichter im Bestand stecken.

## Nutzer

- **Menschen mit großem Fotobestand:** sehen nach dem Lauf, wie viele Gesichter gefunden wurden, ohne dass ein Bild das Gerät verlässt.
- **Die folgenden Features:** bekommen Gesichtsbereiche mit stabiler Kennung als Eingabe für Embeddings.
- **Entwickler am Projekt:** bekommen die Inferenzkette als geprüfte Bausteine — Dekodierung, Vorverarbeitung, Anker, Dekodierung der Boxen, NMS —, die unabhängig vom konkreten Modell prüfbar sind.

## Umfang

- **Bilddekodierung** für JPEG, PNG, WebP, TIFF und AVIF. HEIF/HEIC wird als nicht dekodierbar gemeldet, nicht stillschweigend übersprungen.
- **Vorverarbeitung:** Letterbox-Skalierung auf die Modellgröße, Normalisierung auf den Wertebereich des Modells, NCHW-Tensor. Die Rückrechnung der Koordinaten gehört dazu.
- **RetinaFace-Nachverarbeitung:** Anker aus Strides und Skalen, Dekodierung der Offsets, Schwellwert, Non-Maximum-Suppression. Als reine Funktionen, ohne Modell prüfbar.
- **`RetinaFaceDetector`** hinter dem Port `FaceDetector`, Modell aus `models.detector`.
- **Backendwahl** aus `inference.backend` (`auto`, `cpu`, `metal`, `cuda`, `rocm`, `openvino`). Bei `auto` fällt ein nicht verfügbares Backend auf CPU zurück; ein ausdrücklich verlangtes, nicht verfügbares Backend ist ein Fehler.
- **Schema-Migration auf Version 2** mit Tabelle `faces`: Bild, Bereich, Zuversicht, Modellkennung.
- **`photopersons detect`** mit Zusammenfassung und Wiederaufsetzen.
- **ADR 0001** zur Wahl von ONNX Runtime als erstem Backend.

## Nicht-Ziele

- Keine Embeddings, kein Clustering, keine Zuordnung zu Personen. Das sind die nächsten Features.
- Kein Training, keine Modellkonvertierung, kein Herunterladen von Gewichten. Fehlt die Modelldatei, endet der Befehl mit einer Meldung, die den erwarteten Pfad nennt.
- Kein Alignment und kein Zuschneiden der Gesichter — das gehört zum Embedding-Schritt.
- Keine HEIF/HEIC-Dekodierung. Eine C-Bibliothek dafür würde die CI plattformabhängig machen.
- Keine Genauigkeitszusage für die Erkennung. Ohne Gewichte im Repository ist nur die Verarbeitungskette belegbar, nicht die Erkennungsleistung.
- Keine Stapelverarbeitung mehrerer Bilder je Inferenzaufruf (Batch-Tuning) und keine GPU-Optimierung über die Backendwahl hinaus.
- Keine Gesichtsverfolgung über Bildserien und keine Erkennung von Profilen als eigenes Verfahren.

## Akzeptanzkriterien

- **AC-1** Ein Bild wird für JPEG, PNG, WebP, TIFF und AVIF dekodiert. Ein nicht dekodierbares Format, insbesondere HEIF, liefert einen typisierten Fehler und bricht den Lauf nicht ab.
- **AC-2** Die Vorverarbeitung erzeugt einen NCHW-Tensor der Modellgröße mit Letterbox: Das Seitenverhältnis bleibt erhalten, und die Rückrechnung von Modell- auf Bildkoordinaten ist exakt umkehrbar.
- **AC-3** Die Anker-Erzeugung entspricht den RetinaFace-Strides und -Skalen; Anzahl und Reihenfolge sind gegen bekannte Werte geprüft.
- **AC-4** Die Dekodierung wandelt Anker-Offsets und Zuversichten in Pixelboxen um; eine synthetische Modellausgabe ergibt die erwartete Box.
- **AC-5** Die Non-Maximum-Suppression entfernt überlappende Boxen oberhalb der IoU-Schwelle und behält die mit der höchsten Zuversicht.
- **AC-6** Ein ONNX-Modell wird aus der Konfiguration geladen und ausgeführt. Fehlt die Datei, nennt der Fehler den Pfad; ein vorhandenes Modell wird tatsächlich ausgeführt und liefert Boxen.
- **AC-7** Das Backend aus der Konfiguration wird gewählt. Ein nicht verfügbares Backend führt bei `auto` zum Rückfall auf CPU und bei ausdrücklicher Wahl zu einem Fehler.
- **AC-8** Erkannte Gesichter werden mit Bild, Bereich, Zuversicht und Modellkennung gespeichert. Ein zweiter Lauf überspringt Fotos, die bereits Gesichter haben, und legt keine doppelten Einträge an.
- **AC-9** `photopersons detect` meldet Anzahl geprüfter Fotos, gefundener Gesichter und übersprungener Fotos; Pfade erscheinen nur mit `--verbose`.

## Abgleich mit der Verfassung

- **Layering:** Dekodierung und Inferenz liegen im Adapter, die Nachverarbeitung ist reine Funktion; der Kern bleibt frei von `ort` und `image`. Der Architekturtest prüft das.
- **Austauschbarkeit:** Der Port `FaceDetector` bleibt die Grenze. Modell und Backend kommen aus der Konfiguration; kein Gewicht wird einkompiliert.
- **Lokal und offline:** Die Inferenz läuft lokal, das Modell kommt aus einer Datei. Das Bauen braucht Netz (ADR 0001), der Betrieb nicht.
- **Datenschutz:** Gesichter werden als Bereich und Zahl gespeichert, nicht als Bild. Pfade erscheinen nicht im Standard-Log.
- **Rust 2024:** kein `unsafe` im Projektcode; `ort` ist eine geprüfte Abhängigkeit mit MIT-Lizenz.
- **Performance:** Fotos mit bereits gespeicherten Gesichtern werden übersprungen; die Vorverarbeitung arbeitet auf einem Bild im Speicher, nicht auf dem Bestand am Stück.
