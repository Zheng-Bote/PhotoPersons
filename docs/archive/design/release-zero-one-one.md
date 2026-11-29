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

# Tech Spec — Version 0.1.1 ausliefern (`release-zero-one-one`)

Setzt das PRD `docs/prd/release-zero-one-one.md` um. Die Verfassung hat Vorrang; diese
Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Keine. Die Version steht an genau einer Stelle (`[workspace.package] version`), alle
Crates erben sie über `version.workspace = true`. Das war die Absicht des Grundgerüsts
und ist der Grund, warum dieser Sprung ein Feld ändert und der Rest folgt.

```text
Cargo.toml  version = "0.1.1"
    └─► alle Crates (version.workspace = true)
            └─► clap: version → "photopersons 0.1.1"
```

## Schnittstellen

| Ort | Änderung |
|---|---|
| `Cargo.toml` | `version = "0.1.1"` |
| `README.md` | Dateinamen der Pakete: `…0.1.1…` |
| `docs/arc42.md` | `release: 0.1.1`, Stand im Text |
| `docs/notes/status-2026-11-29.md` | Stand und Zähler |

Der Release-Workflow liest die Version **aus dem Tag** (`${GITHUB_REF_NAME#v}`) und
nicht aus `Cargo.toml`. Das ist Absicht: Der Tag ist die Aussage über die
Veröffentlichung, `Cargo.toml` die über das Programm. Weichen sie voneinander ab, zeigt
es sich in `photopersons --version` und in den Dateinamen — und der Test in AC-2
vergleicht beide.

## Datenmodell

Keins.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `version.workspace` → clap `version` | `cli`: `version_is_reported` (vergleicht gegen `CARGO_PKG_VERSION`) |
| AC-2 | `tools/package.sh` übernimmt die Version als Parameter | `cli`: `package_names_carry_the_version` |
| AC-3 | README-Dateinamen gegen die Workspace-Version | `cli`: `readme_names_match_the_version` |
| AC-4 | `release:` im Frontmatter | `cli`: `architecture_names_the_release` |

Die drei neuen Tests lesen die Version aus `CARGO_PKG_VERSION` bzw. aus `Cargo.toml`.
Ein Literal `"0.1.1"` im Test wäre beim nächsten Sprung falsch und würde die Prüfung
wertlos machen.

## Sicherheit

Unberührt.

## Offene Punkte

- **Versionssprünge brauchen künftig ein Artefakt.** Das ist die Folge der
  `touched_paths`-Regel. Wer das ändern will, ändert die Regel — mit ADR, nicht mit einer
  Ausnahme. Bis dahin ist ein kurzes PRD billiger als ein stillgelegter Befund.
- **Der Tag bleibt Handarbeit.** Ob `sdd` oder ein Skript den Tag setzen soll, ist nicht
  entschieden. Solange der Tag eine Veröffentlichung ist, entscheidet der Mensch.
