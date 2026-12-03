---
feature: wasm-sandbox-hardening
status: accepted
archive-after:
---

# Plan — Härtung der WASM-Plugin-Sandbox (`wasm-sandbox-hardening`)

Reihenfolge der Umsetzung: zuerst Host-Sandbox & Limits, danach `Labels::from_answers` & Deduplizierung, danach Beispiel-Plugins/Fixtures und `wasmtime`-Features samt `NOTICE`.

## Tasks

- [x] AC-1 `probe()` mit `usize::MAX`/`PROBE_FUEL` aus `WasmFormatter` und `WasmClusterer` entfernen und durch statische Schnittstellenprüfung via `FormatterPre`/`ClustererPre` (`instantiate_pre`) ersetzen; Test in `crates/adapter-plugin/tests/host.rs` ergänzen.
- [x] AC-2 Gemeinsamen `build_linker` um `NonBlockingMonotonicClock` erweitern, sodass blockierendes WASI-Schlafen sofort abgelehnt wird; Schalter `b's'` in `plugins/embed-demo` ergänzen, Fixture neu bauen und in `crates/adapter-plugin/tests/embedding.rs` testen.
- [x] AC-3 `ready.store.data_mut().limiter.denied_memory = false` vor jedem `WasmEmbedder::embed`-Aufruf setzen; Schalter `b'm'` in `plugins/embed-demo` ergänzen, Fixture neu bauen und Regressionstest in `crates/adapter-plugin/tests/embedding.rs` schreiben.
- [x] AC-4 `StoreLimitsBuilder` um `table_elements`, `instances`, `memories` und `tables` erweitern; `MAX_PLUGIN_BYTES` in `compile()` und `MAX_MODEL_BYTES`-Prüfung in `crates/cli/src/lib.rs` (`select_embedder`) ergänzen und testen.
- [x] AC-5 `Labels::from_answers` in `crates/domain/src/cluster.rs` auf `HashSet` ($O(N)$) umstellen und testen; `WasmFormatter`, `WasmClusterer` und `WasmEmbedder` auf gemeinsames `compile()`/`build_linker()` und gecachtes `InstancePre` konsolidieren.
- [x] AC-6 CSV-Formula-Injection-Schutz in `plugins/export-csv/src/lib.rs` umsetzen, `crates/adapter-plugin/fixtures/export-csv.wasm` neu bauen und in `crates/adapter-plugin/tests/host.rs` testen.
- [x] AC-7 `wasmtime`- und `wasmtime-wasi`-Features in `Cargo.toml` ohne `cache`/`profiling`/`p1`/`p3` konfigurieren, `Cargo.lock` und `NOTICE` (`tools/third-party-list.py --write`) aktualisieren und Test in `crates/cli/tests/quality.rs` ergänzen.
- [x] AC-1 AC-2 AC-3 AC-4 AC-5 AC-6 AC-7 Gesamtprüfung ausführen: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --all-targets`, `sdd lint` und `sdd gate pre-merge`.
