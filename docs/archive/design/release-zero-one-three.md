---
feature: release-zero-one-three
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - README.md
  - docs/arc42.md
  - docs/notes/**
  - docs/prd/**
  - docs/design/**
  - docs/archive/**
  - crates/cli/tests/release.rs
release: 0.1.4
---

# Tech Spec — Release 0.1.3: Clustering-Kategorie ausliefern (`release-zero-one-three`)

Setzt das PRD `docs/prd/release-zero-one-three.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Keine Änderung. Die Version steht an einer Stelle (`[workspace.package] version`); alle
Crates erben sie, clap liest sie aus dem Build.

```text
Cargo.toml  version = "0.1.3"
    └─► alle Crates (version.workspace = true)
            └─► clap: version → "photopersons 0.1.3"
```

Die Clustering-Kategorie liegt bereits in `main` (#62); dieses Release liefert sie nur aus.

## Schnittstellen

| Ort | Änderung |
|---|---|
| `Cargo.toml` | `version = "0.1.3"` |
| `Cargo.lock` | Versionsangaben der eigenen Crates folgen |
| `README.md` | Dateinamen der Pakete: `…0.1.3…` |
| `docs/arc42.md` | `release: 0.1.3` und Stand im Text |
| `docs/notes/release-v0.1.3.md` | neu: der Text, den der Workflow veröffentlicht |
| `crates/cli/tests/release.rs` | Kennung für `release-zero-one-three` |

### Der Notiz-Weg (AC-3)

`.github/workflows/release.yml` prüft seit #60, ob
`docs/notes/release-${TAG#v}.md` existiert, und übergibt sie als `--notes-file`; sonst
bleibt `--generate-notes` als Rückfall. Für v0.1.3 existiert die Datei, also greift der
erste Zweig. **Das ist der erste Lauf dieses Zweigs** — bis v0.1.2 gab es ihn nicht.

Der Test prüft die Datei, nicht den Workflow-Lauf: Existenz, nicht leer, Version im Text.
Den Lauf selbst kann nur CI liefern; das steht als offener Punkt in der Notiz.

### Archivierung (AC-4)

`clustering-plugin` und `release-zero-one-two` stehen als `draft` unter `docs/prd` und
`docs/design`. `sdd archive` lehnt Entwürfe ab, also wird zuerst `status: implemented`
gesetzt, dann verschoben. Das ist die Reihenfolge, die das Werkzeug verlangt — nicht eine
zweite Wahrheit über den Zustand.

Der Test zählt die Dateien unter `docs/prd` und `docs/design` auf und verlangt, dass
keine mit `status: draft` und gesetztem `archive-after` übrig bleibt. Er ist bewusst
allgemein: Er gilt auch für das nächste Release.

## Datenmodell

Keins.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `version.workspace` → clap; README und arc42 tragen dieselbe | `cli`: `binary_reports_workspace_version`, `readme_names_match_the_version`, `architecture_names_the_release` |
| AC-2 | `tools/package.sh` nimmt die Version als Parameter | `cli`: `package_names_carry_the_version` |
| AC-3 | `docs/notes/release-v0.1.3.md` | `cli`: `release_notes_exist_for_every_version` |
| AC-4 | `sdd archive` nach `status: implemented` | `cli`: `no_archived_feature_stays_active` |

Die Versionsprüfungen sind version-agnostisch und decken jeden Sprung ab; sie tragen
zusätzlich die Kennung dieses Releases, statt dupliziert zu werden — dieselbe
Begründung wie bei `release-zero-one-two`.

## Sicherheit

Unberührt.

## Offene Punkte

- **Der Tag bleibt Handarbeit** und ist eine Veröffentlichung.
- **Der Notiz-Weg ist erst nach dem Tag belegt.** Der Test sichert die Datei; dass Actions
  sie wirklich nimmt, zeigt der Lauf. Bis dahin steht es in der Notiz als offen.
- **Drei Plugin-Kategorien bleiben offen** — Detektor, Embedding, Metadaten. Detektor und
  Embedding brauchen vorher eine Messung, sonst ist die Durchsatzzusage nicht zu halten.
