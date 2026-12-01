---
feature: bench
status: archived
archive-after:
touches:
  - crates/bench/**
  - Cargo.toml
  - Cargo.lock
  - Makefile
  - README.md
  - docs/prd/**
  - docs/design/**
  - docs/notes/**
release: 0.1.4
---

# PRD — Benchmark-Gerüst für die Pipeline (`bench`)

## Problem

Die Verfassung verlangt in *Strikte Regeln 5*, dass Benchmark-Tests Pflicht sind, und in
*Regel 8*, dass eine Änderung den Durchsatz für Bestände über 100.000 Fotos nicht
verschlechtert — „Vergleich gegen die Benchmarks". Im Repository gibt es kein einziges
Benchmark: kein `benches/`, kein Cargo-Target, keinen Vergleichsstand. Regel 8 nennt einen
Maßstab, den es nicht gibt.

Die einzige Messung liegt als Prosa in `docs/notes/measurement-2026-11-28.md` und ist nicht
wiederholbar. Wer sie bestätigen oder widerlegen will, schreibt ein Wegwerf-Crate. Genau das
ist am 2026-12-01 geschehen, um die Transportkosten der Plugin-ABI abzuschätzen — ein
zweites Mal soll das niemand tun müssen.

Der Mangel wiegt jetzt, weil drei Plugin-Kategorien (Detektor, Embedding, Metadaten) vor der
Tür stehen. Jede von ihnen wird mit der Frage begründet, ob sie den Durchsatz trägt. Ohne
feste Zahl ist diese Frage nicht zu beantworten, und jede Antwort bliebe eine Behauptung.

## Ziel

`make bench` führt die Pipeline über einen festen Eingabesatz aus und nennt je Stufe eine
Zahl: Anzahl der Einheiten, Dauer, Dauer je Einheit. Fehlen Modelle, wird die betroffene
Stufe mit genanntem Grund übersprungen statt zu scheitern. Der Lauf ändert nichts und
liefert bei gleicher Eingabe auf derselben Maschine vergleichbare Zahlen.

## Nutzer

- **Wer eine Änderung an der Pipeline macht** und wissen will, ob sie den Durchsatz
  verschlechtert — der Fall, den Regel 8 beschreibt.
- **Wer eine Plugin-Kategorie entwirft** und abschätzen muss, ob ein Gast die Arbeit in
  vertretbarer Zeit tut.
- **Wer die Messnotiz von 2026-11-28 liest** und sie nachrechnen statt glauben will.

## Umfang

- Neues Crate `crates/bench`, Paket `photopersons-bench`, ein Binary desselben Namens.
- Fünf Stufen in fester Reihenfolge: `scan`, `decode`, `detect`, `embed`, `cluster`.
- Fester Eingabesatz: `Examples/`, sortiert gelesen. Der Korpus ist über `--corpus`
  austauschbar, damit ein größerer Bestand gemessen werden kann, ohne das Crate zu ändern.
- Modelle optional: fehlen sie, werden `detect` und `embed` übersprungen und der Grund
  genannt. `scan`, `decode` und `cluster` laufen weiter.
- `cluster` läuft ohne Modell und ohne Bestand auf festen synthetischen Vektoren — die
  erzeugende Verteilung ist im Code festgelegt, nicht zufällig gezogen.
- Ausgabe: Tabelle auf der Standardausgabe; `--json` für eine maschinenlesbare Fassung;
  ein Kopf mit Version, Plattform, Backend und Wiederholungszahl.
- Wiederholungen mit Median als berichtetem Wert.
- Ziel `make bench` im Makefile, ein Abschnitt in der README, eine Messnotiz mit den
  ersten Werten.

## Nicht-Ziele

- **Keine Zeitgrenzen als Test.** Ein Test, der eine Millisekundenzahl prüft, ist auf
  fremder Hardware rot und auf dieser grün, ohne etwas über den Code auszusagen. Geprüft
  wird das Gerüst, nicht die Uhr.
- **Kein Gate in CI.** Ob ein Durchsatzrückgang den Merge blockiert, ist eine eigene
  Entscheidung und braucht einen ADR. Dieses Feature liefert die Zahl, nicht die Sperre.
- **Keine Plugin-Transportstufe.** Die Kosten der Wasm-Grenze wurden am 2026-12-01 mit
  einem Wegwerf-Crate gemessen und stehen in `docs/notes/measurement-2026-12-01.md`. Als
  Stufe gehören sie in das jeweilige Kategorie-Feature, wo die ABI tatsächlich entsteht —
  eine Transportstufe ohne den Gast, der sie benutzt, misst eine Zahl ohne Adressat.
- **Keine Qualitätsaussage.** Das Gerüst misst Dauer, nicht Trefferquote. 26 Fotos sind ein
  Durchsatz-Korpus, kein beschrifteter Bestand; der Unterschied steht schon in der
  Messnotiz von 2026-11-28 und gilt hier genauso.
- **Keine Optimierung.** Wer die Zahlen verbessern will, tut das in einem eigenen Feature
  mit eigener Messung. Dieses Feature ändert an der Pipeline keine Zeile.
- **Kein `criterion`.** Der Durchsatz je Einheit ist die Größe, die Regel 8 meint; dafür
  genügen Wiederholung und Median. Eine statistische Auswertung brächte eine Abhängigkeit
  und eine Ausgabeform, die niemand liest.

## Akzeptanzkriterien

- **AC-1** Der Lauf führt die Stufen `scan`, `decode`, `detect`, `embed` und `cluster` in
  dieser Reihenfolge aus und nennt je Stufe eine Zeile mit Anzahl und Dauer.
- **AC-2** Fehlt eine Modelldatei, wird die betroffene Stufe mit genanntem Grund und Pfad
  übersprungen; der Lauf endet erfolgreich, und die übrigen Stufen laufen weiter.
- **AC-3** Der Eingabesatz wird deterministisch (sortiert) aus dem Verzeichnis gelesen, und
  ein Lauf verändert keine Datei darin.
- **AC-4** `--json` liefert je Stufe die Felder `stage`, `items`, `failed`, `repeats`,
  `median_ms`, `per_item_ms` und `best_ms`, bei einer übersprungenen Stufe zusätzlich
  `skipped`; die Feldmenge ist für jeden Lauf dieselbe.
- **AC-5** Die Stufe `cluster` läuft ohne Modelle und ohne Bestand und liefert bei gleicher
  Eingabe dieselben Gruppen.
- **AC-6** Der Kopf der Ausgabe nennt Version, Plattform, Backend und die Zahl der
  Wiederholungen.
- **AC-7** Der berichtete Wert je Stufe ist der Median der Wiederholungen; ein einzelner
  Ausreißer verändert ihn nicht.

## Abgleich mit der Verfassung

- **Architektur 1 und 2** (Layering): Das Crate ist ein Werkzeug, kein Layer. Es hängt an
  Adaptern, weil es sie messen soll; der Kern bekommt keine neue Abhängigkeit. `crates/domain`
  und `crates/application` bleiben unverändert.
- **Architektur 3 und 4** (Austauschbarkeit): Die Stufen benutzen die vorhandenen Ports
  `PhotoSource`, `FaceDetector` und `FaceEmbedder` sowie die Kernfunktionen `dbscan` und
  `hdbscan`. Kein Port wird erweitert.
- **Security 1** (offline): Der Lauf liest ausschließlich lokale Dateien.
- **Security 3** (Logs ohne Bildinhalte, Embeddings, Personennamen): Die Ausgabe trägt
  Zahlen. `cluster` benutzt synthetische Vektoren, keine echten Gesichter.
- **Security 5** (Schreiben nur in genannte Ziele): Der Lauf schreibt keine Datei.
- **Strikte Regel 5** (Benchmark-Tests sind Pflicht): Dieses Feature erfüllt sie.
- **Strikte Regel 8** (Durchsatzvergleich): Dieses Feature macht die Regel erst prüfbar.
  Es ändert selbst keinen Durchsatz.
- **Rust 2024, kein `unsafe`, keine Stubs:** eingehalten.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `cargo test --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`
  und `cargo fmt --all -- --check` grün
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- README nachgeführt, Messnotiz `docs/notes/measurement-2026-12-01.md` mit den ersten Werten
- Pull Request mit `Closes #73`
