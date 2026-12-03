# Härtungs- und Qualitäts-Roadmap (Stand 2026-12-03)

Abgeleitet aus der Clean-Code-, Sicherheits- und Architektur-Analyse vom 2026-12-03.

## Reihenfolge & Priorität

**Priorität hat das CLI-Tool und die lokale Pipeline (Pakete 1–3); erst danach folgt die WASM-Plugin-Sandbox (Paket 4).**

Da `SDD-022` in `sdd gate pre-merge` jedes aktive PRD unter `docs/prd/` auf Testreferenzen prüft, wird immer **ein Feature je Branch** unter `docs/prd/`, `docs/design/` und `docs/plans/` aktiv geführt:

| Priorität | Feature-Slug | Fokus | Status |
|---|---|---|---|
| **1 (CLI)** | `cli-security-hardening` | `0600`-DB, Log-Datenschutz, Config-/Input-/NaN-Härtung, atomarer Export, ONNX-Grenzen | PRD, Tech Spec & Plan angelegt (`feature/cli-security-hardening`) |
| **2 (CLI)** | `cli-pipeline-correctness` | `detect`-Inkrementalität bei 0 Gesichtern, Batch-Scan & Summary-Fix, konfigurierbare Embedding-Dimension & Plugin-Modellname, 1×-Decode in `embed`, Anker-Cache | Vorbereitet unten (folgt nach Paket 1) |
| **3 (CLI)** | `cli-clean-code-ci` | Zerlegung `adapter-sqlite`/`config.rs`, toter Code, Test-Härtung (`arch.rs`, `quality.rs`, `arcface.rs`), CI (`cargo-audit`, 80 %-Coverage, `release.yml`, `pipefail`) | Vorbereitet unten (folgt nach Paket 2) |
| **4 (WASM)** | `wasm-sandbox-hardening` | `probe()`-Speicherlimit, Schutz gegen WASI-Clock/`poll`-Blockade, `denied_memory`-Reset, volle `StoreLimits`, `from_answers` $O(N)$, Host-Bereinigung, CSV-Export & `NOTICE` | Vorbereitet unten (folgt nach CLI-Paketen) |

---

## Paket 1 (aktiv): `cli-security-hardening`

Ausgearbeitet in:
- PRD: `docs/prd/cli-security-hardening.md`
- Tech Spec: `docs/design/cli-security-hardening.md`
- Plan & Tasks: `docs/plans/cli-security-hardening.md`

Vor Beginn der Code-Umsetzung: GitHub-Issue nach `.github/ISSUE_TEMPLATE/feature_spec.yml` mit Slug `cli-security-hardening` anlegen und im PR mit `Closes #<n>` verknüpfen.

---

## Paket 2 (CLI): `cli-pipeline-correctness`

### Problem & Ziel

Mehrere Funktions-, Inkrementalitäts- und Durchsatzfehler beeinträchtigen das CLI-Tool bei realen Beständen (> 100.000 Fotos) und beim Modellwechsel:

1. **Gesichtslose Fotos brechen `detect`-Inkrementalität:** `photos_without_faces` prüft nur `NOT EXISTS (SELECT 1 FROM faces ...)`. Fotos ohne Gesichter werden bei jedem `detect`-Lauf erneut dekodiert und inferiert.
2. **Doppelzählung & fehlende Wiederaufsetzbarkeit im Scan:** `ScanService` zählt `changed` vor dem Hashen (bei Hash-Fehler zusätzlich `failed` → verletzt `ScanSummary::is_consistent()`) und hasht erst alle Dateien im Speicher, bevor eine einzige Zeile in SQLite landet — und das ohne Batch-Transaktionen.
3. **Hartkodierte Embedding-Dimension (`512`) & Modellnamen-Bruch:** `domain::Embedding::new` lehnt jede Dimension != 512 ab, obwohl `[embedding] dimensions` konfigurierbar ist (Verfassung Architektur 4). `cluster` und `recognize` nutzen fest `config.models.embedding` statt dem aktiven Embedding-Plugin-Modellnamen; ONNX-Adapter speichern rohe CWD-abhängige Pfade als `ModelName`.
4. **Unnötige Mehrfacharbeit & Fehler-Fehlklassifikation:** `EmbedService` dekodiert ein Bild mit $k$ Gesichtern $k$-mal neu; `OnnxDetector` erzeugt pro Bild 16.800 Anker neu; `DetectService` und `EmbedService` mappen `VisionError::ModelUnavailable` auf `StorageError::Unavailable`; `PersonError::UnknownPerson` ist tot.

