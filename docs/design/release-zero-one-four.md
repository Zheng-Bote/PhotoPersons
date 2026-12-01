---
feature: release-zero-one-four
status: draft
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

# Tech Spec — Release 0.1.4: den gewachsenen Stand ausliefern (`release-zero-one-four`)

Setzt das PRD `docs/prd/release-zero-one-four.md` um. Die Verfassung hat Vorrang; diese Tech
Spec darf sie präzisieren, nie lockern.

## Architektur

Keine Änderung. Die Version steht an einer Stelle (`[workspace.package] version`); alle Crates
erben sie, clap liest sie aus dem Build.

```text
Cargo.toml  version = "0.1.4"
    └─► alle Crates (version.workspace = true)
            └─► clap: version → "photopersons 0.1.4"
```

Alles andere in `main` liegt schon vor; dieses Release liefert es nur aus.

## Schnittstellen

| Ort | Änderung |
|---|---|
| `Cargo.toml` | `version = "0.1.4"` |
| `Cargo.lock` | Versionsangaben der eigenen Crates folgen |
| `README.md` | Dateinamen der Pakete, `--version` im Paketbeispiel, Aufbau |
| `NOTICE` | Drittliste neu erzeugt; Wasmtime, Cranelift, `ittapi` ergänzt |
| `CHANGELOG.md` | neu |
| `docs/arc42.md` | `release: 0.1.4` und Stand im Text |
| `docs/notes/release-v0.1.4.md` | neu: der Text, den der Workflow veröffentlicht |
| `crates/cli/tests/release.rs` | Kennung `release-zero-one-four` |

### Der Notiz-Weg (AC-6)

`release.yml` prüft, ob `docs/notes/release-${TAG}.md` existiert, und gibt sie als
`--notes-file` an `gh release create`. Der Test
`release_workflow_prefers_the_notes_in_the_repository` füllt die Pfadvorlage aus dem Workflow
aus und gleicht sie mit den vorhandenen Dateien ab — er ist vor dieser Notiz rot, und war es
während der Vorbereitung tatsächlich:

```text
der Workflow erwartet docs/notes/release-v0.1.4.md — diese Datei gibt es nicht.
```

Das ist der Beleg, dass der Test aus `notes-path-fix` wirkt: Er hätte den Fehler von v0.1.3
(`release-0.1.3.md` statt `release-v0.1.3.md`) gefangen.

### Die Drittliste (AC-2)

`tools/third-party-list.py --write` ersetzt den Block zwischen
`<!-- third-party:begin -->` und `<!-- third-party:end -->` aus `cargo metadata`.

**Was der Block nicht sagt.** Er stammt aus `Cargo.lock` und ist damit plattformunabhängig:
Ein Eintrag heißt nicht, dass der Code in jedem Paket steckt. `ittapi` und `ittapi-sys`
hängen an Wasmtimes Profiling-Unterstützung und werden für macOS und Linux nicht übersetzt —
`cargo tree -i ittapi` findet sie auf dem eigenen Ziel nicht. Beide tragen
„GPL-2.0-only OR BSD-3-Clause"; gewählt wird BSD-3-Clause, womit Strikte Regel 9 eingehalten
ist. Der erklärende Absatz über der Liste sagt das jetzt, weil ein Leser beim Stichwort „GPL"
sonst zu Recht stutzt.

**Ein Fehler im Werkzeug selbst.** `tools/third-party-list.py` führte die eigenen Crates in
einer handgepflegten Liste — und diese Liste wuchs nicht mit: `photopersons-adapter-plugin`
und `photopersons-bench` standen als Drittanbieter in der NOTICE, mit der Version des
jeweiligen Laufs. Das Werkzeug liest die eigenen Crates jetzt aus `workspace_members` von
`cargo metadata`; eine neue Crate kann damit nicht mehr vergessen werden. Ein Test in
`crates/cli/tests/docs.rs` hält das fest.

**Warum die Zahl nicht stimmte.** Sie stand auf 217, während `Cargo.lock` 358 Pakete nennt.
Der Abstand ist der Plugin-Host aus 0.1.1: Wasmtime, Cranelift, `wiggle`, `wasmtime-wasi`
und deren Abhängigkeiten waren nie in der Liste. Der Abschnitt „Eingebundene
Laufzeitbestandteile" nannte ONNX Runtime, SQLite und `image` — Wasmtime fehlte, obwohl es
seit 0.1.1 im Binary liegt.

### Das CHANGELOG (AC-3)

Fünf Versionen, je mit den Kernpunkten und einem Verweis auf `docs/notes/release-<version>.md`.
Kein Generator: Die Release-Notizen sind geschrieben, nicht zusammengesetzt, und ein
Commit-Titel wie „sdd" ergäbe keine Zeile, die jemand liest.

Der Abschnitt `## [Unreleased]` bleibt leer und steht da, damit der nächste Eintrag einen Ort
hat.

## Datenmodell

Keine Änderung.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `[workspace.package] version` | `release.rs`: `binary_reports_workspace_version` |
| AC-2 | Liste aus `cargo metadata` | `cli/tests/docs.rs`: `notice_matches_the_dependency_graph` (neu) |
| AC-3 | `CHANGELOG.md` von Hand | `cli/tests/docs.rs`: `changelog_names_every_release` (neu) |
| AC-4 | README-Pfade und Aufbau | `release.rs`: `readme_names_match_the_version`; `docs.rs`: `readme_lists_every_crate` (neu) |
| AC-5 | `sdd archive` je Feature | `sdd gate pre-release`; `release.rs`: `no_archived_feature_stays_active` |
| AC-6 | Notizdatei | `packaging.rs`: `release_workflow_prefers_the_notes_in_the_repository` |

Die drei neuen Tests prüfen den Zusammenhang, nicht die Zeichenkette: Die NOTICE-Zahl wird
gegen `cargo metadata` gerechnet, das CHANGELOG gegen die vorhandenen Release-Notizen, der
README-Aufbau gegen die Verzeichnisse unter `crates/`.

## Reihenfolge der Archivierung

`bench`, `embedding-plugin`, `plugin-limits` und `release-zero-one-three` stehen im PRD auf
`accepted`, die Tech Spec auf `draft`. `sdd archive` verlangt `implemented`; der Schritt
`status: implemented` geht deshalb voraus — dieselbe Reihenfolge wie bei 0.1.3, und sie steht
so in der Tech Spec von `release-zero-one-three`.

`notes-path-fix` und `recognize-dry-run` liegen seit längerem abgeschlossen und werden im
selben Zug archiviert.

## Offene Punkte

- **Der Tag ist nicht Teil dieses Features.** Er ist annotiert zu setzen, vom Merge-Commit,
  und braucht eine Anweisung. Der erste echte Lauf des Notiz-Wegs seit der Korrektur ist
  dieser Tag — bis dahin ist der Workflow-Fix in CI nie gelaufen.
- **Die Markierung `pre-release` bleibt.** Die Erkennungsqualität ist weiterhin nicht
  gemessen; die Begründung steht seit 0.1.0 in jeder Notiz.
