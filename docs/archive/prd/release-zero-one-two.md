---
feature: release-zero-one-two
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - README.md
  - docs/arc42.md
  - docs/notes/**
  - docs/prd/release-zero-one-two.md
  - docs/design/release-zero-one-two.md
  - crates/cli/tests/release.rs
  - crates/cli/tests/cli.rs
release: 0.1.2
---

# PRD — Release 0.1.2: Hilfetext von export ausliefern (`release-zero-one-two`)

## Problem

Die Korrektur am Hilfetext von `export` landete nach dem Release: #52 änderte den
Text in `--help`, README und arc42, #53 den Doc-Kommentar an `ExportService::run`.
Das v0.1.1-Paket sagt deshalb weiterhin „Schreibt den Bestand als JSON", obwohl ein
Ausgabe-Plugin ein anderes Format schreiben kann. Die Abweichung steht in der ersten
Zeile, die ein Nutzer von `--help` liest.

Dazu kommt die Regel: Der Versionssprung berührt `Cargo.toml` und `Cargo.lock`, beide
in `touched_paths`. Damit verlangt `sdd gate pre-merge` PRD und Tech Spec
(SDD-020/030), fail-closed. Ein Baseline-Verbot besteht (Verfassung, Strikte Regeln 7),
also ein kurzes Artefakt statt eines stillgelegten Befunds — wie bei `release-zero-one-one`.

## Ziel

`photopersons --version` meldet 0.1.2, die Pakete heißen `…0.1.2…`, und das
ausgelieferte Binary beschreibt den Export so, wie er sich verhält.

## Nutzer

Wer ein Paket installiert statt selbst zu bauen. Für ihn ist das Paket die einzige
Quelle der Wahrheit über den Hilfetext, und es widersprach bisher dem Verhalten.

## Umfang

- `version` in `[workspace.package]` auf 0.1.2 — eine Stelle, alle Crates erben.
- README-Dateinamen und `docs/arc42.md` (`release: 0.1.2`).
- Tests für Versionskonsistenz, Paketnamen und den Hilfetext von `export`.
- Übergabe-Notiz für den 2026-11-30.

## Nicht-Ziele

- Keine neue Funktion. 0.1.2 ist `main` nach #52 und #53 und sonst nichts.
- Kein Bewegtwerden von v0.1.0 und v0.1.1; beide Tags bleiben.
- Kein neuer Release-Workflow.
- Keine Plugin-Kategorie, kein AppImage, kein `--dry-run` für `recognize`.
- Keine Änderung der Erkennungsschwelle und keine neue Messung.

## Akzeptanzkriterien

- **AC-1** Das gebaute Binary meldet die Version aus `[workspace.package]`; README und
  `docs/arc42.md` nennen dieselbe. Geprüft gegen die Version aus dem Build, nicht gegen
  ein Literal.
- **AC-2** Der Paketbau erzeugt Dateinamen mit dieser Version, für Tarball und `.deb`.
- **AC-3** `photopersons export --help` behauptet nicht mehr, der Export schreibe JSON;
  der Text nennt das Ausgabe-Plugin als Möglichkeit.

## Abgleich mit der Verfassung

- **Layering:** unberührt.
- **Austauschbarkeit:** unberührt — der Hilfetext beschreibt die Plugin-Austauschbarkeit,
  er ändert sie nicht.
- **Lokal und offline:** unberührt.
- **Datenschutz:** unberührt.
- **Rust 2024:** unberührt.
- **Performance:** unberührt.
- Geändert werden eine Zahl, ein Test und Dokumente.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- Pull Request mit `Closes #56`