### Geplante `touches`

- `crates/domain/**`
- `crates/application/**`
- `crates/adapter-sqlite/**`
- `crates/adapter-persistence/**`
- `crates/adapter-scan/**`
- `crates/adapter-vision/**`
- `crates/cli/**`

### Akzeptanzkriterien

- **AC-1** SQLite-Schema v7 führt `photo_detections(photo_id, model, scanned_at)` ein (verlustfreie Migration von v6); ein Foto mit 0 erkannten Gesichtern wird beim zweiten `detect`-Lauf übersprungen.
- **AC-2** `ScanSummary::is_consistent()` gilt auch dann, wenn das Hashen einer geänderten Datei scheitert (`changed` wird erst nach erfolgreichem Hash gezählt).
- **AC-3** `ScanService` verarbeitet Kandidaten in Chunks (z. B. 256 Dateien) und schreibt jeden Chunk in einer SQLite-Batch-Transaktion, sodass ein Abbruch bisherigen Fortschritt bewahrt und der Durchsatz für 100.000 Fotos nicht abfällt; `is_hidden` nutzt `entry.file_type().is_dir()`.
- **AC-4** `Embedding` akzeptiert beliebige positive Dimensionen (nicht fest 512); `cosine_distance` prüft gleiche Dimension und der Store/Embedder prüft gegen das konfigurierte `embedding.dimensions`.
- **AC-5** `photopersons cluster` und `photopersons recognize` lösen den effektiven Embedding-Modellnamen über dieselbe zentrale Hilfsfunktion auf wie `embed` (inkl. `[plugins] embedding` / `embedding_model`), sodass alle drei Befehle konsistent auf demselben Modell arbeiten.
- **AC-6** `EmbedService` dekodiert jedes Foto genau einmal — unabhängig von der Anzahl der Gesichter auf dem Foto (neuer Batch-/Decoded-Pfad am `FaceEmbedder`-Port oder `embed_batch`); `OnnxDetector` berechnet Anker genau einmal beim Laden statt je Bild.
- **AC-7** `DetectError` und `EmbedError` führen eine eigene `Vision(VisionError)`-Variante statt `StorageError::Unavailable`; `PersonService::rename`/`merge` liefern bei fehlender Person `PersonError::UnknownPerson`; `recognize` nutzt eine `HashMap` statt linearem `Vec::find`.

### Geplante Tasks (`docs/plans/cli-pipeline-correctness.md`)

- [ ] AC-1 Schema-Migration v6 → v7 (`photo_detections`) in `adapter-sqlite` und `InMemoryPhotoRepository` testen und umsetzen; `photos_without_faces` und `save_faces` anpassen.
- [ ] AC-2 Test für fehlgeschlagenes Re-Hashing einer geänderten Datei in `application/tests/scan.rs` ergänzen und `summary.changed` erst im `Hashed`-Zweig zählen.
- [ ] AC-3 Batch-Port (`save_scan_batch` o. ä.) in `domain`/`adapter-sqlite` und Chunk-Schleife in `ScanService` umsetzen; `is_hidden` in `adapter-scan` auf `entry.file_type().is_dir()` umstellen; Benchmark-Durchsatz gegen `crates/bench` prüfen.
- [ ] AC-4 `Embedding::new` von festem `512` auf generische Dimension > 0 umstellen; Dimensionsprüfung beim Vergleich und beim Laden/Speichern testen.
- [ ] AC-5 Zentrale `effective_embedding_model(config)`-Auflösung in `crates/cli` einführen und für `embed`, `cluster` und `recognize` nutzen (inkl. Test mit konfiguriertem Embedding-Plugin).
- [ ] AC-6 `FaceEmbedder::embed_many` (oder Default-Methode mit Override in `ArcFaceEmbedder`) ergänzen, damit `EmbedService` jedes Foto nur einmal dekodiert; Anker in `OnnxDetector` als Feld cachen.
- [ ] AC-7 `DetectError::Vision`, `EmbedError::Vision` und `StorageError::NotFound` → `PersonError::UnknownPerson` verdrahten; `domain::recognize` auf `HashMap<PersonId, (FaceId, f32)>` umstellen; alle Gates grün prüfen.

