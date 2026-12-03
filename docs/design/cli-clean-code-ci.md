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

# Tech Spec — Clean-Code-Refactoring, Test-Härtung und CI/Packaging-Qualität (`cli-clean-code-ci`)

Setzt das PRD `docs/prd/cli-clean-code-ci.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Keine neuen Ports, keine neuen Crates, keine Änderung am Datenbankschema (`SCHEMA_VERSION` bleibt `7`).

### Modulstruktur `crates/adapter-sqlite/src/` (AC-1)

```text
crates/adapter-sqlite/src/
├── lib.rs           SqlitePhotoRepository, open/open_in_memory, 0600-Hilfen, ID-Konvertierung
├── migrations.rs    SCHEMA_VERSION = 7, migrate() v1..v7
├── photos.rs        impl PhotoRepository (inkl. save_scan_batch)
├── faces.rs         impl FaceStore
├── embeddings.rs    impl EmbeddingStore, pack/unpack_embedding
├── clusters.rs      impl ClusterStore
├── persons.rs       impl PersonStore, collect_persons
├── recognition.rs   impl RecognitionStore
└── export.rs        impl ExportStore
```

Zentrale Hilfsfunktionen in `lib.rs` für fehlergeprüfte ID-Umwandlungen (`to_sql_id(u64) -> Result<i64, StorageError>`, `from_sql_id(i64) -> Result<u64, StorageError>`), die negative Datenbank-IDs oder `u64 > i64::MAX` als `StorageError::Unavailable` melden statt still auf `0` abzubilden.

## Schnittstellen

- **`crates/cli/Cargo.toml` & `crates/cli/src/lib.rs` (AC-2):** `photopersons-adapter-persistence` entfällt aus `[dependencies]`; `report()` meldet den Konfigurationszustand direkt (weiterhin mit `tracing::info!(count = 0_u64, "anwendungskontext bereit")`, damit die bestehende CLI-Ausgabe unverändert bleibt).
- **`crates/application/src/lib.rs` (AC-2):** Gemeinsame `pub(crate) fn file_extension(path: &str) -> &str` für `detect.rs` und `embed.rs`.
- **`crates/infrastructure/Cargo.toml` & `config.rs` (AC-2):** `tempfile.workspace = true` in `[dev-dependencies]`; alle Config-Tests nutzen `tempfile::tempdir()` ohne zurückbleibende Dateien in `/tmp`.
- **`crates/domain` & `crates/adapter-vision` (AC-2, AC-3):** Unbenutztes `PhotoRecord` in `photo.rs` entfernen; redundantes `groups.clone()` in `application/src/cluster.rs` und doppeltes `if point != 0` in `domain/src/cluster.rs` bereinigen; Kommentare in `crates/domain/Cargo.toml` und `preprocess.rs` berichtigen; `wrong_crop_size_is_rejected` in `adapter-vision/tests/embed.rs` / `arcface.rs` real gegen `ArcFaceEmbedder::embed_aligned` prüfen.
- **`crates/domain/tests/arch.rs` (AC-3):** `--depth 1` aus beiden `cargo tree`-Aufrufen entfernen (prüft jetzt alle transitiven `normal`-Abhängigkeiten) und `crates/adapter-plugin/**` in `sdd_layer_threshold_covers_the_crates` prüfen.
- **`crates/cli/tests/quality.rs` (AC-4):** `cargo metadata --format-version 1` mit `serde_json::Value` parsen; jede Drittanbieter-Abhängigkeit muss ein nicht-leeres `license`-Feld tragen (kein `null`/leer) und darf nicht GPL-only sein.
- **`tools/package.sh` (AC-5):** `set -euo pipefail`; jede werttragende Option prüft `[ $# -ge 2 ] || die "<option> verlangt einen Wert"`.
- **`.github/workflows/release.yml` (AC-6):**
  - Workflow-Ebene `permissions: contents: read`; `publish`-Job erhält `permissions: contents: write`.
  - `VERSION` und `TARGET` über `env:` in Shell-Schritten übergeben statt `${{ ... }}` direkt zu interpolieren.
  - Prüfsummen-Check über `if command -v sha256sum >/dev/null 2>&1; then sha256sum -c SHA256SUMS; else shasum -a 256 -c SHA256SUMS; fi` (kein `2>/dev/null`-Maskieren).
  - Homebrew-SHA gezielt per `awk -v target="$archive" '$2 == target { print $1 }' dist/SHA256SUMS` extrahieren.
- **`.github/workflows/sdd.yml` (AC-7):** Zusätzlicher Job `audit-and-coverage` auf `ubuntu-latest` mit `cargo audit` (CVE-Prüfung) und `cargo llvm-cov --workspace --all-targets --summary-only` (Abdeckungsbericht).

## Datenmodell

Unverändert (`SCHEMA_VERSION = 7`).

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `crates/adapter-sqlite/src/{lib,migrations,photos,faces,embeddings,clusters,persons,recognition,export}.rs` + `to_sql_id`/`from_sql_id` | `crates/adapter-sqlite/src/lib.rs`: `sql_id_conversion_rejects_out_of_range_values` |
| AC-2 | Bereinigung `cli/Cargo.toml`, `cli/src/lib.rs`, `application`, `domain`, `infrastructure`, `adapter-vision` | `crates/cli/tests/quality.rs`: `cli_does_not_depend_on_in_memory_adapter` |
| AC-3 | `arcface.rs` (`embed_aligned` mit falscher Größe); `crates/domain/tests/arch.rs` (transitiv + `adapter-plugin`) | `crates/adapter-vision/src/arcface.rs`: `wrong_crop_size_is_rejected`; `crates/domain/tests/arch.rs`: `domain_stays_free_of_infrastructure`, `application_does_not_depend_on_adapters`, `sdd_layer_threshold_covers_the_crates` |
| AC-4 | `crates/cli/tests/quality.rs`: `serde_json`-Parsing von `cargo metadata` | `crates/cli/tests/quality.rs`: `no_dependency_is_gpl_only`, `every_dependency_declares_a_license` |
| AC-5 | `tools/package.sh`: `set -euo pipefail` + Optionswert-Prüfung | `crates/cli/tests/packaging.rs`: `package_script_uses_pipefail_and_rejects_dangling_flag` |
| AC-6 | `.github/workflows/release.yml`: Job-scoped `permissions`, `env:`, robuste `SHA256SUMS`-Prüfung | `crates/cli/tests/packaging.rs`: `release_workflow_scopes_permissions_and_avoids_shell_interpolation` |
| AC-7 | `.github/workflows/sdd.yml`: `audit-and-coverage`-Job (`cargo-audit`, `cargo-llvm-cov`) | `crates/cli/tests/quality.rs`: `ci_runs_audit_and_coverage` |

## Sicherheit

- Engere `GITHUB_TOKEN`-Berechtigungen im Release-Workflow (`contents: read` beim Bauen, `contents: write` nur beim `publish`-Job) und keine direkte `${{ ... }}`-Shell-Interpolation verhindern Command-Injection über Tag-Namen.
- `serde_json`-basierte Lizenzprüfung schließt den blinden Fleck für Pakete mit `license: null`.
- `cargo-audit` in CI erkennt bekannte Sicherheitslücken in `Cargo.lock` frühzeitig.

## Offene Punkte

- **Harte 80-%-Coverage-Schwelle (`--fail-under-lines 80`):** Sobald der erste `cargo-llvm-cov`-Lauf in CI die reale Zeilenabdeckung über alle Crates (inkl. `bench` und ignorierter `real-model`-Tests) ausgewiesen hat, kann `--fail-under-lines 80` verbindlich aktiviert werden.
- **Commit-SHA-Pinning der GitHub Actions:** Sollte separat über Dependabot/Renovate-Automatisierung gepflegt werden, damit gepinnte SHAs nicht unbemerkt veralten.
