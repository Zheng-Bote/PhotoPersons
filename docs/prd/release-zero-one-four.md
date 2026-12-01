---
feature: release-zero-one-four
status: accepted
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - README.md
  - NOTICE
  - CHANGELOG.md
  - docs/arc42.md
  - docs/notes/**
  - docs/prd/**
  - docs/design/**
  - docs/archive/**
  # Die Tests zu den Kriterien und die Dev-Abhängigkeit für den
  # Abhängigkeitsgraph-Test liegen im CLI-Crate.
  - crates/cli/**
  # `tools/third-party-list.py` zählte die eigenen Crates als Drittanbieter.
  - tools/third-party-list.py
---

# PRD — Release 0.1.4: den gewachsenen Stand ausliefern (`release-zero-one-four`)

## Problem

`main` ist seit dem Tag `v0.1.3` um sechs Features gewachsen, aber kein Paket trägt sie.
Wer installiert statt selbst zu bauen, hat weder `make bench` noch `recognize --dry-run`,
weder die Embedding-Kategorie noch die Grenzen je Kategorie — und merkt es erst, wenn eine
Konfiguration einen Schlüssel nennt, den das Binary ignoriert.

Dazu sind drei Dokumente veraltet, und zwei davon sind keine Kosmetik:

1. **`NOTICE` nennt „Stand: 217 Pakete"; das Lockfile hat 358.** Die Liste ist der Nachweis,
   dass keine unlizenzierte Abhängigkeit eingezogen wurde (Verfassung, Strikte Regel 9).
   Eine Liste, die den halben Graph verschweigt, erfüllt diesen Zweck nicht. Konkret fehlten
   Wasmtime, Cranelift und alles, was die Plugin-Laufzeit nachzieht — seit 0.1.1 im Binary.
   Ebenso fehlte der Eintrag `ittapi` („GPL-2.0-only OR BSD-3-Clause"), der eine
   Lizenzaussage braucht, auch wenn er für die Ziele dieses Projekts nicht gebaut wird.
2. **`README` nennt `0.1.3`** in beiden Download-Pfaden und im Paketbeispiel; im Abschnitt
   *Aufbau* fehlen `adapter-plugin/` und `bench/`, und `wit/` und `plugins/` kommen gar nicht
   vor. Wer die Struktur verstehen will, liest eine unvollständige.
3. **`CHANGELOG.md` gibt es nicht.** Was sich zwischen zwei Versionen geändert hat, steht in
   vier einzelnen Notizen; wer eine Frage dazu hat, liest vier Dateien.

Sechs abgeschlossene Features liegen noch als `draft` unter `docs/prd`/`docs/design`. Wer die
aktiven Artefakte liest, liest erledigte Anforderungen als gültig — `sdd gate pre-release`
beanstandet genau das (SDD-050).

## Ziel

`photopersons --version` meldet 0.1.4, die Pakete heißen 0.1.4 und enthalten `make bench`,
`recognize --dry-run`, die Embedding-Kategorie und die Grenzen je Kategorie. README, NOTICE
und CHANGELOG beschreiben den ausgelieferten Stand. Die sechs Features sind archiviert.

## Nutzer

- **Wer installiert statt baut** und den Stand von `main` will.
- **Wer die Lizenzfrage prüft**, bevor er ein Binary weitergibt — er liest `NOTICE`.
- **Wer nachliest, was sich geändert hat**, ohne vier Notizen zu öffnen.

## Umfang

- Version `0.1.3` → `0.1.4` in `[workspace.package]`; alle Crates erben sie.
- `NOTICE`: Drittliste aus `cargo metadata` neu erzeugt (217 → 358 Einträge); Wasmtime und
  Cranelift als Laufzeitbestandteile aufgenommen; die Lizenzwahl nennt `ittapi`; der Satz
  „Für ArcFace entscheidet sich die Frage beim Feature `face-embedding`" ist nachgezogen —
  die Frage ist seit 0.1.0 entschieden.
- `CHANGELOG.md`: neu; alle fünf Versionen, mit den Kernpunkten und einem Verweis auf die
  Langfassung je Version.
- `docs/notes/release-v0.1.4.md`: der Text, den der Workflow veröffentlicht.
- `docs/arc42.md`: `release: 0.1.4` und Stand.
- Archivierung von `bench`, `embedding-plugin`, `plugin-limits`, `notes-path-fix`,
  `recognize-dry-run`, `release-zero-one-three`.
- `crates/cli/tests/release.rs`: Kennung `release-zero-one-four` neben den bisherigen.

## Nicht-Ziele

- **Kein Tag, keine Veröffentlichung.** Der Tag ist ein eigener Schritt, von Hand, und
  braucht eine Anweisung. Dieses Feature bereitet vor, es liefert nicht aus.
- **Keine neuen Features.** Ausgeliefert wird, was in `main` liegt.
- **Keine Änderung an Code außer der Version** und der Testkennung.
- **Kein CHANGELOG-Generator.** Eine Datei, von Hand geschrieben, mit derselben Stimme wie die
  Release-Notizen. Ein Generator aus Commit-Titeln ergäbe eine Liste, die niemand liest.
- **Keine Nachmessung.** Die Zahlen aus 0.1.4 stammen aus `docs/notes/measurement-2026-12-01.md`;
  dieses Release zitiert sie, es erzeugt keine neuen.

## Akzeptanzkriterien

- **AC-1** `Cargo.toml` nennt `version = "0.1.4"`, und das gebaute Binary meldet sie.
- **AC-2** Die Drittliste in `NOTICE` entspricht dem aufgelösten Abhängigkeitsgraph; ihre
  Paketanzahl stimmt mit `cargo metadata` überein.
- **AC-3** `CHANGELOG.md` nennt jede veröffentlichte Version mit ihren Kernpunkten und
  verweist auf ihre Release-Notiz.
- **AC-4** Die README nennt in beiden Download-Pfaden und im Paketbeispiel die Version aus dem
  Workspace und führt `adapter-plugin/` und `bench/` im Aufbau.
- **AC-5** Die sechs abgeschlossenen Features liegen unter `docs/archive`, und
  `sdd gate pre-release` ist ohne Befund.
- **AC-6** `docs/notes/release-v0.1.4.md` existiert und ist die Datei, die der Release-Workflow
  als `--notes-file` nimmt.

## Abgleich mit der Verfassung

- **Strikte Regel 5** (Tests je Kriterium): AC-1 bis AC-4 und AC-6 sind durch Tests belegt;
  AC-5 durch `sdd gate pre-release` und den bestehenden Archiv-Test.
- **Strikte Regel 9** (Lizenzen): Die Liste in `NOTICE` wird nachgeführt und um die
  GPL-Option von `ittapi` ergänzt; die Wahl fällt auf BSD-3-Clause.
- **Security 8** (keine personenbezogenen Daten, keine Modelle im Repository): unberührt.
- **Architektur 1–8**: unberührt. Geändert wird eine Versionsnummer und Dokumentation.
- **Regel 8** (Durchsatz): unberührt; dieses Release liefert das Gerüst aus, das die Regel
  prüfbar macht.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `cargo test --workspace --all-targets`, Clippy, `fmt --check` grün
- `sdd lint` und `sdd gate pre-release` ohne Befund
- README, NOTICE, CHANGELOG aktuell
- Pull Request mit `Closes #82` — **ohne** Tag