### Nicht-Ziele

- Keine Änderung der Clustering-Verfahren (DBSCAN/HDBSCAN bleiben $O(N^2)$ ohne ANN-Index).
- Keine Änderungen an der WASI-Sandbox (Paket 4).

---

## Paket 3 (CLI & Infrastruktur): `cli-clean-code-ci`

### Problem & Ziel

Mehrere Dateien sind stark angewachsen (`adapter-sqlite/src/lib.rs`: 2.223 Zeilen mit drei eingestreuten Testmodulen; `config.rs`: 1.243 Zeilen), es gibt toten Code, einen irreführenden Test (`wrong_crop_size_is_rejected`), Lücken in `arch.rs`/`quality.rs` sowie fehlende CI-Absicherungen (Coverage-Gate 80 % aus Verfassung Strikte Regel 5, `cargo-audit`/`cargo-deny`, `pipefail` in `package.sh`, enge Workflow-Permissions).

### Geplante `touches`

- `crates/adapter-sqlite/**`
- `crates/infrastructure/**`
- `crates/adapter-vision/**`
- `crates/domain/**`
- `crates/application/**`
- `crates/cli/**`
- `tools/package.sh`
- `.github/workflows/**`

### Akzeptanzkriterien

- **AC-1** `crates/adapter-sqlite` ist sauber nach Domänen/Ports in Submodule zerlegt (`migrations`, `photos`, `faces`, `embeddings`, `clusters`, `persons`, `recognition`, `export`), ohne Testmodule zwischen produktiven `impl`-Blöcken und ohne stilles `.unwrap_or(0)` bei ID-Konvertierungen.
- **AC-2** Toter Code und Schein-Abhängigkeiten sind bereinigt: `cli::report()` nutzt `photopersons-adapter-persistence` nicht mehr als Laufzeit-Abhängigkeit; `PhotoPath`/`PhotoRecord` sind entweder in den Ports genutzt oder entfernt; doppelte Hilfsfunktionen (`extension`, `temp_file` in `config.rs`) und redundante `clone()`/`if`-Blöcke sind entfernt; veraltete Kommentare (`layering.rs`, BGR-Kommentar in `preprocess.rs`) sind korrigiert.
- **AC-3** `arcface::tests::wrong_crop_size_is_rejected` prüft tatsächlich die Ablehnung eines falsch dimensionierten Ausschnitts (oder eines echten Fehlers vor Inferenz); `crates/domain/tests/arch.rs` prüft transitive Abhängigkeiten (ohne `--depth 1`) und alle Workspace-Layer inkl. `adapter-plugin` und `bench`.
- **AC-4** `crates/cli/tests/quality.rs` parst `cargo metadata` mit `serde_json` statt String-Suche und meldet sowohl GPL-only-Abhängigkeiten als auch Pakete mit fehlender/unklarer Lizenz (`license: null`).
- **AC-5** `tools/package.sh` läuft mit `set -euo pipefail` und sauberer Argumentprüfung (fehlendes Optionsargument liefert klare Fehlermeldung via `die`).
- **AC-6** `.github/workflows/release.yml` setzt `permissions: contents: read` auf Workflow-Ebene und `contents: write` nur im `publish`-Job, pinnt Actions auf Commit-SHAs und behebt die fragile `SHA256SUMS`-Prüfung/Extraktion.
- **AC-7** `.github/workflows/sdd.yml` misst Testabdeckung gegen das 80 %-Ziel (Verfassung Strikte Regel 5) und prüft Abhängigkeiten auf bekannte Sicherheitslücken (`cargo-audit` / `cargo-deny`).

