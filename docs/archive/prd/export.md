---
feature: export
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - sdd.config.yaml
---

# PRD — Bestand als JSON ausgeben (`export`)

## Problem

Nach `face-recognition` steht der vollständige Bestand im Werkzeug: Fotos, Gesichter,
Gruppen, benannte Personen und erkannte Zuordnungen. Aber alles davon liegt in einer
lokalen SQLite-Datei. Wer den Bestand woanders braucht — in einer anderen Anwendung, für
einen Bericht, zur Prüfung durch einen Menschen — hat keinen Weg dorthin. Er müsste die
Datenbank aufmachen, was weder dokumentiert noch zugesagt ist.

Das ist die letzte Lücke zwischen „das Werkzeug rechnet" und „der Nutzer hat etwas in
der Hand". Die Roadmap hat den Export bewusst hinter Erkennung und Zuordnung gelegt:
Sonst hätte er zweimal angefasst werden müssen.

## Ziel

`photopersons export <ziel>` schreibt den Bestand als JSON an den genannten Pfad: je
Person Kennung, Name, Anzahl Gesichter und die Fotos mit ihren Dateipfaden.

**Die Ausgabe ist deterministisch.** Derselbe Bestand ergibt bytegleich dieselbe Datei —
keine Zeitstempel, definierte Sortierung. Ein Export, der sich bei jedem Lauf
unterscheidet, lässt sich nicht versionieren und nicht vergleichen; damit wäre er für
den häufigsten Zweck unbrauchbar.

## Nutzer

- **Menschen mit Fotobestand:** bekommen eine Datei, die sie lesen, sichern und
  weitergeben können, ohne die Datenbank zu kennen.
- **Andere Programme:** bekommen eine feste, versionierte Struktur statt eines
  SQLite-Schemas, das sich mit jedem Feature ändert.
- **Wer den Bestand prüfen will:** sieht auf einen Blick, welche Person wie viele
  Gesichter und Fotos hat — und kann eine falsche Zuordnung erkennen.

## Umfang

- `photopersons export <ziel>`: schreibt JSON an den ausdrücklich genannten Pfad.
- Dokument mit `version: 1`, Personen, Fotos je Person, allen Fundstellen je Foto.
- Definierte Reihenfolge: Personen nach Kennung, Fotos nach Kennung, Pfade alphabetisch.
- Ein Lauf ersetzt eine vorhandene Zieldatei vollständig.
- Kein Zeitstempel im Dokument; Herkunft steht über `version`.
- README und Tech Spec nachgeführt.

## Nicht-Ziele

- **Keine weiteren Formate.** Die Roadmap nennt „und weitere Formate"; umgesetzt wird
  JSON. Ein zweites Format vor dem ersten Nutzen wäre eine Formatentscheidung ohne
  Rückmeldung. CSV wäre die nächste Ergänzung, wenn jemand sie braucht.
- **Kein Export der Vektoren.** Embeddings sind biometrische Daten ohne Nutzen
  außerhalb des Werkzeugs; sie hinauszuschreiben wäre eine Datenweitergabe ohne Zweck.
- Kein Export von Bildbereichen, EXIF-Daten oder internen Kennungen des Detektors.
- **Kein Standardziel und kein Schreiben ohne Ziel.** Ohne Pfad wird nichts geschrieben;
  es gibt keine Vorgabe, die versehentlich eine Datei anlegt.
- Keine Filter (`--person`, `--since`). Ein Filter ist eine eigene
  Auswahlentscheidung — und eine, die den Export schnell mehrdeutig macht („alle
  Personen" gegen „nur die mit Fotos").
- Kein Export nach stdout. Wer die Daten in einer Pipe braucht, liest die Datei.

## Akzeptanzkriterien

- **AC-1** `photopersons export <ziel>` schreibt die Datei an den genannten Pfad; ein
  nicht vorhandenes Elternverzeichnis wird mit dem Pfad im Text abgelehnt und nicht
  angelegt.
- **AC-2** Je Person enthält die Ausgabe Kennung, Name, Anzahl Gesichter und ihre Fotos;
  ein Foto mit zwei Fundstellen erscheint mit beiden Pfaden.
- **AC-3** Die Ausgabe ist deterministisch: Derselbe Bestand ergibt bytegleiche Dateien,
  ohne Zeitstempel, mit Personen nach Kennung, Fotos nach Kennung und Pfaden
  alphabetisch.
- **AC-4** Personen ohne Fotos erscheinen mit leerer Fotos-Liste, statt weggelassen zu
  werden — der Bestand wird gezeigt, nicht gefiltert.
- **AC-5** Das Dokument trägt `version` als oberstes Feld mit dem Wert 1.
- **AC-6** Die Ausgabe enthält keine Vektoren, keine Bildbereiche und keine EXIF-Daten.
- **AC-7** Ein zweiter Export auf dieselbe Datei ersetzt sie vollständig; es entstehen
  keine Reste eines vorigen Laufs.

## Abgleich mit der Verfassung

- **Layering:** Das Dokument wird im Kern als reine Datenstruktur gebaut; der Bestand
  wird über einen Port gelesen; das Schreiben liegt in der Kommandozeile als Ausgabe.
- **Austauschbarkeit:** Der Export liest Personen und Fotos über Ports, nicht über SQL
  im Kern.
- **Lokal und offline:** kein Netz, keine Cloud, kein Teilen.
- **Datenschutz:** Dateipfade und Namen sind personenbezogen. Geschrieben wird
  ausschließlich an das ausdrücklich genannte Ziel (Security 5); keine Vektoren, keine
  Bildinhalte, keine EXIF-Daten.
- **Rust 2024:** kein `unsafe`. Neue Abhängigkeit `serde_json` (MIT/Apache-2.0), geprüft
  durch den bestehenden Lizenztest.
- **Performance:** Ein Lauf liest den Bestand einmal; bei 100.000 Fotos ist die Ausgabe
  groß, aber linear. Kein Einfluss auf die Pipeline.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- README und Tech Spec nachgeführt
- Pull Request mit `Closes #38`

## Offene Punkte

1. **Kein Zeitstempel — bewusst.** Ein Zeitstempel würde die Determinismus-Zusage
   brechen. Wenn jemand „wann wurde das erzeugt" braucht, gehört das in eine
   Kopfdatei des Aufrufers, nicht ins Dokument.
2. **Pfade können veralten.** Ein gescannter Pfad bleibt stehen, auch wenn die Datei
   inzwischen verschoben wurde. Der Export zeigt den Bestand, wie er erfasst wurde, und
   prüft nicht, ob die Dateien noch existieren. Ein `--verify` wäre eine eigene
   Messung.
3. **Große Bestände.** Ein Bestand mit 100.000 Fotos ergibt eine Datei im
   zweistelligen Megabyte-Bereich, vollständig im Speicher gebaut. Für diesen Rahmen
   unkritisch; ab einer Million Fotos wäre Streaming nötig.
