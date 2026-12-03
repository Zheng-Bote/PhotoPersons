---
feature: cli-security-hardening
status: accepted
archive-after:
---

# Plan — Härtung von CLI, Persistenz und Eingabeprüfung (`cli-security-hardening`)

Reihenfolge der Umsetzung: zuerst Tests je Kriterium (rot sehen), dann Implementierung, abschließend Qualitäts- und SDD-Gates. Jede Task zahlt auf mindestens ein Akzeptanzkriterium ein.

## Tasks

- [x] AC-1 Unix-Tests für `0600` bei neuer DB, bestehender `0644`-DB und WAL/SHM-Nebendateien in `crates/adapter-sqlite` ergänzen und atomare Erstellung (`OpenOptionsExt::mode(0o600)`) samt Sidecar-Härtung in `SqlitePhotoRepository::open` umsetzen.
- [x] AC-2 Log-Tests für `ClusterService::report_orphans` (kein Personenname auf `WARN`) und `EmbedService::run` (kein Fotopfad auf `WARN` bei `ScanError::Unreadable`) schreiben; `cluster.rs` und `embed.rs` anpassen.
- [x] AC-3 Tests für ungültige `strides` (`0`), `aspect_ratios` (`<= 0`, `NaN`), nicht-endliche `std`/`mean`/`min_sizes`/`variance` sowie übergroße `size`/`dimensions` in `crates/infrastructure/src/config.rs` ergänzen; `Config::validate` vervollständigen und doppelte `clustering.threshold`-Prüfung entfernen.
- [x] AC-4 Tests mit `NaN`/`Inf`-Werten in `retinaface.rs` und `preprocess.rs` ergänzen; `is_finite()`-Filter in `retinaface::decode` und `Letterbox::to_image` sowie `f32::total_cmp` in `non_maximum_suppression` umsetzen.
- [x] AC-5 Tests für übergroße/nicht-reguläre Bilddateien (`crates/adapter-scan`) und Dekompressionsbomben (`crates/adapter-vision/src/decode.rs`) schreiben; Dateigrößen-/Dateityp-Prüfung in `FsPhotoSource::load` und explizite `image::Limits` in `decode()` einbauen.
- [x] AC-6 Integrationstest für atomaren Export und Ablehnung eines Symlink-Ziels in `crates/cli/tests/cli.rs` anlegen; `export()` in `crates/cli/src/lib.rs` auf `symlink_metadata`-Prüfung und Tempdatei + Rename umstellen.
- [x] AC-7 Tests für übergroße Modelldatei und begrenzte Session-Threads in `crates/adapter-vision` ergänzen; gemeinsame Session-Bau-Hilfsfunktion mit `MAX_MODEL_BYTES` und Thread-Grenze für `OnnxDetector` und `ArcFaceEmbedder` einführen.
- [x] AC-1 AC-2 AC-3 AC-4 AC-5 AC-6 AC-7 Gesamtprüfung ausführen: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --all-targets`, `sdd lint` und `sdd gate pre-merge`.
