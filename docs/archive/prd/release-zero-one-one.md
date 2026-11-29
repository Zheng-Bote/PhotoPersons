---
feature: release-zero-one-one
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - README.md
  - docs/arc42.md
  - docs/notes/**
  - docs/prd/release-zero-one-one.md
  - docs/design/release-zero-one-one.md
  - crates/cli/tests/release.rs
---

# PRD — Version 0.1.1 ausliefern (`release-zero-one-one`)

## Problem

`plugin-system` ist gemergt, aber die Versionsnummer steht noch auf 0.1.0. Das Binary
meldet damit einen Stand, der die Ausgabe-Plugins nicht kennt; ein Paket namens
`photopersons_0.1.0_amd64.deb` würde eine Funktion enthalten, die das Etikett nicht
verspricht. Dazu kommt: Der Release-Workflow entstand **nach** v0.1.0 — jene Pakete
wurden von Hand nachgeholt, und der Tag musste dafür zweimal gesetzt werden. Das soll
nicht wieder passieren.

**Warum das ein Artefakt braucht.** Der Versionssprung berührt `Cargo.toml` und
`Cargo.lock`, beide stehen in `touched_paths`. Die Projektregel verlangt dann ein PRD
und eine Tech Spec (SDD-020/030). Das ist für einen Versionssprung schwer, aber die
Alternative wäre, den Befund per Baseline stillzulegen — und das verbietet die
Verfassung (Strikte Regeln 7). Also ein kurzes Artefakt statt eines stillgelegten
Befunds.

## Ziel

Das Programm meldet 0.1.1, die Pakete heißen 0.1.1, und ein Tag `v0.1.1` erzeugt sie
beim ersten Lauf — ohne Nacharbeit.

## Umfang

- `version` im Workspace auf 0.1.1.
- README nennt die Dateinamen der 0.1.1-Pakete.
- `docs/arc42.md` auf Stand 0.1.1 (bereits geschehen, im selben PR).
- Übergabe-Notiz nachgeführt (bereits geschehen).

## Nicht-Ziele

- Keine neue Funktion. 0.1.1 ist `plugin-system` und sonst nichts.
- Kein neuer Release-Workflow; er existiert und läuft (v0.1.0, Lauf 46267012944).
- Keine Änderung an den Plugin-Kategorien, kein AppImage.
- Kein Bewegtwerden von v0.1.0. Der alte Tag bleibt, wo er ist.

## Akzeptierungs­kriterien

- **AC-1** Das gebaute Binary meldet `photopersons 0.1.1`.
- **AC-2** Der Paketbau erzeugt Dateinamen mit `0.1.1` und eine Prüfsummendatei, die zu
  ihnen passt.
- **AC-3** Die README nennt für macOS und Linux Dateinamen, die zum aktuellen Stand
  passen — geprüft gegen die Version im Workspace, nicht gegen einen Literal.
- **AC-4** `docs/arc42.md` trägt `release: 0.1.1`.

## Abgleich mit der Verfassung

- **Layering:** unberührt.
- **Austauschbarkeit:** unberührt.
- **Lokal und offline:** unberührt.
- **Datenschutz:** unberührt.
- **Rust 2024:** unberührt.
- **Performance:** unberührt.
- Die Verfassung wird in keinem Punkt berührt; dieses Feature ändert eine Zahl und
  Dokumente.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- Pull Request mit `Closes #51`
