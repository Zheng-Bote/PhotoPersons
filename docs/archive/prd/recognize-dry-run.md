---
feature: recognize-dry-run
status: archived
archive-after:
touches:
  - crates/application/**
  - crates/cli/**
  - README.md
  - docs/prd/**
  - docs/design/**
  - docs/notes/**
release: 0.1.4
---

# PRD — Probelauf für recognize (`recognize-dry-run`)

## Problem

`photopersons recognize` schreibt, sobald es läuft. Wer das Werkzeug zum ersten Mal auf
einen fremden Bestand richtet, kann vorher nicht sehen, was geschehen würde: wie viele
Gesichter zugeordnet, wie viele mehrdeutig und wie viele unbekannt bleiben. Die einzigen
Wege heute sind „laufen lassen und hoffen" oder eine Kopie der Datenbank ziehen.

Das ist der letzte offene Punkt aus der Notiz vom 2026-11-29, seit drei Notizen
unverändert. Er wiegt mehr als er klingt: Eine falsche Zuordnung zieht weitere nach sich —
so steht es in der README —, und rückgängig machen lässt sie sich nur von Hand.

## Ziel

`photopersons recognize --dry-run` rechnet den Lauf vollständig durch, zeigt dieselben
Zahlen wie ein echter Lauf und schreibt nichts. Ein anschließender echter Lauf findet
denselben Ausgangszustand vor.

## Nutzer

Wer das Werkzeug zum ersten Mal auf einen eigenen Bestand richtet und wissen will, ob die
Schwelle passt, bevor er sie auf sein Archiv loslässt. Und wer sie nachjustiert: Ein
Probelauf mit 0,68 und einer mit 0,75 lassen sich vergleichen, ohne den Bestand zweimal
zu verändern.

## Umfang

- `RecognizeService`: ein Probelauf-Modus, der die Entscheidungen trifft, aber
  `record_recognition` nicht aufruft.
- `RecognizeSummary`: ein Feld, das den Probelauf kennzeichnet — eine Zusammenfassung soll
  sich nicht mit einer echten verwechseln lassen.
- CLI: `--dry-run` am Befehl `recognize`; die Ausgabe sagt es.
- README beim `recognize`-Abschnitt.

## Nicht-Ziele

- **Kein Probelauf für andere Befehle.** `cluster` ersetzt seine Gruppen bei jedem Lauf
  ohnehin, `export` schreibt nur seine Zieldatei — dort ist die Frage eine andere.
- **Keine Vorschau, welcher Person ein Gesicht zugeordnet würde, mit Namen.** Das wäre
  ein Bericht, kein Probelauf, und brächte Personennamen auf die Standardausgabe
  (Verfassung, Security 3).
- Keine Änderung an Schwellen, Rückfallregel oder Erkennungslogik.
- Gesichter ohne Embedding bleiben übersprungen — auch im Probelauf wird nichts
  nachberechnet.

## Akzeptanzkriterien

- **AC-1** Ein Probelauf zählt dieselben Entscheidungen wie ein echter Lauf über denselben
  Bestand und schreibt keine Zuordnung.
- **AC-2** Die Zusammenfassung kennzeichnet den Probelauf, auch wenn nichts zuzuordnen
  war.
- **AC-3** Nach einem Probelauf findet ein echter Lauf dieselben offenen Gesichter vor und
  ordnet sie zu.

## Abgleich mit der Verfassung

- **Security 3** (Logs ohne Personennamen): Der Probelauf gibt Zahlen aus, keine Namen.
- **Security 5** (Schreiben nur in genannte Ziele): Der Probelauf schreibt nichts.
- **Layering, Austauschbarkeit, Offline-Zusage, Rust 2024, Performance:** unberührt.
  Geändert wird eine Verzweigung vor dem einen Schreibaufruf.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- README nachgeführt, Pull Request mit `Closes #67`
