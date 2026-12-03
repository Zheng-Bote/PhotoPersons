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

# PRD — Härtung der WASM-Plugin-Sandbox (`wasm-sandbox-hardening`)

## Problem

Nach Abschluss der drei CLI-Härtungspakete (#85, #87, #89) verbleiben in der WASI-Plugin-Sandbox (`crates/adapter-plugin`), den Beispiel-Plugins (`plugins/export-csv`, `plugins/embed-demo`) und den `wasmtime`-Abhängigkeiten sieben klar benannte Sicherheits-, Stabilitäts- und Compliance-Lücken aus der Analyse vom 2026-12-03:

1. **Unbegrenzte Probe-Instanziierung beim Laden:** `WasmFormatter::probe` und `WasmClusterer::probe` instanziieren nicht vertrauenswürdige `.wasm`-Komponenten mit `memory_bytes = usize::MAX` und `PROBE_FUEL = 10_000_000_000`. Eine bösartige Komponente kann bereits beim Laden unbegrenzt Speicher belegen oder 10 Mrd. Fuel verbrennen.
2. **Fuel-Umgehung via WASI-Clock/`poll`:** `wasmtime_wasi::p2::add_to_linker_sync` erlaubt dem Gast blockierendes Warten über `wasi:clocks/monotonic-clock#subscribe-duration` / `subscribe-instant` (inkl. `Deadline::Never` bei sehr großen Werten). Ein Plugin kann den Host-Thread beliebig lange blockieren, ohne Fuel zu verbrauchen.
3. **Veralteter `denied_memory`-Zustand in `WasmEmbedder`:** Da `WasmEmbedder` einen `Store` über mehrere Aufrufe hinweg wiederverwendet, wird `limiter.denied_memory` zwischen zwei `embed`-Aufrufen nie zurückgesetzt. Ein früherer Speicherfehler verfälscht die Fehlerklassifikation nachfolgender Aufrufe (z. B. wird ein späteres Fuel-Limit fälschlich als Speicherlimit gemeldet).
4. **Unvollständige `StoreLimits` und unbegrenztes Datei-Einlesen:** `build_store` begrenzt nur `memory_size`, nicht aber `table_elements`, `instances`, `memories` und `tables`. Zudem lesen `compile()` (`.wasm`) und `select_embedder` (`plugins.embedding_model`) Dateien ohne Größenobergrenze in den Arbeitsspeicher.
5. **Quadratische Antwortprüfung & Host-Duplikation:** `Labels::from_answers` prüft unbekannte Gesichter mit `points.contains(face)` in $O(N^2)$ (bei 100.000 Gesichtern Milliarden Vergleiche). Im Plugin-Host sind `compile()` und `Linker`-Aufbau mehrfach dupliziert und werden je Aufruf neu konstruiert.
6. **CSV-Formula-Injection im Beispiel-Plugin:** `plugins/export-csv` zitiert Felder nur mit Anführungszeichen, entschärft aber keine führenden Formelzeichen (`=`, `+`, `-`, `@`, `\t`, `\r`) in Personennamen oder Dateipfaden.
7. **Unnötige `wasmtime`-Default-Features:** Die Standard-Features von `wasmtime` (`cache`, `profiling`) und `wasmtime-wasi` (`p1`, `p3`) ziehen ungenutzte Abhängigkeiten inkl. `option-ext` (MPL-2.0) und `ittapi` (GPL-2.0-only OR BSD-3-Clause) in `Cargo.lock`.

## Ziel

Die WASM-Plugin-Sandbox setzt alle Speicher-, Ressourcen-, Schnittstellen- und Blockadegrenzen lückenlos durch (Verfassung Security 6, 7 und Architektur 5), prüft Clustering-Antworten in $O(N)$, schützt den CSV-Export gegen Formula-Injection und bindet `wasmtime` ohne unnötige Features (`cache`/`profiling`).

## Nutzer

- **Betreiber lokaler Fotobestände:** Schutz vor OOM, unbegrenztem Blockieren durch fehlerhafte oder feindselige Plugins und CSV-Formula-Injection beim Export.
- **Entwickler & Compliance:** Schlankere, deduplizierte Plugin-Host-Implementierung und sauberer Abhängigkeitsbaum ohne `option-ext`/`ittapi`.

## Umfang

- Statische Schnittstellenprüfung (`InstancePre` / `FormatterPre` / `ClustererPre`) ohne Gast-Instanziierung mit `usize::MAX` beim Laden von `WasmFormatter` und `WasmClusterer`.
- Blockade-Schutz für `wasi:clocks/monotonic-clock` im gemeinsamen `Linker` (blockierendes Warten mit Dauer > 0 bzw. zukünftigem Zeitpunkt wird sofort abgelehnt; nicht-blockierendes Polling mit Dauer 0 bleibt möglich).
- Zurücksetzen von `limiter.denied_memory = false` vor jedem `WasmEmbedder::embed`-Aufruf.
- Vollständige `StoreLimits` (`memory_size`, `table_elements`, `instances`, `memories`, `tables`) sowie Datei-Größenlimits (`MAX_PLUGIN_BYTES` für `.wasm`, `MAX_MODEL_BYTES` für `plugins.embedding_model`).
- $O(N)$-Lookup via `HashSet` in `Labels::from_answers` und gemeinsame `compile()`/`build_linker()`-Hilfen samt gecachter `InstancePre` in `crates/adapter-plugin`.
- CSV-Formula-Injection-Schutz in `plugins/export-csv` samt neu gebauter Fixture `crates/adapter-plugin/fixtures/export-csv.wasm`.
- Bereinigung der `wasmtime`- und `wasmtime-wasi`-Features in `Cargo.toml` inkl. aktualisierter `Cargo.lock` und `NOTICE`.

## Nicht-Ziele

- **Keine Wanduhrzeit-Grenze (Epoch-Interruption):** ADR 0002 legt Fuel und Speicher als deterministische Grenzen fest und verlangt für Wanduhrzeit einen eigenen ADR. Dieses Paket schließt die konkrete WASI-Sleep/`poll`-Lücke, ohne ADR 0002 zu ändern.
- **Keine Änderung der WIT-Schnittstellen (`wit/*.wit`).**
- **Keine Änderung an `constitution.md`.**

## Akzeptanzkriterien

- **AC-1** `WasmFormatter` und `WasmClusterer` prüfen beim Laden die WIT-Schnittstelle statisch über `InstancePre` ohne Gast-Code auszuführen oder Gast-Speicher mit `usize::MAX` / `PROBE_FUEL` freizugeben; fremde ABIs werden weiterhin beim Laden abgelehnt, und beim Ausführen greift strikt das konfigurierte Speicher- und Fuel-Limit.
- **AC-2** Ein Plugin, das über `wasi:clocks/monotonic-clock` blockierend schlafen will (z. B. `std::thread::sleep`), wird sofort mit einer klaren Fehlermeldung abgebrochen, statt den Host-Thread ohne Fuel-Verbrauch zu blockieren.
- **AC-3** `WasmEmbedder::embed` setzt `limiter.denied_memory` vor jedem Aufruf auf `false`; ein fehlgeschlagener Speicherzugriff in einem früheren Aufruf verfälscht nicht die Fehlerklassifikation eines späteren Aufrufs (z. B. Fuel-Limit).
- **AC-4** `build_store` begrenzt neben `memory_size` auch `table_elements`, `instances`, `memories` und `tables`; `compile()` lehnt `.wasm`-Dateien oberhalb von `MAX_PLUGIN_BYTES` (und Nicht-Dateien) vor dem Einlesen ab, und `select_embedder` prüft `plugins.embedding_model` gegen `MAX_MODEL_BYTES`.
- **AC-5** `Labels::from_answers` prüft unbekannte Gesichter in $O(N)$ über ein `HashSet` statt $O(N^2)$ über `slice::contains`; `WasmFormatter`, `WasmClusterer` und `WasmEmbedder` teilen `compile()` und `build_linker()`, und `WasmFormatter`/`WasmClusterer` halten vorkompilierte `InstancePre` statt den `Linker` pro Aufruf neu zu bauen.
- **AC-6** `plugins/export-csv` (inkl. neu gebauter Fixture `crates/adapter-plugin/fixtures/export-csv.wasm`) entschärft führende Formelzeichen (`=`, `+`, `-`, `@`, `\t`, `\r`) beim CSV-Quoting mit vorangestelltem `'`, ohne normale Namen oder Pfade zu verändern.
- **AC-7** `wasmtime` und `wasmtime-wasi` nutzen in `Cargo.toml` `default-features = false` mit minimalem Feature-Set (ohne `cache`, `profiling`, `p1`, `p3`), sodass `option-ext` (MPL-2.0) und `ittapi` (GPL-2.0-only/BSD-3-Clause) nicht mehr in `Cargo.lock` enthalten sind und `NOTICE` aktuell ist.

## Abgleich mit der Verfassung

- **Architektur 5:** Alle Plugins bleiben streng auf ihre WIT-Schnittstelle begrenzt; gemeinsame Host-Infrastruktur verhindert abweichende Sandbox-Konfigurationen.
- **Security 6 & 7:** Ressourcenlimits (`StoreLimits`, Dateigrößenlimits, statische Probe, Verbot blockierender WASI-Sleeps) schließen DoS- und OOM-Vektoren; CSV-Formula-Injection-Schutz sichert Ausgaben.
- **Strikte Regeln 1, 2, 9:** Kein `unsafe`, kein `unwrap` auf externen Daten, Entfernung von `option-ext`/`ittapi` stärkt die Lizenz-Hygiene.
