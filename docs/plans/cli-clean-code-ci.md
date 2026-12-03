---
feature: cli-clean-code-ci
status: accepted
archive-after:
---

# Plan — Clean-Code-Refactoring, Test-Härtung und CI/Packaging-Qualität (`cli-clean-code-ci`)

Reihenfolge der Umsetzung: `adapter-sqlite`-Zerlegung zuerst, danach Bereinigung & Tests, schließlich Packaging & CI-Workflows.

## Tasks

- [x] AC-1 `crates/adapter-sqlite/src/lib.rs` in die Submodule `migrations`, `photos`, `faces`, `embeddings`, `clusters`, `persons`, `recognition` und `export` zerlegen; fehlergeprüfte ID-Konvertierung (`to_sql_id`/`from_sql_id`) einführen und testen.
- [x] AC-2 `photopersons-adapter-persistence` aus `crates/cli/Cargo.toml` entfernen, `extension()` in `crates/application` konsolidieren, `config.rs`-Tests auf `tempfile` umstellen, `PhotoRecord` und redundante `clone()`/`if`-Blöcke entfernen, Kommentare korrigieren und Test in `quality.rs` ergänzen.
- [x] AC-3 `wrong_crop_size_is_rejected` real gegen `ArcFaceEmbedder::embed_aligned` testen; `crates/domain/tests/arch.rs` auf transitive `cargo tree`-Prüfung und `crates/adapter-plugin/**` erweitern.
- [x] AC-4 `crates/cli/tests/quality.rs` auf `serde_json`-Parsing von `cargo metadata` umstellen und Prüfung auf `license: null`/leer ergänzen.
- [x] AC-5 `tools/package.sh` auf `set -euo pipefail` und sichere Argumentprüfung umstellen und Test in `crates/cli/tests/packaging.rs` ergänzen.
- [x] AC-6 `.github/workflows/release.yml` härten (Workflow `contents: read`, `publish` `contents: write`, `env:`-Übergabe, saubere `SHA256SUMS`-Prüfung/Extraktion) und in `crates/cli/tests/packaging.rs` prüfen.
- [x] AC-7 `.github/workflows/sdd.yml` um `cargo-audit` und `cargo-llvm-cov` ergänzen und in `crates/cli/tests/quality.rs` prüfen.
- [x] AC-1 AC-2 AC-3 AC-4 AC-5 AC-6 AC-7 Gesamtprüfung ausführen: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --all-targets`, `sdd lint` und `sdd gate pre-merge`.
