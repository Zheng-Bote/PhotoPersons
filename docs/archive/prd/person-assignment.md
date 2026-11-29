---
feature: person-assignment
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - sdd.config.yaml
---

# PRD — Cluster zu Personen machen (`person-assignment`)

## Problem

Nach `face-clustering` liegt der Bestand als nummerierte Gruppen vor: `clusters` mit
`id`, `model`, `method`, `created_at`. Die Zahlen sagen niemandem etwas. Es gibt keine
Person, keinen Namen — und damit keinen Bestand, gegen den später eine Wiedererkennung
laufen könnte.

Der eigentliche Kern ist nicht das Umbenennen, sondern die **Dauerhaftigkeit**.
`replace_clusters` löscht bei jedem `cluster`-Lauf alle Gruppen eines Modells und legt
sie neu an (`DELETE` + `INSERT`, siehe `crates/adapter-sqlite/src/lib.rs`).
Cluster-Kennungen sind damit Momentaufnahmen. SQLite vergibt `rowid` nach dem Löschen
erneut, also ist eine alte Kennung nach einem Lauf nicht „unbekannt", sondern zeigt auf
eine **andere** Gruppe. Ein Name, der an einer Cluster-Kennung hängt, wandert damit
stillschweigend zu fremden Gesichtern.

Genau das ist der Fehler, den dieses Projekt an anderer Stelle schon einmal als
ausgeschlossen erklärt hat: Eine falsch zugeordnete Person fällt niemandem auf, eine
unzugeordnete schon.

## Ziel

Cluster bekommen Namen und werden zu Personen. Eine Person besitzt ihre Gesichter und
überlebt einen erneuten Clustering-Lauf, ohne dass ein Name an die falsche Gruppe gerät.

- `photopersons assign-cluster <id> <name>` benennt eine Gruppe.
- `photopersons persons` zeigt Personen mit Anzahl Gruppen, Gesichtern und Fotos.
- Umbenennen und Zusammenführen sind möglich.
- Ein `cluster`-Lauf verliert keinen Namen und meldet ausdrücklich, welche Personen
  ihre Gruppen eingebüßt haben.

## Nutzer

- **Menschen mit Fotobestand:** geben den Gruppen Namen und sehen zum ersten Mal
  „diese 214 Fotos zeigen Anna" statt „Gruppe 7".
- **Das folgende Feature `face-recognition`:** bekommt benannte Personen mit einer
  stabilen Kennung und einer belastbaren Gesichtsmenge als Referenz.
- **Die Person selbst, deren Gesicht im Bestand liegt:** hat ein Interesse daran, dass
  ihr Name nicht an fremden Fotos landet. Das ist der Grund, warum hier nichts
  automatisch geraten wird.

## Umfang

- Schema-Version 5: `persons` und `person_faces` als dauerhafte Wahrheit, die
  Zuordnung Gruppe → Person als flüchtiger Verweis.
- `assign-cluster <id> <name>`: benennt eine Gruppe; ein bereits vergebener Name hängt
  die Gruppe an die bestehende Person.
- `persons`: Personen mit Gruppen, Gesichtern und Fotos, absteigend nach Gesichtern.
- `rename-person <id> <name>`.
- `merge-persons <ziel> <quelle>`.
- `cluster` meldet Personen, deren Gesichter in keiner aktuellen Gruppe des Modells
  mehr vorkommen.
- Migration von Schema 4 ohne Datenverlust.
- README und Tech Spec nachgeführt.

## Nicht-Ziele

- **Keine automatische Wiederzuordnung** von Namen zu neuen Gruppen. Ein Vorschlag auf
  Grundlage überlappender Gesichter ist eine Erkennung — ohne Schwellwert, ohne
  Protokoll. Das gehört zu `face-recognition`, wo Schwellwert und nachvollziehbare
  Entscheidung je Zuordnung hingehören.
- **Keine Erkennung neuer Fotos** gegen benannte Personen (`face-recognition`).
- **Kein Export** (`export`).
- **Keine Änderung an den Clustering-Verfahren.** Gruppen fortzuschreiben statt sie zu
  ersetzen löst das Problem an der Wurzel, ist aber eine Änderung an `clustering` mit
  eigener Messung — nicht Teil dieses Features.
- **Keine Personen aus EXIF, Dateinamen oder Verzeichnisnamen.** Ein Ordnername ist
  kein Nachweis, dass die Person auf dem Foto ist.
- **Kein Löschen von Personen samt Gesichtern.** Ein `delete-person` wäre eine eigene
  Entscheidung über den Bestand; hier bleibt es beim Zusammenführen.
