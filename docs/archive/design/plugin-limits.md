---
feature: plugin-limits
status: archived
archive-after:
touches:
  - crates/infrastructure/**
  - crates/cli/**
  # Der Host wurde mitgeändert: AC-6 verlangt eine Meldung, die die gerissene
  # Grenze nennt, und die entstand beim Instanziieren im Adapter, nicht im CLI.
  - crates/adapter-plugin/**
  - photopersons.toml
  - README.md
  - docs/prd/**
  - docs/design/**
  - docs/notes/**
release: 0.1.4
---

# Tech Spec — Plugin-Grenzen je Kategorie (`plugin-limits`)

Setzt das PRD `docs/prd/plugin-limits.md` und [ADR 0002](../../docs/adr/0002-grenzen-je-plugin-kategorie.md)
um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Kein neuer Port, keine neue Abhängigkeit, dieselbe Sandbox. Geändert wird, **woher** die zwei Zahlen
kommen, die in `build_store` landen.

```text
photopersons.toml
   [plugins] fuel, memory_mb          ← Rückfall
   [plugins.limits.<kategorie>]       ← eigener Wert, optional
                │
                ▼
   Config::validate          prüft jeden gesetzten Wert > 0
                │
                ▼
   Plugins::fuel_for(Category)        ← Auflösung, eine Stelle
   Plugins::memory_mb_for(Category)
                │
                ├──► WasmFormatter::with_limits(Export)
                ├──► WasmClusterer::with_limits(Clustering)
                └──► WasmEmbedder  (EmbedSettings)
```

Die Auflösung liegt in `crates/infrastructure`, weil die Konfiguration dort typisiert wird
(Verfassung, Architektur 7). Der Host (`crates/adapter-plugin`) bekommt weiterhin nur Zahlen und
weiß nicht, woher sie stammen — genau wie er nicht weiß, welche Kategorie ihn aufruft.

**Eine Ausnahme, die erst ein echter Lauf zeigte.** `WasmEmbedder` ordnete einen Fehler beim
Instanziieren pauschal als `ForeignInterface` ein. Reißt der Gast dort seine **Speichergrenze**,
lautete die Meldung „spricht nicht die Schnittstelle …: memory minimum size of 17 pages exceeds
memory limits" — die richtige Ursache in einem Satz, der nach falschem ABI klingt. Damit AC-6 auch
für diesen Fall gilt, klassifiziert der Host den Fehler über den Store-Zustand, wie `WasmFormatter`
es seit `plugin-system` tut. Das ist der Grund, warum `crates/adapter-plugin/**` in `touches`
steht.

## Schnittstellen

```rust
/// Die Kategorien, für die eigene Grenzen gesetzt werden können.
pub enum Category { Export, Clustering, Embedding }

pub struct Limit {
    pub fuel: Option<u64>,
    pub memory_mb: Option<u64>,
}

pub struct Limits {
    pub export: Limit,
    pub clustering: Limit,
    pub embedding: Limit,
}

impl Plugins {
    pub fn fuel_for(&self, category: Category) -> u64;
    pub fn memory_mb_for(&self, category: Category) -> u64;
    pub fn any_configured(&self) -> bool;
}
```

`Option<u64>` statt eines Sentinel-Werts wie `0`: Eine Grenze von null ist fachlich keine Grenze,
und ein Sentinel wäre eine zweite Bedeutung derselben Zahl. `Option` sagt, was gemeint ist: „nicht
gesetzt" heißt „Rückfall".

## Konfiguration

```toml
[plugins]
fuel = 100000000          # Rückfall
memory_mb = 64            # Rückfall

[plugins.limits.embedding]
fuel = 50000000000
memory_mb = 1536
```

`serde(default, deny_unknown_fields)` gilt für alle drei neuen Typen; ein Tippfehler wie
`[plugins.limits.embeddings]` ist damit ein Fehler mit Feldnamen, keine stille Wirkungslosigkeit.
Das ist der Grund, warum die Kategorien feste Felder sind und keine freie Map: Eine Map würde
jeden Schlüssel annehmen.

## Auflösung

```rust
pub fn fuel_for(&self, category: Category) -> u64 {
    self.limits.get(category).fuel.unwrap_or(self.fuel)
}
```

Die Reihenfolge „eigener Wert vor gemeinsamem" steht an einer Stelle. Drei Aufrufstellen benutzen
sie; keine entscheidet selbst.

## Warum eine gemeinsame Grenze nicht reicht

Die Zahlen, die den ADR begründen, stehen in `docs/notes/measurement-2026-12-01.md`:

| Kategorie | Speicher | Fuel je Aufruf |
|---|---|---|
| Export | Kilobytes genügen | unter 100 Mio. |
| Clustering | ~2 KB je Gesicht | unter 100 Mio. bei 2 000 Gesichtern |
| Embedding | **1 031 MB** Untergrenze | **29,2 Mrd.** je `embed`, 19,8 Mrd. für `load` |

Eine gemeinsame Grenze muss die größte Zahl tragen und gibt sie damit allen. Seit #78 stand
`memory_mb` deshalb auf 1536 — und ein Export-Plugin durfte 1,5 GB belegen, obwohl es ein paar
Kilobyte braucht.

**Fuel ist zusätzlich nicht in Zeit umrechenbar.** Gemessen unterscheidet sich der Verbrauch je
Millisekunde um Faktor 22 (skalare Schleife 1,57 Mio., SIMD-Faltung 34,5 Mio.). Eine Grenze von
50 Mrd. lässt eine Endlosschleife in skalarer Arithmetik rund 32 Sekunden laufen; für die
Inferenz, die diese Zahl braucht, ist das der Preis. Eine gemeinsame Grenze kann diesen
Unterschied nicht ausdrücken — deshalb steht sie je Kategorie.

## Validierung

Neu geprüft wird:

1. Jedes gesetzte `fuel` und `memory_mb` einer Kategorie ist größer als null.
2. Die Grenzprüfung greift auch, wenn nur `[plugins] embedding` gesetzt ist.

Punkt 2 repariert einen Fehler aus `embedding-plugin`: Die Bedingung lautete
`export.is_empty() && clustering.is_empty()` und übersprang damit genau die Kategorie, die als
letzte dazukam. Eine Konfiguration mit nur einem Embedding-Plugin wurde ungeprüft geladen. Sie
lautet jetzt `!any_configured()`, und `any_configured` kennt alle drei Kategorien — eine vierte
Kategorie kann nicht wieder vergessen werden, ohne dass die Methode auffällt.

`ConfigError::Invalid.field` ist von `&'static str` auf `String` umgestellt: Der Feldname ist jetzt
`plugins.limits.embedding.fuel` statt `plugins.limits`. Ein zusammengesetzter Pfad ist mit
`&'static str` nicht darstellbar.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test (`crates/cli/tests/plugin_limits.rs`) |
|---|---|---|
| AC-1 | `fuel_for`/`memory_mb_for` mit Rückfall | `category_limit_wins_over_the_shared_one` |
| AC-2 | beide Felder unabhängig `Option` | `fields_fall_back_independently` |
| AC-3 | `Limits::default()` ist leer | `old_configuration_stays_valid` |
| AC-4 | Prüfung je Kategorie, Feldname im Fehler | `zero_limit_names_category_and_field` |
| AC-5 | `any_configured` kennt `embedding` | `validation_reaches_the_embedding_category` |
| AC-6 | aufgelöster Wert erreicht den Host | `error_names_the_resolved_limit`; `adapter-plugin`: `memory_limit_at_instantiation_names_the_limit` |

Alle sechs wurden gegen den Zustand vor ihrer Umsetzung rot gesehen.

**AC-6 prüft beide Richtungen:** Die Meldung enthält `4242` *und nicht* `100000000`. Ohne den
zweiten Teil wäre der Test grün, wenn das CLI den gemeinsamen Wert durchreichte und die Kategorie
ihn nur zufällig überschriebe.

**AC-6 hat zwei Tests, weil die Grenze an zwei Stellen reißen kann.** Beim Aufruf (Fuel, während
der Gast rechnet) und beim **Instanziieren** (Speicher, bevor er rechnet). Der zweite Fall wurde
erst durch einen echten Lauf gefunden: Eine zu kleine Speichergrenze meldete
`spricht nicht die Schnittstelle photopersons:embedder@0.1.0: memory minimum size of 17 pages
exceeds memory limits` — die richtige Ursache in einem Satz, der nach falschem ABI klingt.
`WasmEmbedder` ordnet einen Instanziierungsfehler jetzt über den Store-Zustand ein, wie es
`WasmFormatter` seit `plugin-system` tut; die Meldung lautet `Das Plugin <pfad> ist nicht bereit:
Speicherlimit von 1048576 Bytes überschritten`.

Ein zweiter Fund derselben Art: Die Meldungen nannten den Pfad doppelt (`Das Plugin X ist nicht
bereit: X hat …`), weil `failure_message` ihn enthält und `NotReady` ihn ebenfalls. Dafür gibt es
jetzt `limit_reason`, das nur den Grund liefert.

## Folgen für bestehende Konfigurationen

`[plugins] fuel` und `[plugins] memory_mb` behalten ihre Bedeutung als Rückfall. Wer eine Datei
von vor diesem Feature hat, bekommt unverändert dieselben Grenzen — AC-3 prüft das.

Die Werte in `photopersons.toml` ziehen um: `memory_mb` fällt von 1536 auf 64 zurück, und die
1536 stehen unter `[plugins.limits.embedding]`. Beides ist derselbe wirksame Wert für die
Embedding-Kategorie und ein anderer für die beiden anderen — das ist der Zweck.

Der Test aus #77 (`standard_config_has_room_for_a_guest_with_model`) prüft jetzt
`memory_mb_for(Category::Embedding)` statt des globalen Feldes. Er prüfte vorher eine Zahl, die es
in dieser Form nicht mehr gibt; die Aussage — „die Standard-Konfiguration trägt einen Gast mit
Modell" — bleibt dieselbe.

## Offene Punkte

- **Fuel bleibt eine Instruktionsgrenze.** Für Inferenz heißt das: 50 Mrd. sind nötig und erlauben
  zugleich lange Läufe, wenn ein Gast skalar rechnet. Eine Zeitgrenze wäre genauer und
  plattformabhängig — eigener ADR, in ADR 0002 als „nicht entschieden" vermerkt.
- **Die Werte sind gemessen, nicht abgeleitet.** Ein größeres Modell braucht mehr; die
  Konfiguration ist der Ort, an dem das steht.
- **Keine Grenze für „Anzahl Gäste".** Drei Kategorien, drei Komponenten, je eine Instanz. Mit
  Detektor und Metadaten wären es fünf; ob das je ein Problem wird, ist nicht absehbar.
