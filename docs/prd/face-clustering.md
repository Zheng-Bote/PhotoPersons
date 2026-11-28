---
feature: face-clustering
status: implemented
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - sdd.config.yaml
---

# PRD — Gesichter gruppieren (`face-clustering`)

## Problem

Nach `face-embedding` liegen für jedes Gesicht 512-dimensionale, auf Länge eins skalierte Vektoren im Bestand. Aber niemand weiß, welche Vektoren zusammengehören: Der Bestand ist eine flache Liste. Ohne Gruppierung gibt es keine Person, keine Zuordnung und keinen Nutzen.

Das ist der erste Schritt, an dem die Qualität der bisherigen Kette sichtbar wird — und der erste, bei dem ein Fehler in der Vorverarbeitung als „Clustering funktioniert nicht“ erscheint, obwohl die Ursache drei Features zurückliegt. Deshalb werden die Verfahren gegen synthetische Daten mit **bekannter** Gruppierung geprüft, nicht nur gegen „sieht plausibel aus“.

## Ziel

`photopersons cluster` gruppiert die Vektoren eines Embedding-Modells nach Ähnlichkeit, speichert die Gruppen und meldet ihre Anzahl und Größe. Verfahren und Parameter kommen aus der Konfiguration; `hdbscan` und `dbscan` sind umgesetzt.

Rauschen bleibt Rauschen: Ein Gesicht, das zu keiner Gruppe passt, wird nicht in die nächstbeste gedrückt. Eine falsch zugeordnete Person ist schlimmer als eine unzugeordnete — sie fällt niemandem auf.

## Nutzer

- **Menschen mit Fotobestand:** bekommen zum ersten Mal eine Aussage darüber, wie viele verschiedene Personen in ihren Fotos stecken.
- **Die folgenden Features:** bekommen Gruppen mit stabiler Kennung, die benannt und zur Wiedererkennung benutzt werden können.
- **Entwickler:** sehen die Verfahren als geprüfte Funktionen mit benannten Grenzen, nicht als Bibliotheksaufruf mit unbekanntem Innenleben.

## Umfang

- Kosinusabstand zwischen normalisierten Vektoren (`1 − Skalarprodukt`), Distanz auf Abruf statt Matrix.
- DBSCAN mit festem Radius.
- HDBSCAN: Kernabstände, gegenseitige Erreichbarkeit, Minimalbaum, Einzelverknüpfungs-Hierarchie, Auswahl nach Stabilität.
- Schema-Version 4: Tabellen `clusters` und `cluster_members`.
- `photopersons cluster` mit Zusammenfassung: Gesichter, Gruppen, größte Gruppe, Rauschen.
- Konfiguration: `min_points`, `min_cluster_size`; `method` und `threshold` gibt es bereits.
- Ein Lauf ersetzt die Gruppierung eines Modells vollständig.

## Nicht-Ziele

- **Keine Benennung von Personen.** Das ist `person-assignment`; eine Gruppe bleibt hier eine Zahl.
- **Kein agglomeratives Clustering.** Es ist in `data/prompt.md` als optional genannt und nicht umgesetzt; der Konfigurationswert wird deshalb abgelehnt statt still umgangen.
- **Kein Index über die Vektoren** (LSH, HNSW). Der quadratische Vergleich ist bei 100.000 Gesichtern rechenbar (rund 10¹⁰ Abstandsberechnungen); ein Index ist eine eigene Entscheidung mit eigener Messung.
- **Keine inkrementelle Fortschreibung.** Ein Lauf clustert den ganzen Bestand neu; eine neue Gruppe kann eine bestehende aufteilen.
- **Keine automatische Wahl von Verfahren oder Parametern.** Eine Heuristik, die stillschweigend rät, wäre derselbe Fehler wie bei den Zuversichten.
- **Keine Qualitätszusage für echte Fotos** ohne echte ArcFace-Gewichte.

## Akzeptanzkriterien

- **AC-1** Der Kosinusabstand zwischen normalisierten Vektoren ist `1 − Skalarprodukt`: identische Vektoren 0, rechtwinklige 1, entgegengesetzte 2; er ist symmetrisch und liegt im Bereich 0 bis 2.
- **AC-2** DBSCAN findet bei klar getrennten Gruppen genau diese Gruppen und markiert Ausreißer als Rauschen; die Kernbedingung zählt den Punkt selbst mit.
- **AC-3** DBSCAN verkettet Punkte über dichte Nachbarschaften: Ein Randpunkt an zwei Kernen gehört zur Gruppe des zuerst erreichten Kerns.
- **AC-4** HDBSCAN findet Gruppen unterschiedlicher Dichte mit **einer** Einstellung; DBSCAN braucht je Dichte einen passenden Radius und verliert mit dem Radius der engen Gruppe Punkte der weiten.
- **AC-5** HDBSCAN liefert für klar getrennte Gruppen genau diese; ein isolierter Punkt bleibt Rauschen, lauter gleiche Vektoren ergeben eine Gruppe, weniger Punkte als die Mindestgröße ergeben keine.
- **AC-6** Die Konfiguration bestimmt Verfahren, Schwellwert und Mindestgrößen; ein unbekanntes Verfahren oder ein Wert außerhalb des Bereichs wird mit Feldnamen abgelehnt.
- **AC-7** Der Lauf speichert Gruppen mit den Kennungen ihrer Gesichter; ein zweiter Lauf ersetzt sie, statt Duplikate anzulegen.
- **AC-8** `photopersons cluster` meldet Anzahl Gesichter, Gruppen, größte Gruppe und Rauschgesichter; Pfade erscheinen nicht im Standard-Log.

## Abgleich mit der Verfassung

- **Layering:** Die Verfahren sind reine Funktionen im Kern, der Bestand liegt im Adapter. Kein Dateisystem, keine Inferenz.
- **Austauschbarkeit:** Verfahren, Schwellwert und Mindestgrößen kommen aus der Konfiguration; kein Verfahren ist im Code festgelegt.
- **Lokal und offline:** rein rechnerisch, kein Modell, kein Netz.
- **Datenschutz:** nur Vektoren und Kennungen, keine Bilder, keine Pfade im Standard-Log.
- **Rust 2024:** kein `unsafe`, keine neuen Abhängigkeiten.
- **Performance:** Distanz auf Abruf statt Matrix — der Speicherbedarf bleibt linear zur Zahl der Gesichter, die Laufzeit quadratisch.