- **Keine Gesichtserkennung im Sinne von Identifikation.** Das Werkzeug benennt
  Gruppen, es behauptet nichts über die abgebildete Person.

## Akzeptanzkriterien

- **AC-1** Schema-Version 5 legt `persons` und `person_faces` an; ein Bestand mit
  Schema 4 wird migriert und behält alle Fotos, Gesichter, Embeddings und Gruppen.
- **AC-2** `assign-cluster <id> <name>` benennt die Gruppe und übernimmt ihre Gesichter
  in die Person; eine unbekannte Gruppenkennung wird mit der Kennung im Text abgelehnt,
  ein leerer oder nur aus Leerraum bestehender Name ebenfalls.
- **AC-3** Namen sind eindeutig: Ein bereits vergebener Name hängt die Gruppe an die
  bestehende Person, statt eine zweite mit demselben Namen anzulegen.
- **AC-4** `rename-person <id> <name>` ändert den Namen; ein Name, der einer anderen
  Person gehört, wird mit beiden Kennungen abgelehnt, und der alte Name bleibt gültig.
- **AC-5** `merge-persons <ziel> <quelle>` übernimmt alle Gesichter der Quelle in das
  Ziel und entfernt die Quelle; ein Gesicht, das beide führen, bleibt genau einmal
  vorhanden. Die Quelle ist danach unbekannt.
- **AC-6** `persons` meldet je Person Kennung, Name, Anzahl Gesichter und Anzahl Fotos,
  absteigend nach Gesichtern.
- **AC-7** Ein `cluster`-Lauf löscht weder Person noch Namen und meldet ausdrücklich
  jede Person, deren Gesichter in keiner Gruppe des Modells mehr vorkommen — mit
  Kennung und Name.
- **AC-8** Nach einem erneuten `cluster`-Lauf führt `assign-cluster` mit einer Kennung,
  die inzwischen eine andere Gruppe bezeichnet, zu **keiner** Umbenennung der alten
  Person: Die Zuordnung wird ausschließlich über die aktuelle Gruppenkennung
  hergestellt, und eine Person behält ihren Namen, auch wenn alle ihre Gruppen
  verschwunden sind.

## Abgleich mit der Verfassung

- **Layering:** Person und Namensregeln liegen im Kern, die Persistenz im Adapter. Der
  Kern kennt weder Datenbank noch Dateisystem.
- **Austauschbarkeit:** Namen hängen an Personen, nicht an einem Verfahren. Ein Wechsel
  von HDBSCAN zu DBSCAN berührt keine Person.
- **Lokal und offline:** keine Namensdienste, kein Netz, keine Telemetrie.
- **Datenschutz:** Personennamen sind personenbezogene Daten. Sie liegen ausschließlich
  in der lokalen SQLite-Datenbank und erscheinen nicht in Logs (Security 3). Das gilt
  auch für Fehlermeldungen: eine Kennung wird genannt, ein fremder Name nicht.
- **Rust 2024:** kein `unsafe`, keine neuen Abhängigkeiten erwartet.
- **Performance:** Zuordnung und Auflistung sind indizierte Abfragen über
  Fremdschlüssel; das Clustering selbst bleibt unverändert, der Durchsatz für Bestände
  über 100.000 Fotos wird nicht berührt.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- README und Tech Spec nachgeführt
- Pull Request mit `Closes #32`

## Offene Punkte

1. **Weg 1 ist gewählt, Weg 2 und 3 sind es nicht.** Der PRD folgt der Empfehlung aus
   Issue #32: Der Name gehört der Person, die Person behält ihre Gesichter, und nach
   dem Clustern wird nichts automatisch neu zugeordnet. Soll stattdessen über
   Gesichtsüberlappung neu zugeordnet werden (Weg 2) oder das Clustering Gruppen
   fortschreiben (Weg 3), ändert sich der Zuschnitt vor dem ersten Code.
2. **Ein Gesicht in zwei Personen.** Das Modell erlaubt es nicht
   (`person_faces` ist je Gesicht eindeutig); beim Zusammenführen wird der Konflikt
   aufgelöst, beim Benennen nicht erzeugt. Ob eine Person ein Gesicht an eine andere
   abgeben können soll, ist nicht entschieden und hier bewusst nicht umgesetzt.
3. **Personen ohne Namen.** Eine Person entsteht durch `assign-cluster` und hat damit
   immer einen Namen. Ob es unbenannte Personen geben soll (etwa als Vorstufe), ist
   offen; der PRD sieht sie nicht vor.