### Geplante Tasks (`docs/plans/cli-clean-code-ci.md`)

- [ ] AC-1 `crates/adapter-sqlite/src/lib.rs` in fokussierte Submodule aufteilen; ID-Konvertierungen (`i64 ↔ u64`) über eine zentrale, fehlerprüfende Hilfsfunktion absichern.
- [ ] AC-2 `photopersons-adapter-persistence` aus `[dependencies]` von `crates/cli/Cargo.toml` entfernen (`cli::report()` ohne Dummy-Repo); `extension()` konsolidieren; `config.rs`-Tests auf `tempfile` umstellen; toten Code und Kommentar-Fehler bereinigen.
- [ ] AC-3 `wrong_crop_size_is_rejected` in `adapter-vision/src/arcface.rs` zu echtem Negativtest umbauen; `crates/domain/tests/arch.rs` auf transitive Prüfung und vollständige Layer-Liste erweitern.
- [ ] AC-4 `declared_licenses` in `crates/cli/tests/quality.rs` auf `serde_json` umstellen und Prüfung auf `license: null` ergänzen.
- [ ] AC-5 `tools/package.sh` um `set -o pipefail` und Argument-Grenzen ergänzen; Test in `crates/cli/tests/packaging.rs` erweitern.
- [ ] AC-6 `.github/workflows/release.yml` härten (Job-scoped `permissions`, SHA-Pinning, robuste `SHA256SUMS`-Auswertung, keine direkte `${{ ... }}`-Shell-Interpolation).
- [ ] AC-7 `.github/workflows/sdd.yml` um Coverage-Messung (≥ 80 %) und `cargo-audit` ergänzen; alle Checks grün prüfen.

---

## Paket 4 (WASM — nach den CLI-Paketen): `wasm-sandbox-hardening`

### Problem & Ziel

Erst nach dem CLI-Tool wird die WASI-Plugin-Sandbox (`crates/adapter-plugin` und Beispiel-Plugins) gegen DoS-, Speicher-, Zeit- und Performance-Lücken gehärtet (Verfassung Security 6, 7 & Architektur 5):

1. **`probe()` ohne Speicherlimit:** `WasmFormatter::probe` und `WasmClusterer::probe` instanziieren untrusted `.wasm` mit `memory_bytes = usize::MAX` und `PROBE_FUEL = 10_000_000_000` (OOM-Bypass vor dem ersten Aufruf).
2. **Fuel-Umgehung via WASI-Clock/`poll`:** `WasiCtxBuilder::new().build()` erlaubt blockierendes `poll`/Sleep mit 0 Fuel-Verbrauch. *(Hinweis zu ADR 0002: Wanduhrzeit-Grenzen erfordern einen eigenen ADR; das Verhindern von Host-Thread-Blockaden in WASI bleibt davon unberührt bzw. wird über einen neuen ADR 0003 entschieden, falls Epoch-Interruption mit Wanduhrzeit gewünscht ist.)*
3. **Stateful `WasmEmbedder`-Bug & unvollständige Limits:** `denied_memory` wird zwischen Aufrufen nie zurückgesetzt; `StoreLimitsBuilder` begrenzt nur `memory_size`, nicht `table_elements`/`instances`/`memories`/`tables`; `.wasm`- und Modell-Dateien werden ohne Größenlimit eingelesen.
4. **Performance, Duplikation & Compliance:** `Labels::from_answers` ist $O(N^2)$ (`points.contains`); `compile()` und `Linker` sind dupliziert bzw. werden pro Aufruf neu erzeugt; `plugins/export-csv` fehlt CSV-Formula-Injection-Schutz; `wasmtime`-Cache-Feature zieht `option-ext` (MPL-2.0) hinein (Prüfung gegen Verfassung Strikte Regel 9 & `NOTICE`).

### Geplante `touches`

