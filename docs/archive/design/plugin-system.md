---
feature: plugin-system
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - sdd.config.yaml
  - .gitignore
  - docs/arc42.md
  - plugins/**
  - wit/**
---

# Tech Spec — Plugin-System mit WIT-Schnittstelle (`plugin-system`)

Setzt das PRD `docs/prd/plugin-system.md` um. Die Verfassung hat Vorrang; diese Tech Spec
darf sie präzisieren, nie lockern.

## Architektur

```text
crates/cli ──► application::ExportService ──► domain::ports::ExportFormatter
                                                        ▲
                     adapter-plugin::WasmFormatter ──────┘
                              │  wasmtime (Component Model)
                              ▼
                     plugin.wasm  (WIT: formatter/world)
```

Der Kern kennt nur den Port. Der JSON-Weg ist eine zweite Implementierung desselben Ports
und bleibt die Vorgabe — kein Sonderpfad, sondern zwei gleichrangige Formatter, von denen
einer zufällig der eingebaute ist.

**Warum ein Adapter und nicht in der CLI:** Das Laden einer Komponente, die Grenzen und die
Fehlerabbildung sind Infrastruktur. Läge es in der CLI, wäre der Kern nicht mehr ohne
Wasmtime zu prüfen — und die CLI enthielte Fachlogik (Architektur 8).

**Was in dieser Vorarbeit gemessen wurde** (nicht angenommen, alles ausprobiert):

| Frage | Befund |
|---|---|
| Lässt sich ein Gast bauen? | Ja, `cargo build --target wasm32-wasip2 --release`, Ergebnis 82 KB |
| Braucht der Gast WASI? | Ja: ein Gast mit `std` importiert `wasi:io/poll@0.2.12` |
| Genügt eine leere WASI? | Ja: `WasiCtx::builder().build()` ohne Verzeichnisse, Umgebung, Argumente |
| Wirkt ein Fuel-Limit? | Ja: `Config::consume_fuel(true)` + `set_fuel(10_000)` → `OutOfFuel` |
| Kann der Host typisiert aufrufen? | Ja: `wasmtime::component::bindgen!` erzeugt die Records aus dem WIT |
| Darf das WIT-Paket `export` heißen? | Nein, `export` ist ein Schlüsselwort → `photopersons:formatter@0.1.0` |

Der letzte Punkt ist ein Beispiel dafür, warum die Roadmap recht hatte: Ein ABI auf Papier
hätte einen Paketnamen enthalten, den der Übersetzer ablehnt.

## Schnittstellen

**WIT** (`wit/formatter.wit`):

```wit
package photopersons:formatter@0.1.0;

interface types {
  record photo { id: u64, paths: list<string> }
  record person { id: u64, name: string, faces: u32, photos: list<photo> }
  record document { version: u32, persons: list<person> }
}

world formatter {
  use types.{document};
  export format: func(document: document) -> result<string, string>;
}
```

Drei Entscheidungen darin:

- **`document` als Wert, nicht als Handle.** Ein Plugin bekommt keine Möglichkeit, weitere
  Daten nachzuladen; es sieht genau das, was der Export ohnehin ausgibt.
- **`result<string, string>`** — der Fehlertext kommt vom Plugin und wird dem Nutzer
  gezeigt. Ein Plugin, das nicht weiß, warum es scheitert, soll wenigstens sagen können,
  dass es scheitert.
- **`version` im Dokument** statt im WIT-Paket allein: Das Paket sagt, welche ABI spricht,
  `version` sagt, welche Form des Dokuments. Beide können sich unabhängig bewegen.

**Port** (`domain::ports`):

```text
trait ExportFormatter: Send + Sync {
    fn format(&self, document: &ExportDocument) -> Result<String, FormatError>;
}
```

`FormatError { Failed(String) }` in `domain::export`. Bewusst kein `StorageError`: Ein
Plugin, das nicht formatieren kann, ist kein Speicherproblem.

**Konfiguration** (achter Abschnitt wird zum neunten):

```toml
[plugins]
export = "/pfad/zu/export-csv.wasm"   # leer = eingebautes JSON
fuel = 100000000                       # Obergrenze gegen Endlosschleifen
memory_mb = 64                         # Speicher des Gasts
```

**CLI:** `photopersons export <ziel>` bleibt unverändert; die Wahl des Formatters kommt aus
der Konfiguration. Ein eigenes Argument (`--format-plugin`) wäre eine zweite Wahrheit neben
der Konfiguration.

## Sicherheit: was der Gast nicht kann

Der Host gibt dem Gast eine `WasiCtx` **ohne** alles:

| Fähigkeit | Zustand |
|---|---|
| Dateisystem | keine vorab geöffneten Verzeichnisse |
| Netz | kein Socket-Host verlinkt |
| Umgebung | keine Variablen |
| Argumente | keine |
| Uhr | keine Zusage; was `std` braucht, ist vorhanden, aber das Plugin darf sich nicht darauf verlassen |
| Speicher | `StoreLimits` aus `memory_mb` |
| Zeit | `fuel`; bei Erschöpfung `OutOfFuel` |

Der Import von `wasi:io/poll` ist unvermeidlich, solange der Gast `std` benutzt. Die
Fähigkeit ist trotzdem nicht vorhanden: Ohne verlinkten Socket-Host und ohne vorab geöffnete
Verzeichnisse gibt es keinen Weg nach draußen. AC-7 prüft das an einem Gast, der es
versucht — und zwar mit dem echten Fehler, nicht mit einem Erfolg und leerem Inhalt.

**Kein `unsafe` im eigenen Code.** Wasmtime enthält `unsafe`; das ist eine geprüfte
Abhängigkeit. `#![forbid(unsafe_code)]` bleibt für alle Projekt-Crates bestehen.

## Beispiel-Plugin und Fixture

`plugins/export-csv/` ist ein eigenes Crate **außerhalb des Workspace** (`[workspace]` in
seiner `Cargo.toml`), damit `cargo test` im Hauptprojekt nicht versucht, für
`wasm32-wasip2` zu bauen. Es enthält:

```text
plugins/export-csv/
    Cargo.toml
    src/lib.rs
    README.md      # wie man es baut und warum es so gebaut wird
```

Die gebaute Komponente liegt als Fixture unter
`crates/adapter-plugin/fixtures/export-csv.wasm`. Sie ist eingecheckt, weil Tests ohne
`wasm32-wasip2`-Target und ohne Netz laufen müssen; das WIT und der Quelltext liegen daneben,
damit nachvollziehbar ist, was im Binary steckt. Der Rebuild ist ein Befehl, im README
genannt.

**Zweite Fixture für AC-7:** ein Gast, der versucht, eine Datei zu öffnen. Er wird ebenfalls
geprüft eingecheckt; ohne ihn wäre „Plugin kann nicht auf das Dateisystem zugreifen" eine
Behauptung.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `WasmFormatter::load`, CLI wählt Formatter aus der Konfiguration | `plugin`: `valid_component_is_used`; `cli`: `export_with_plugin_writes_csv` (prüft beides: Plugin und JSON ohne Eintrag) |
| AC-2 | Prüfung: Datei lesbar → `Component::new` → Schnittstelle beim Laden | `plugin`: `missing_file_names_the_path`, `not_a_component_names_the_path`, `foreign_package_names_the_path`; `cli`: `missing_plugin_names_the_path` |
| AC-3 | Übersetzung `ExportDocument` → WIT-Records | `plugin`: `document_reaches_the_plugin` |
| AC-4 | `FormatError::Failed` → `ExportError`; CLI schreibt erst nach Erfolg | `plugin`: `plugin_error_is_passed_through`; `cli`: `export_with_failing_plugin_writes_nothing` |
| AC-5 | `set_fuel`, `OutOfFuel` → eigene Meldung mit Limit | `plugin`: `fuel_limit_stops_the_plugin` |
| AC-6 | `StoreLimits` → Trap → eigene Meldung mit Limit | `plugin`: `memory_limit_stops_the_plugin` |
| AC-7 | leere `WasiCtx`; Gast ohne Zugriff | `plugin`: `filesystem_access_fails` |
| AC-8 | Beispiel-Crate, CSV mit Kopfzeile; Fixture daraus | `plugin`: `example_plugin_writes_csv`, `rebuild_is_documented` |

## Datenmodell

Keine Schemaänderung. Der Export bleibt lesend.

## Offene Punkte

- **Wasmtime ist eine große Abhängigkeit** (~40 MB im Bau, mehr Kompilierzeit). Sie ist der
  Preis für die Verfassung, nicht eine Bequemlichkeit. `cargo tree` bleibt im
  Architekturtest geprüft: `adapter-plugin` darf nicht in `domain` oder `application`
  auftauchen.
- **Fuel kalibrieren.** Der Vorgabewert ist eine Obergrenze gegen Endlosschleifen, keine
  Laufzeitzusage. Ein sinnvoller Wert für echte Plugins ist eine Messung, keine Schätzung —
  deshalb steht er in der Konfiguration.
- **WIT-Versionierung.** `@0.1.0` im Paketnamen ist die ABI-Version. Ein Plugin mit anderer
  Version wird abgelehnt, mit dem erwarteten und dem gefundenen Namen in der Meldung.
- **Fixture aktuell halten.** Ein eingechecktes Binary kann veralten. Das README nennt den
  Rebuild-Befehl; ein Test prüft, dass die Fixture noch läuft — nicht, dass sie aus dem
  heutigen Quelltext stammt.
