---
feature: face-embedding
status: implemented
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - tools/**
  - NOTICE
---

# PRD — Gesichts-Embeddings berechnen (`face-embedding`)

## Problem

`face-detection` speichert Gesichtsbereiche als Rechtecke. Für ArcFace reicht das nicht: Das Modell erwartet 112×112-Ausschnitte, die an Augen, Nase und Mundwinkeln **ausgerichtet** sind. Ein unausgerichteter Rechteckschnitt liefert einen Vektor, der plausibel aussieht und nichts bedeutet.

Das ist derselbe Fehlertyp wie bei den Zuversichten aus `detector-accuracy`, nur schwerer zu entdecken: Ein Vektor hat keine offensichtliche Skala. Man merkt es erst, wenn ähnliche Gesichter weit auseinanderliegen und unähnliche nah beieinander — also beim Clustern, wo die Ursache dann drei Features zurückliegt.

RetinaFace liefert die fünf Landmarken bereits mit (`landms`-Tensor). Ohne Embeddings gibt es kein Clustering und keine Zuordnung: Dieser Schritt ist die Voraussetzung für die restlichen Features der Pipeline.

## Ziel

`photopersons embed` berechnet für jedes erkannte Gesicht einen 512-dimensionalen Vektor, ausgerichtet über die fünf Landmarken, und speichert ihn mit der Kennung des erzeugenden Modells. Ein zweiter Lauf überspringt, was bereits berechnet ist.

Gesichter ohne Landmarken werden gezählt und übersprungen — nicht mit einem Ersatzschnitt versehen. Ein Vektor aus einem unausgerichteten Bild wäre schlechter als kein Vektor: Er wäre nicht als falsch erkennbar.

## Nutzer

- **Menschen mit Fotobestand:** bekommen die Grundlage, nach der Gruppierung und Wiedererkennung arbeiten — ohne dass ein Bild das Gerät verlässt.
- **Die folgenden Features:** finden Vektoren, denen sie trauen können, weil die Ausrichtung geprüft und nicht angenommen wurde.
- **Entwickler:** sehen die Ausrichtung als eigene, gegen bekannte Transformationen geprüfte Stufe, nicht als Nebensatz im Modellaufruf.

## Umfang

- Landmarken aus dem `landms`-Tensor dekodieren, ins Bild zurückrechnen und am Gesicht speichern.
- Ähnlichkeitstransformation (Umeyama) von fünf Landmarken auf die ArcFace-Vorlage, bilineare Verzerrung auf 112×112.
- `ArcFaceEmbedder` hinter dem Port `FaceEmbedder`, Modell aus `models.embedding`.
- Normalisierung der Vektoren auf Länge 1; 512 Dimensionen werden geprüft.
- Schema-Version 3: Landmarken am Gesicht, Tabelle `embeddings` je Gesicht und Modell.
- `photopersons embed` mit Zusammenfassung und Wiederaufsetzen.
- Fixture-Modell mit 512-dimensionaler Ausgabe, damit die Kette ohne fremde Gewichte prüfbar ist.

## Nicht-Ziele

- Kein Clustering, keine Zuordnung zu Personen, keine Ähnlichkeitssuche. Das sind die nächsten Features.
- Kein Index über die Vektoren (HNSW, IVF oder ähnlich). Bei 100.000 Gesichtern ist der lineare Vergleich zunächst ausreichend; ein Index ist eine eigene Entscheidung mit eigener Messung.
- Kein Training, keine Modellkonvertierung, kein Herunterladen von Gewichten.
- Keine eigene Landmarkenerkennung; es bleibt bei dem, was der Detektor liefert.
- Keine Ausrichtung über mehr als fünf Punkte und kein 3D-Alignment.
- Keine Qualitätszusage für die Wiedererkennung ohne echte Gewichte.

## Akzeptanzkriterien

- **AC-1** Die fünf Landmarken werden aus dem Modelltensor dekodiert, ins Bild zurückgerechnet und mit dem Gesicht gespeichert. Ein Gesicht ohne Landmarken hat keine statt falscher Koordinaten.
- **AC-2** Die Ähnlichkeitstransformation bildet fünf Punkte exakt auf die ArcFace-Vorlage ab, wenn sie aus einer bekannten Transformation stammen (Verschiebung, Skalierung, Drehung); die Rückprojektion liegt innerhalb eines Pixels.
- **AC-3** Der Zuschnitt ist 112×112, farbkorrekt und an der Vorlage ausgerichtet; ein bekanntes Testbild ergibt an definierten Stellen die erwarteten Werte.
- **AC-4** Der Vektor hat 512 Dimensionen und Länge 1; ein Vektor falscher Länge oder mit nicht-endlichen Werten wird abgelehnt.
- **AC-5** Ein ONNX-Modell für Embeddings wird aus `models.embedding` geladen und ausgeführt; fehlt die Datei, nennt der Fehler den Pfad.
- **AC-6** Vektoren werden je Gesicht und Modell gespeichert; ein zweiter Lauf überspringt berechnete Gesichter und erzeugt keine Duplikate.
- **AC-7** Gesichter ohne Landmarken werden gezählt und übersprungen, ohne den Lauf abzubrechen.
- **AC-8** `photopersons embed` meldet Anzahl berechneter Gesichter, übersprungener Gesichter und Gesichter ohne Landmarken.

## Abgleich mit der Verfassung

- **Layering:** Ausrichtung und Inferenz liegen im Vision-Adapter, der Bestand im SQLite-Adapter; der Kern bleibt frei von `ort` und Bildbibliotheken.
- **Austauschbarkeit:** Port `FaceEmbedder` bleibt die Grenze. Modell, Vorlage und Größe kommen aus der Konfiguration.
- **Lokal und offline:** Inferenz läuft lokal, das Modell kommt aus einer Datei.
- **Datenschutz:** Gespeichert wird der Vektor, kein Bildausschnitt. Vektoren sind biometrisch und bleiben in der lokalen Datenbank.
- **Rust 2024:** kein `unsafe`.
- **Performance:** Berechnete Gesichter werden übersprungen; die Verzerrung arbeitet auf einem 112×112-Ausschnitt, nicht auf dem Originalbild.
