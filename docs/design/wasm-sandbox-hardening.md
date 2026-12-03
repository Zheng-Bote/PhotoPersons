---
feature: wasm-sandbox-hardening
status: accepted
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - NOTICE
  - crates/adapter-plugin/**
  - crates/domain/**
  - crates/cli/**
  - plugins/export-csv/**
  - plugins/embed-demo/**
  - plugins/README.md
  - docs/prd/**
  - docs/design/**
  - docs/plans/**
  - docs/notes/**
---

# Tech Spec — Härtung der WASM-Plugin-Sandbox (`wasm-sandbox-hardening`)

Setzt das PRD `docs/prd/wasm-sandbox-hardening.md` um. Die Verfassung und ADR 0002 haben Vorrang; diese Tech Spec verändert weder `constitution.md` noch ADR 0002.

## Architektur

Keine neuen Ports, keine neuen Crates, keine Änderung der WIT-Verträge (`wit/*.wit`). Alle drei Plugin-Kategorien (`WasmFormatter`, `WasmClusterer`, `WasmEmbedder`) verwenden einen gemeinsamen Bauweg für Engine, Kompilierung, Linker und Store.

### Gemeinsamer Sandbox-Aufbau in `crates/adapter-plugin/src/lib.rs`

1. **Kompilierung mit Größenlimit (`compile`, AC-4 & AC-5):**
   - `pub const MAX_PLUGIN_BYTES: u64 = 128 * 1024 * 1024;` (128 MiB).
   - Vor `std::fs::read` prüft `compile()` die Dateimetadaten (`is_file()`, `len() <= MAX_PLUGIN_BYTES`) und lehnt übergroße Dateien oder Verzeichnisse mit `PluginError::Unreadable` ab.
2. **Statische Schnittstellenprüfung & gecachter Linker (`build_linker`, `InstancePre`, AC-1 & AC-5):**
   - `build_linker(engine)` registriert `wasmtime_wasi::p2::add_to_linker_sync` und überschreibt anschließend `wasi:clocks/monotonic-clock` gezielt über `allow_shadowing(true)`/`false` mit `NonBlockingMonotonicClock`.
   - `WasmFormatter::with_limits` erstellt `FormatterPre::new(linker.instantiate_pre(&component))` und speichert `pre: FormatterPre<State>`.
   - `WasmClusterer::with_limits` erstellt `cluster_wit::ClustererPre::new(linker.instantiate_pre(&component))` und speichert `pre: cluster_wit::ClustererPre<State>`.
   - Damit entfällt `probe()` (samt `PROBE_FUEL` und `usize::MAX`) vollständig: Bei `load()`/`with_limits()` wird kein Gast-Code ausgeführt und kein Gast-Speicher allokiert; fehlerhafte Schnittstellen werden statisch als `PluginError::ForeignInterface` erkannt.
3. **Verbot blockierender WASI-Sleeps (`NonBlockingMonotonicClock`, AC-2):**
   - Implementiert `wasmtime_wasi::p2::bindings::clocks::monotonic_clock::Host` für `WasiClocksCtxView<'_>` (über einen eigenen `HasData`-Wrapper `NonBlockingClocks`).
   - `now()` und `resolution()` delegieren unverändert an `WasiClocksCtx`.
   - `subscribe_duration(0)` und `subscribe_instant(when)` mit `when <= now()` liefern ein sofort bereites `Pollable` (damit nicht-blockierendes `poll(0)` von `wasi-libc` funktioniert).
   - Jedes `subscribe_duration(d > 0)` und `subscribe_instant(when > now())` liefert sofort `Err(wasmtime::format_err!("blockierendes Warten (wasi:clocks/monotonic-clock) ist in der Sandbox nicht erlaubt"))` und bricht den Gast-Aufruf ohne Schlafen ab.
4. **Vollständige `StoreLimits` & `denied_memory`-Reset (AC-3 & AC-4):**
   - `build_store` setzt neben `.memory_size(memory_bytes)`:
     - `.table_elements(MAX_TABLE_ELEMENTS)` (`100_000`),
     - `.instances(MAX_INSTANCES)` (`64`),
     - `.memories(MAX_MEMORIES)` (`16`),
     - `.tables(MAX_TABLES)` (`16`).
   - `WasmEmbedder::embed` setzt `ready.store.data_mut().limiter.denied_memory = false;` unmittelbar vor jedem `call_embed`.
   - `crates/cli/src/lib.rs` (`select_embedder`) prüft `plugins.embedding_model` vor `std::fs::read` gegen `photopersons_adapter_vision::MAX_MODEL_BYTES`.

## Schnittstellen

- **`crates/domain/src/cluster.rs` (`Labels::from_answers`, AC-5):** Prüft bekannte Gesichter über `HashSet<FaceId>` statt `points.contains(face)` — Laufzeit $O(N)$ bei identischer Fehlersemantik.
- **`plugins/export-csv/src/lib.rs` (AC-6):** `quote(value: &str)` prüft `value.starts_with(['=', '+', '-', '@', '\t', '\r'])` und stellt innerhalb der Anführungszeichen `'` voran (`"'=..."`), sodass Tabellenkalkulationen keine Formeln ausführen. Fixture `crates/adapter-plugin/fixtures/export-csv.wasm` wird neu gebaut.
- **`plugins/embed-demo/src/lib.rs` (Tests für AC-2 & AC-3):** Ergänzt um die dokumentierten Testschalter `b's'` (`std::thread::sleep(Duration::from_secs(60))` für AC-2) und `b'm'` (erster Aufruf versucht 128 MiB per `try_reserve_exact` zu allokieren und liefert `Err`; zweiter Aufruf dreht Endlosschleife für AC-3). Fixture `crates/adapter-plugin/fixtures/embed-demo.wasm` und `plugins/README.md` werden nachgeführt.
- **`Cargo.toml`, `Cargo.lock`, `NOTICE` (AC-7):**
  - `wasmtime = { version = "51", default-features = false, features = ["std", "runtime", "cranelift", "component-model", "async", "parallel-compilation", "backtrace"] }`
  - `wasmtime-wasi = { version = "51", default-features = false, features = ["p2"] }`
  - `python3 tools/third-party-list.py --write` aktualisiert `NOTICE`; der nicht mehr zutreffende Hinweis auf `ittapi` in `NOTICE` wird bereinigt.

## Datenmodell

Keine Änderungen am Datenbankschema (`SCHEMA_VERSION = 7`).

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `FormatterPre`/`ClustererPre` über `instantiate_pre` statt `probe()` mit `usize::MAX`/`PROBE_FUEL` | `crates/adapter-plugin/tests/host.rs`: `load_validates_interface_statically_without_unbounded_probe` |
| AC-2 | `NonBlockingMonotonicClock` im gemeinsamen `build_linker` | `crates/adapter-plugin/tests/embedding.rs`: `blocking_wasi_sleep_is_rejected_immediately` |
| AC-3 | `ready.store.data_mut().limiter.denied_memory = false` vor `call_embed` | `crates/adapter-plugin/tests/embedding.rs`: `denied_memory_is_reset_between_embed_calls` |
| AC-4 | `StoreLimitsBuilder` (`table_elements`, `instances`, `memories`, `tables`) + `MAX_PLUGIN_BYTES` + `MAX_MODEL_BYTES` in `select_embedder` | `crates/adapter-plugin/tests/host.rs`: `oversized_plugin_file_is_rejected_before_reading`; `crates/adapter-plugin/src/lib.rs`: `store_limits_enforce_resource_bounds` |
| AC-5 | `HashSet` in `Labels::from_answers`; gemeinsames `compile()`/`build_linker()` + gecachtes `InstancePre` | `crates/domain/src/cluster.rs`: `from_answers_scales_linearly_with_many_faces` |
| AC-6 | Formula-Injection-Schutz in `plugins/export-csv/src/lib.rs` + Rebuild Fixture | `crates/adapter-plugin/tests/host.rs`: `csv_export_neutralizes_formula_injection` |
| AC-7 | Minimal-Features für `wasmtime`/`wasmtime-wasi` in `Cargo.toml`, `Cargo.lock`, `NOTICE` | `crates/cli/tests/quality.rs`: `wasmtime_avoids_cache_and_profiling_crates` |

## Sicherheit

- Eliminierung von `usize::MAX` und `PROBE_FUEL` im Lade-Pfad verhindert OOM/CPU-DoS beim Laden nicht vertrauenswürdiger `.wasm`-Dateien.
- Verbot blockierender WASI-Monotonic-Clock-Subscriptions verhindert Fuel-freie Host-Thread-Blockaden.
- Vollständige `StoreLimits` + Datei-Größenlimits begrenzen Tabellen-, Instanz-, Speicher- und Datei-DoS.
- CSV-Formula-Injection-Schutz schützt nachgelagerte Tabellenkalkulationen gegen Schadformeln in Dateipfaden oder Personennamen.
- Abschalten von `wasmtime/cache` und `wasmtime/profiling` entfernt `option-ext` (MPL-2.0) und `ittapi` (GPL-2.0-only OR BSD-3-Clause) vollständig aus dem Abhängigkeitsgraphen.

## Offene Punkte

- **Wanduhrzeit-Timeout (Epoch-Interruption):** Bleibt bewusst außerhalb dieses Pakets; falls später gewünscht, erfordert dies einen eigenen ADR gemäß ADR 0002.
