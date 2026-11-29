---
feature: face-recognition
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - sdd.config.yaml
---

# PRD — Neue Gesichter bekannten Personen zuordnen (`face-recognition`)

## Problem

Nach `person-assignment` gibt es benannte Personen mit einer Menge von Gesichtern aus
dem gruppierten Bestand. Aber diese Zuordnung endet am Clustering: Ein Foto, das nach
dem letzten `cluster`-Lauf hinzukommt, bleibt unbenannt. Es gibt keinen Weg, „diese
Person kenne ich schon" zu entscheiden.

Genau diese Entscheidung wurde in `person-assignment` bewusst **nicht** getroffen. Dort
steht: *„Ein Vorschlag auf Grundlage überlappender Gesichter ist eine Erkennung — ohne
Schwellwert, ohne Protokoll. Das gehört zu `face-recognition`, wo Schwellwert und
nachvollziehbare Entscheidung je Zuordnung hingehören."* Dieses Feature löst das ein.

Das ist der Punkt, an dem das Werkzeug seinen eigentlichen Nutzen bekommt — und der
Punkt, an dem ein Fehler am teuersten ist. **Eine falsch zugeordnete Person fällt
niemandem auf: Sie sieht nach einem Ergebnis aus.** Eine unzugeordnete fällt auf, weil
das Gesicht fehlt.

## Ziel

`photopersons recognize` ordnet Gesichter, die noch zu keiner Person gehören, einer
bekannten Person zu — wenn der Abstand innerhalb der Schwelle liegt. Jede Zuordnung
trägt ihre Begründung: den Abstand und das Referenzgesicht, das den Ausschlag gab.
Was nicht zugeordnet wird, wird gezählt, nicht geraten.

**Entscheidung des Betreibers, bereits getroffen:** Schwelle **0,68**, konfigurierbar
unter `[recognition] threshold`. Grundlage ist die Messung vom 2026-11-28: 190 Paare
aus 20 Gesichtern, zweigipflige Verteilung mit einer Lücke zwischen **0,60 und 0,75**.
0,68 liegt in der Mitte der Lücke. 0,60 wäre die untere Kante — die großzügigere, damit
die fehleranfälligere Seite.

## Nutzer

- **Menschen mit wachsendem Fotobestand:** Neue Fotos und neue Personen werden ohne
  Handarbeit den richtigen Namen zugeordnet.
- **Die abgebildete Person:** hat ein Interesse daran, dass ihr Name nicht an fremden
  Fotos landet. Deshalb wird im Zweifel nicht zugeordnet, und jede Entscheidung ist
  hinterher nachlesbar.
- **Wer das Ergebnis prüft:** sieht je Zuordnung den Abstand und das Referenzgesicht
  und kann eine Entscheidung nachvollziehen, statt sie zu glauben.

## Umfang

- Konfiguration `[recognition]`: `threshold` (Vorgabe 0,68) und `ambiguity_margin`
  (Vorgabe 0,02).
- Reine Kernfunktion: ein Vektor und die Referenzen aller Personen ergeben eine
  Entscheidung — zugeordnet (mit Abstand und Referenz), unbekannt oder mehrdeutig.
- Schema-Version 6: Herkunft einer Zugehörigkeit an `person_faces` — `origin`
  (`assigned` oder `recognized`), `distance`, `reference_face_id`.
- `photopersons recognize`: ordnet alle Gesichter ohne Person zu und meldet
  `zugeordnet`, `mehrdeutig`, `unbekannt`, `übersprungen`.
- Ein Lauf ist wiederholbar; bereits zugeordnete Gesichter bleiben unangetastet.
- README und Tech Spec nachgeführt.

## Nicht-Ziele

- **Kein Aufnehmen unbekannter Gesichter in neue Personen.** Das ist `cluster` plus
  `assign-cluster`. `recognize` benennt nur, was es schon kennt — sonst entstünde bei
  jedem Lauf eine neue Person „unbekannt", und der Bestand verwilderte.
- **Kein Nachtrainieren, kein Few-Shot-Update der Gewichte.** Die Referenzen sind die
  vorhandenen Gesichter. Es wird nichts gelernt, und ein Modellwechsel bleibt eine
  Konfigurationsänderung.
- **Keine Schwellwert-Automatik.** Ein Wert, der sich selbst nachjustiert, wäre wieder
  eine Entscheidung ohne Protokoll — derselbe Fehler wie eine stille Zuordnung.
- **Kein Umbau der Personenzuordnung, kein `delete-person`.** Bestehende Zugehörigkeiten
  werden nicht überschrieben.
- **Kein Export, keine Paketierung.**
- **Keine Qualitätszusage ohne beschrifteten Bestand.** Es gibt derzeit keinen Satz
  Fotos mit bekannten Identitäten. Trefferquote und Fehlzuordnungsrate sind deshalb
  **nicht gemessen**; 0,68 ist begründet, nicht belegt. Das steht so im README, damit
  niemand den Wert für ein Messergebnis hält.

## Akzeptanzkriterien

