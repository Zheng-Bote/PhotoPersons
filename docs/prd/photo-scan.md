---
feature: photo-scan
status: implemented
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - sdd.config.yaml
  - README.md
---

# PRD — Fotobestand scannen (`photo-scan`)

## Problem

Das Grundgerüst steht, aber es gibt keinen Bestand: keine Tabelle, keinen Weg, Fotos zu erfassen, keine Duplikaterkennung. Jedes folgende Feature — Detektion, Embedding, Clustering — braucht Fotos mit stabiler Kennung als Eingabe.

Ohne diesen Schritt lässt sich auch die Durchsatzzusage der Verfassung (Strikte Regel 8, über 100.000 Fotos) nicht messen, weil es nichts zu messen gibt.

Wer heute einen Fotobestand mit Wiederholungen, Umbenennungen und mehreren Sicherungskopien hat, weiß nicht, welche Bilder er überhaupt besitzt. Dieselbe Datei liegt unter drei Pfaden, und jedes spätere Clustering würde sie dreimal zählen.

## Ziel

`photopersons scan <pfad>` erfasst alle Bilder der Pflichtformate rekursiv, legt sie mit Pfad, Größe und SHA-256 in SQLite ab, erkennt inhaltliche Duplikate und lässt sich nach einem Abbruch fortsetzen. Ein zweiter Lauf über denselben Bestand berührt unveränderte Dateien nicht.

Nach dem Lauf steht eine Zahl, die man glauben kann: wie viele unterschiedliche Bilder im Bestand liegen, unabhängig davon, wie oft sie kopiert wurden.

## Nutzer

- **Menschen mit großem, gewachsenem Fotobestand:** wollen wissen, was sie haben, und Wiederholungen erkennen, bevor sie clustern.
- **Die folgenden Features:** bekommen Fotos mit stabiler Kennung und inhaltlicher Identität statt bloßer Pfade.
- **Betrieb und Entwicklung:** bekommen eine messbare Grundlage für die Durchsatzzusage und einen Benchmark, der Regressionen zeigt.

## Umfang

- `photopersons scan <pfad>...` — rekursiver Lauf über einen oder mehrere Pfade; Pflichtformate JPG, JPEG, PNG, WEBP, HEIF, HEIC, Endung unabhängig von Groß-/Kleinschreibung.
- SHA-256 je Datei; Duplikaterkennung über die Prüfsumme, nicht über den Pfad.
- SQLite-Adapter mit versioniertem Schema und Migration; er ersetzt den flüchtigen Adapter aus `workspace-scaffold`.
- Inkrementeller Lauf: unveränderte Dateien (Pfad, Größe, Änderungszeit) werden übersprungen.
- Wiederaufsetzbar: ein Abbruch hinterlässt einen konsistenten Bestand; der nächste Lauf ergänzt nur, was fehlt.
- Paralleles Hashen der Dateien, serielle Schreibvorgänge auf einer Verbindung.
- Zusammenfassung am Ende: neu, geändert, unverändert, Duplikate, Dauer.
- Fortschritt und Fehler ohne Pfade im Standard-Log.

## Nicht-Ziele

- Keine Bilddekodierung, keine Gesichtserkennung. Der Scan liest Bytes, keine Pixel; das Dekodieren gehört zu `face-detection`.
- Kein Lesen von EXIF, auch nicht bei eingeschaltetem `enable_exif`. Metadaten kommen mit `face-detection` oder einem eigenen Feature.
- Keine Perceptual-Hashes. Optional laut `data/prompt.md`, aber ein anderes Verfahren mit anderen Kosten; eigener Schritt.
- Keine Dateien löschen, verschieben oder verändern. Der Scan ist auf den Quellen rein lesend.
- Keine Nebenläufigkeit mehrerer Prozesse auf derselben Datenbank. Ein Schreiber, dokumentiert; Sperrverhalten wird nicht ausgebaut.
- Keine Reparatur verwaister Einträge, wenn Dateien zwischen zwei Läufen verschwinden. Der Bestand beschreibt, was beim Scan da war; Aufräumen ist ein eigener Schritt.
- Keine Fortschrittsanzeige mit Bildschirmsteuerung (Balken, Cursor). Zeilen im Log genügen.

## Akzeptanzkriterien

- **AC-1** `photopersons scan <pfad>` erfasst rekursiv alle Dateien der Pflichtformate und ignoriert andere Dateien; die Endung wird ohne Rücksicht auf Groß-/Kleinschreibung erkannt.
- **AC-2** Jedes erfasste Foto wird mit Pfad, Dateigröße und SHA-256 gespeichert; dieselbe Datei zweimal zu scannen erzeugt keinen zweiten Eintrag.
- **AC-3** Zwei Dateien mit identischem Inhalt an verschiedenen Pfaden ergeben genau einen Fotoeintrag und werden als Duplikat gezählt.
- **AC-4** Ein zweiter Lauf überspringt unveränderte Dateien; die Zusammenfassung nennt Anzahl neu, geändert, unverändert und Duplikate. Eine nach dem ersten Lauf geänderte Datei wird als geändert erkannt.
- **AC-5** Ein abgebrochener Lauf hinterlässt einen konsistenten Bestand; ein erneuter Lauf ergänzt die fehlenden Dateien ohne Duplikate.
- **AC-6** Der Bestand liegt in SQLite und übersteht einen Neustart des Prozesses; das Schema wird per Migration angelegt und trägt eine Versionsnummer.
- **AC-7** Das Standard-Log nennt Zahlen, keine Pfade; mit erhöhter Ausführlichkeit erscheinen Pfade.
- **AC-8** Ein Scan über einen künstlich erzeugten Bestand von mindestens 5.000 Dateien läuft als Benchmark und hält die Laufzeit in einem dokumentierten Rahmen.

## Abgleich mit der Verfassung

- **Layering:** Scan-Logik in der Anwendungsschicht, SQLite ausschließlich im Adapter; der Kern bleibt frei von `rusqlite` (`arch.rs` prüft das weiterhin).
- **Austauschbarkeit:** Der Port bleibt `PhotoRepository`; gewechselt wird der Adapter, nicht der Kern.
- **Lokal und offline:** keine Netzwerkabhängigkeit; alle Abhängigkeiten arbeiten auf dem lokalen Dateisystem.
- **Datenschutz:** SHA-256 ist kein Personendatum. Pfade erscheinen nicht im Standard-Log, EXIF wird nicht gelesen, Quellen bleiben unverändert.
- **Rust 2024:** kein `unsafe`, Abhängigkeiten geprüft und lizenziert.
- **Performance:** inkrementell, wiederaufsetzbar, parallel gehasht; der Benchmark belegt den Durchsatz, statt ihn zu behaupten.
