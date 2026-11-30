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

# Tech Spec — Release 0.1.2: Hilfetext von export ausliefern (`release-zero-one-two`)

Setzt das PRD `docs/prd/release-zero-one-two.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Keine Änderung an der Architektur. Die Version steht an einer Stelle
(`[workspace.package] version`), alle Crates erben sie über `version.workspace = true`;
clap liest sie aus dem Build.

```text
Cargo.toml  version = "0.1.2"
    └─► alle Crates (version.workspace = true)
            └─► clap: version → "photopersons 0.1.2"
```

Die inhaltliche Änderung gegenüber 0.1.1 ist bereits in `main` enthalten (#52, #53);
dieses Release liefert sie nur aus. Der zugehörige Test ist neu.

## Schnittstellen

| Ort | Änderung |
|---|---|
| `Cargo.toml` | `version = "0.1.2"` |
| `Cargo.lock` | Versionsangaben der eigenen Crates folgen |
| `README.md` | Dateinamen der Pakete: `…0.1.2…` |
| `docs/arc42.md` | `release: 0.1.2` |
| `crates/cli/tests/release.rs` | Kennungen für `release-zero-one-two` AC-1 und AC-2 |
| `crates/cli/tests/cli.rs` | Kennung für `release-zero-one-two` AC-3 |

Der Hilfetext selbst wird **nicht** angefasst — er ist in `main` bereits korrekt
(„Das Format ist JSON, solange kein Ausgabe-Plugin konfiguriert ist"). Der Test belegt
diese Aussage, statt sie zu wiederholen.

Der Release-Workflow liest die Version weiterhin aus dem Tag. Weicht der Tag von
`Cargo.toml` ab, zeigt es sich in `photopersons --version` und in den Dateinamen.

## Datenmodell

Keins.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `version.workspace` → clap; README und arc42 tragen dieselbe | `cli`: `binary_reports_workspace_version`, `readme_names_match_the_version`, `architecture_names_the_release` |
| AC-2 | `tools/package.sh` übernimmt die Version als Parameter | `cli`: `package_names_carry_the_version` |
| AC-3 | Hilfetext von `export` (bereits in `main`) | `cli`: `export_help_does_not_promise_json_only` |

Die Tests lesen die Version aus `CARGO_PKG_VERSION` bzw. `Cargo.toml`. Ein Literal wäre
beim nächsten Sprung falsch und würde die Prüfung wertlos machen.

**Kein Test wird dupliziert.** Alle vier Versionsprüfungen stammen aus
`release-zero-one-one` und nennen keine Versionsnummer; sie decken jeden Sprung ab.
Deshalb tragen sie zusätzlich die Kennungen dieses Releases — ein zweiter, wortgleicher
Satz Tests würde nur die Pflegefläche verdoppeln. AC-1 hat drei Tests, weil das
Kriterium drei Orte nennt (Binary, README, arc42); das ist Absicht und nicht drei
Kriterien.

AC-3 prüft nicht auf einen bestimmten Satz, sondern auf die Abwesenheit der alten
Behauptung und die Anwesenheit des Plugin-Hinweises — ein Formulierungswechsel soll den
Test nicht rot machen, ein Rückfall in „nur JSON" schon.

## Sicherheit

Unberührt.

## Offene Punkte

- **Versionssprünge brauchen weiterhin ein Artefakt.** Folge der `touched_paths`-Regel;
  wer das ändern will, ändert die Regel per ADR.
- **Der Tag bleibt Handarbeit** und ist eine Veröffentlichung — er wird nur auf
  ausdrückliche Anweisung gesetzt.
- **`--dry-run` für `recognize` fehlt weiterhin.** Bewusst nicht in diesem Release: ein
  Versionssprung ist kein Ort für neue Funktionen.