- **AC-1** `[recognition] threshold` ist konfigurierbar mit Vorgabe 0,68; ein Wert
  außerhalb von 0 bis 2 oder ein nicht-endlicher Wert wird mit Feldnamen abgelehnt.
- **AC-2** Ein Gesicht, dessen Abstand zu genau einer Person innerhalb der Schwelle
  liegt, wird dieser Person zugeordnet; die Zugehörigkeit trägt Abstand und
  Referenzgesicht.
- **AC-3** Ein Gesicht, dessen kleinster Abstand die Schwelle überschreitet, bleibt
  ohne Person, wird als unbekannt gezählt, und es entsteht keine Person.
- **AC-4** Liegen zwei Personen innerhalb der Schwelle und unterscheiden sich ihre
  Abstände um weniger als `ambiguity_margin`, wird nicht zugeordnet; das Gesicht wird
  als mehrdeutig gezählt und beide Kennungen stehen im Protokoll.
- **AC-5** Liegt der nächstgelegene Abstand innerhalb der Schwelle, wird zugeordnet —
  auch wenn eine zweite Person innerhalb der Schwelle liegt, aber klar weiter entfernt
  ist (Abstandsdifferenz mindestens `ambiguity_margin`).
- **AC-6** Ein Gesicht, das bereits zu einer Person gehört, wird nicht neu zugeordnet;
  ein zweiter Lauf ändert an bestehenden Zugehörigkeiten nichts.
- **AC-7** Ein Gesicht ohne Embedding für das Modell wird übersprungen und gezählt,
  nicht als unbekannt gemeldet.
- **AC-8** `photopersons recognize` meldet zugeordnet, mehrdeutig, unbekannt und
  übersprungen; zugeordnet, mehrdeutig und unbekannt summieren sich auf die Zahl der
  betrachteten Gesichter.
- **AC-9** `[recognition] references` wählt, welche Gesichter als Referenz dienen:
  `assigned` (Vorgabe, nur ausdrücklich zugeordnete) oder `all` (auch erkannte). In der
  Vorgabe macht eine erkannte Zuordnung sich selbst nicht zur Referenz, damit ein Lauf
  das Ergebnis des vorigen nicht fortschreibt.

## Abgleich mit der Verfassung

- **Layering:** Die Entscheidung ist eine reine Funktion im Kern über Vektoren; Bestand
  und Schreiben liegen im Adapter. Der Kern kennt weder Datenbank noch Modell.
- **Austauschbarkeit:** Schwelle und Spielraum kommen aus der Konfiguration. Referenzen
  werden je Modell gelesen, ein Modellwechsel berührt die Entscheidungslogik nicht.
- **Lokal und offline:** rein rechnerisch, kein Netz, keine Cloud, keine Telemetrie.
- **Datenschutz:** Zuordnungsentscheidungen sind personenbezogen. Sie liegen in der
  lokalen Datenbank; das Protokoll nennt Kennungen und Abstände, keine Bildinhalte und
  keine fremden Namen (Security 3).
- **Rust 2024:** kein `unsafe`, keine neuen Abhängigkeiten.
- **Performance:** Ein Lauf ist linear in „unbenannte Gesichter × Referenzgesichter".
  Bei 100.000 Gesichtern und wenigen hundert Referenzen ist das rechenbar; ein Index
  ist eine eigene Entscheidung mit eigener Messung, wie schon beim Clustering.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- README und Tech Spec nachgeführt
- Pull Request mit `Closes #35`

## Offene Punkte

1. **Der Schwellwert ist begründet, nicht gemessen.** Die Lücke von 0,60 bis 0,75 stammt
   aus 20 Gesichtern und 190 Paaren — eine kleine Stichprobe. Ob 0,68 bei tausenden
   Personen und unterschiedlichem Licht trägt, ist offen. Ein beschrifteter Bestand
   wäre die Messung; er existiert nicht.
2. **Referenzen: entschieden, nicht offen.** Ursprünglich sollte jedes zugeordnete
   Gesicht als Referenz dienen. Im Betriebstest zeigte sich, was das bedeutet: Ein
   Gesicht, das im ersten Lauf unbekannt war, wurde im zweiten zugeordnet — nur weil
   das Ergebnis des ersten Laufs zur Referenz geworden war. Zwei Läufe über denselben
   Bestand ergaben also verschiedene Ergebnisse, und eine falsche Zuordnung hätte
   weitere nachgezogen.

   Deshalb ist die Vorgabe jetzt `references = "assigned"`: Nur was ausdrücklich einer
   Person zugeordnet wurde, zählt. Die Verfassung ist hier eindeutig — Architektur 7
   verlangt sichere Defaults. Wer mehr Reichweite will, setzt `references = "all"` und
   übernimmt damit bewusst, dass eine Zuordnung sich fortsetzt.
3. **Kein `--dry-run`.** Zuordnungen lassen sich derzeit nicht vorab ansehen. Für einen
   ersten Lauf auf einem fremden Bestand wäre das nützlich; es ist nicht Teil dieses
   Features, weil die Ausgabe dafür erst ein Format braucht.
