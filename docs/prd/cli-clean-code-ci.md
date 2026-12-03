---
feature: cli-clean-code-ci
status: accepted
archive-after:
touches:
  - Cargo.lock
  - crates/adapter-sqlite/**
  - crates/infrastructure/**
  - crates/adapter-vision/**
  - crates/domain/**
  - crates/application/**
  - crates/cli/**
  - tools/package.sh
  - .github/workflows/**
  - docs/prd/**
  - docs/design/**
  - docs/plans/**
  - docs/notes/**
---

# PRD — Clean-Code-Refactoring, Test-Härtung und CI/Packaging-Qualität (`cli-clean-code-ci`)

## Problem

Nach der Sicherheits- (#85) und Pipeline-Härtung (#87) verbleiben im CLI-/Kernbereich vier klar benannte Wartbarkeits-, Test- und CI-Schulden aus der Analyse vom 2026-12-03:

1. **Monolithischer SQLite-Adapter:** `crates/adapter-sqlite/src/lib.rs` umfasst über 2.600 Zeilen mit drei eingestreuten `#[cfg(test)]`-Modulen zwischen produktiven `impl`-Blöcken und schluckt ID-Konvertierungsfehler still via `.unwrap_or(0)`.
2. **Toter Code & unnötige Kopplung:** `crates/cli/Cargo.toml` zieht `photopersons-adapter-persistence` nur für ein leeres Dummy-Repo in `report()` herein; `PhotoRecord` ist ungenutzt; `extension()` ist in `detect.rs` und `embed.rs` dupliziert; `config.rs` verwaltet manuelle Temp-Dateien (in `plugin_tests` ohne Löschen) statt `tempfile`; in `cluster.rs` (Application und Domain) stehen redundante `clone()`/`if`-Blöcke; Kommentare in `crates/domain/Cargo.toml` (`layering.rs`) und `preprocess.rs` (BGR-Zuordnung) sind veraltet bzw. invertiert.
3. **Lücken in Qualitätstests:** `arcface::tests::wrong_crop_size_is_rejected` prüft nur `EmbedderSettings::default()`, nicht aber `embed_aligned` mit falscher Größe; `crates/domain/tests/arch.rs` prüft mit `--depth 1` nur direkte statt transitiver Abhängigkeiten und prüft `crates/adapter-plugin/**` nicht in `sdd.config.yaml`; `crates/cli/tests/quality.rs` parst `cargo metadata` per String-Suche und übersieht Pakete ohne Lizenz (`license: null`).
4. **Packaging & CI-Härtung:** `tools/package.sh` läuft ohne `pipefail` und bricht bei fehlendem Optionswert still ab; `.github/workflows/release.yml` gewährt `contents: write` auf Workflow-Ebene statt nur im `publish`-Job, interpoliert `${{ ... }}` direkt in Shell-Kommandos und wertet `SHA256SUMS` fragil aus; `.github/workflows/sdd.yml` führt weder `cargo-audit` noch eine Coverage-Messung (Verfassung Strikte Regel 5) aus.

## Ziel

Kern, Adapter, Tests, Packaging und CI sind sauber strukturiert, frei von totem Code und sichern Architektur, Lizenzen, Sicherheit und Testabdeckung verlässlich ab.

## Nutzer

- **Entwickler & Reviewer:** Kürzere, klar gegliederte Module in `adapter-sqlite`, verlässliche Architektur-/Lizenztests ohne blinde Flecken.
- **Release- & CI-Betrieb:** Gehärtetes Packaging-Skript und least-privilege Release-Workflow sowie automatisierte CVE- und Coverage-Transparenz in CI.

## Umfang

- Zerlegung von `crates/adapter-sqlite` in Submodule nach Ports/Aufgaben + sichere ID-Konvertierung (`i64 ↔ u64`).
- Bereinigung von totem Code, Schein-Abhängigkeiten (`photopersons-adapter-persistence` aus `crates/cli`), doppeltem `extension()`-Helper, `config.rs`-Tempdateien (`tempfile`) und fehlerhaften Kommentaren.
- Härtung von `arcface::tests::wrong_crop_size_is_rejected`, `crates/domain/tests/arch.rs` (transitiv + `adapter-plugin`) und `crates/cli/tests/quality.rs` (`serde_json` inkl. Prüfung auf fehlende Lizenz).
- Härtung von `tools/package.sh` (`set -euo pipefail`, saubere Argumentprüfung) samt Test in `crates/cli/tests/packaging.rs`.
- Härtung von `.github/workflows/release.yml` und Erweiterung von `.github/workflows/sdd.yml` um `cargo-audit` und `cargo-llvm-cov`.

## Nicht-Ziele

- **Keine Änderungen an `crates/adapter-plugin` oder den Beispiel-Plugins.** Die WASM-Sandbox-Härtung folgt als Paket 4 (`wasm-sandbox-hardening`).
- **Keine Änderung am SQLite-Schema (bleibt v7) oder an fachlichem Verhalten.**
- **Keine Änderung der Verfassung.**

## Akzeptanzkriterien

- **AC-1** `crates/adapter-sqlite` ist nach Ports/Aufgaben in Submodule zerlegt (`migrations`, `photos`, `faces`, `embeddings`, `clusters`, `persons`, `recognition`, `export`), ohne Testmodule zwischen produktiven `impl`-Blöcken, und wandelt IDs (`i64 ↔ u64`) fehlergeprüft statt still über `.unwrap_or(0)` um.
- **AC-2** Toter Code und Schein-Abhängigkeiten sind entfernt: `crates/cli` hängt nicht mehr von `photopersons-adapter-persistence` ab, `extension()` existiert genau einmal in `crates/application`, `config.rs`-Tests nutzen `tempfile`, `PhotoRecord` und redundante `clone()`/`if`-Blöcke sind entfernt und veraltete Kommentare korrigiert.
- **AC-3** `arcface::tests::wrong_crop_size_is_rejected` prüft real die Ablehnung eines falsch dimensionierten Ausschnitts gegen `ArcFaceEmbedder::embed_aligned`; `crates/domain/tests/arch.rs` prüft transitive Abhängigkeiten (ohne `--depth 1`) und deckt auch `crates/adapter-plugin/**` in `sdd.config.yaml` ab.
- **AC-4** `crates/cli/tests/quality.rs` parst `cargo metadata` über `serde_json` und lehnt sowohl GPL-only-Abhängigkeiten als auch Pakete ohne Lizenzangabe (`license: null`/leer) ab.
- **AC-5** `tools/package.sh` nutzt `set -euo pipefail` und meldet ein fehlendes Optionsargument (z. B. `--binary` ohne Wert) klar über `die` statt stillem Abbruch.
- **AC-6** `.github/workflows/release.yml` setzt `permissions: contents: read` auf Workflow-Ebene und `contents: write` ausschließlich im `publish`-Job, übergibt `VERSION`/`TARGET` über `env:` statt direkter Shell-Interpolation und prüft/extrahiert `SHA256SUMS` ohne Maskierung von Fehlern.
- **AC-7** `.github/workflows/sdd.yml` führt `cargo-audit` (Sicherheitslücken in Abhängigkeiten) und `cargo-llvm-cov` (Testabdeckung) aus.

## Abgleich mit der Verfassung

- **Architektur 1, 2, 8:** Entfernen von `adapter-persistence` aus `cli` und transitive Prüfung in `arch.rs` schärfen die Schichtung.
- **Strikte Regeln 1, 2, 5, 9:** Kein `unsafe`, schärfere Lizenzprüfung inkl. `license: null`, transparente Coverage-Messung und CVE-Audit in CI.