- `crates/adapter-plugin/**`
- `crates/domain/**`
- `crates/cli/**`
- `plugins/export-csv/**`
- `Cargo.toml`
- `Cargo.lock`
- `NOTICE`
- ggf. `docs/adr/0003-*.md` (falls Wanduhrzeit-/Epoch-Timeout entschieden wird)

### Akzeptanzkriterien

- **AC-1** `WasmFormatter::probe` und `WasmClusterer::probe` instanziieren Komponenten mit dem konfigurierten `memory_bytes`-Limit (nie `usize::MAX`) und einem engen Probe-Fuel-Budget; ein Plugin mit übergroßem Initial-Memory schlägt beim Laden mit klarer Speicherlimit-Meldung fehl.
- **AC-2** Ein Plugin, das über WASI-`poll`/Clock schlafen will, kann den Host-Thread nicht unbegrenzt blockieren (entweder durch Unterbinden blockierender WASI-Polls/Clocks oder nach ADR 0003 via Wasmtime-Epoch-Interruption).
- **AC-3** `WasmEmbedder::embed` setzt `limiter.denied_memory` vor jedem Aufruf zurück; ein früherer Speicherfehler verfälscht keine spätere Fehlerklassifikation.
- **AC-4** `build_store` begrenzt neben `memory_size` auch `table_elements`, `instances`, `memories` und `tables`; `.wasm`-Dateien werden nur bis zu einer definierten Größenobergrenze eingelesen.
- **AC-5** `Labels::from_answers` prüft unbekannte Gesichter in $O(N)$ (`HashSet`) statt $O(N^2)$ (`slice::contains`); `WasmFormatter`, `WasmClusterer` und `WasmEmbedder` nutzen gemeinsames `compile()` und wiederverwendete `Linker`.
- **AC-6** `plugins/export-csv` entschärft führende Formelzeichen (`=`, `+`, `-`, `@`, `\t`, `\r`) beim CSV-Quoting (Test gegen CSV-Formula-Injection).
- **AC-7** Prüfung der `wasmtime`-Default-Features (`cache` abschalten, falls ungenutzt, um `option-ext`/MPL-2.0 aus dem Graph zu entfernen) — oder explizite Dokumentation in `NOTICE` analog `r-efi`/`ittapi`.

### Geplante Tasks (`docs/plans/wasm-sandbox-hardening.md`)

- [ ] AC-1 Test mit WASM-Komponente, die beim Instanziieren das Speicherlimit überschreitet; `probe()` in `WasmFormatter` und `WasmClusterer` auf `self.memory_bytes` und enges Probe-Fuel umstellen.
- [ ] AC-2 Gegenprobe-Plugin/Test für WASI-Sleep/`poll` ergänzen; Host-Blockade in `WasiCtx`/Linker schließen (bzw. ADR 0003 für Epoch-Wall-Clock-Limit vorschlagen und vom Betreiber entscheiden lassen).
- [ ] AC-3 Regressionstest für `WasmEmbedder` nach Speicherablehnung + nachfolgendem Fuel-/Fehler-Abbruch schreiben; `denied_memory = false` vor jedem `call_embed` setzen.
- [ ] AC-4 `StoreLimitsBuilder` um `table_elements`, `instances`, `memories`, `tables` sowie `MAX_PLUGIN_BYTES` in `compile()` ergänzen und testen.
- [ ] AC-5 `Labels::from_answers` in `crates/domain/src/cluster.rs` auf `HashSet` umstellen (inkl. Laufzeit-/Korrektheitstest); `WasmFormatter`/`WasmClusterer` auf gemeinsames `compile()` und gecachten `Linker` refaktorieren.
- [ ] AC-6 Formula-Injection-Schutz in `plugins/export-csv/src/lib.rs` umsetzen, Fixture neu bauen und testen.
- [ ] AC-7 `wasmtime`-Feature-Set in `Cargo.toml` auf `cache`-Verzicht prüfen (`cargo tree -i option-ext`) und `NOTICE` via `tools/third-party-list.py --write` nachführen.
