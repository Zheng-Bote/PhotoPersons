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

# PRD — Plugin-Grenzen je Kategorie (`plugin-limits`)

## Problem

`[plugins] fuel` und `memory_mb` gelten für jeden Gast gleich. Das war richtig, solange alle
Kategorien dasselbe taten: ein Dokument hinein, eine Zeichenkette heraus.

Heute gibt es drei Kategorien mit Bedarfen, die Größenordnungen auseinanderliegen:

| Kategorie | Speicher | Rechenzeit |
|---|---|---|
| Export | Kilobytes | Millisekunden |
| Clustering | ~2 KB je Gesicht | Sekunden, quadratisch |
| Embedding | **über 1 GB** (ein Modell im Gast) | ~850 ms je Gesicht |

Gemessen am 2026-12-01: Ein Gast, der ArcFace unter tract ausführt, bricht bei 1030 MB ab und läuft
ab 1031 MB; er verbraucht 19,8 Mrd. Fuel für `load` und 29,2 Mrd. je `embed`.

Dazu ein Befund aus dem laufenden Betrieb: Eine zu kleine Speichergrenze wurde bisher als
**falsche Schnittstelle** gemeldet („spricht nicht die Schnittstelle … memory minimum size of 17
pages exceeds memory limits"). Wer die Zahl falsch setzt, bekam einen Hinweis auf ein ABI-Problem.

Die gemeinsame Grenze wird deshalb **immer von der anspruchsvollsten Kategorie regiert**:

- `memory_mb` steht seit #78 auf 1536, damit Embedding läuft. Ein Export-Plugin, das ein paar
  Kilobyte braucht, darf jetzt 1,5 GB belegen, bevor es gestoppt wird.
- `fuel` steht bei 100 Mio. und reicht für keine Inferenz — Faktor 290 zu klein. Eine gemeinsame
  Grenze, die für Inferenz reicht, lässt eine Endlosschleife in skalarer Arithmetik rund 32
  Sekunden laufen: Fuel je Millisekunde unterscheidet sich je Last um Faktor 22.

Der Schutz, den Verfassung Security 7 verlangt — „damit eine fehlerhafte Komponente den Prozess nicht
unbegrenzt bindet" — wird mit jeder weiteren Kategorie schwächer, wenn die Grenze gemeinsam bleibt.
Detektor und Metadaten stehen schon auf der Liste.

## Ziel

`[plugins.limits.<kategorie>]` setzt Grenzen je Kategorie; `[plugins] fuel` und `memory_mb` bleiben
der Rückfall. Jede Kategorie bekommt die Grenze, die sie braucht, und keine mehr. Eine bestehende
Konfiguration ohne den neuen Abschnitt verhält sich unverändert.

Entschieden in [ADR 0002](../../docs/adr/0002-grenzen-je-plugin-kategorie.md).

## Nutzer

- **Wer die Embedding-Kategorie einschaltet** und nicht raten will, welche Zahl sie braucht.
- **Wer ein Export-Plugin einschaltet** und sicher sein will, dass ein Fehler darin nicht 1,5 GB
  belegt, nur weil eine andere Kategorie es darf.
- **Wer einen Gast betreibt, der mehr braucht als vorgesehen** — er ändert eine Zeile, nicht die
  Grenze aller Kategorien.

## Umfang

- `[plugins.limits.export|clustering|embedding]` mit optionalen Feldern `fuel` und `memory_mb`.
- Auflösung „eigener Wert vor gemeinsamem" an **einer** Stelle: `Plugins::fuel_for(Category)` und
  `Plugins::memory_mb_for(Category)`.
- Alle drei Aufrufstellen im CLI benutzen die aufgelösten Werte.
- `photopersons.toml`: Embedding bekommt `fuel = 50000000000` und `memory_mb = 1536`; Export und
  Clustering bleiben beim gemeinsamen Rückfall.
- Validierung: jeder gesetzte Wert muss größer als null sein; die Prüfung erreicht jetzt auch
  `embedding` (heute überspringt sie die Kategorie).
- README: die drei Stellen, die die gemeinsame Grenze erklären, werden richtiggestellt.
- Tests je Kriterium.

## Nicht-Ziele

- **Keine Grenze in Wanduhrzeit.** Plattformabhängig; ein eigener ADR wäre nötig (ADR 0002,
  „Nicht entschieden").
- **Keine Änderung der Code-Vorgaben.** `Plugins::default()` bleibt bei 100 Mio. Fuel und 64 MB — der
  sichere Wert für alle, die keine Datei mitgeben (Verfassung, Security 7).
- **Keine automatische Ableitung** der Grenze aus Modellgröße, Dateigröße oder Kategorie. Gemessen
  ist gemessen; geraten wird nicht.
- **Kein neuer Port**, keine Änderung an `crates/domain` oder `crates/application`.
- **Keine Änderung an der Sandbox selbst.** Es bleibt bei einer `WasiCtx` ohne Verzeichnisse, ohne
  Umgebung, ohne Argumente; nur die zwei Zahlen unterscheiden sich je Kategorie.

## Akzeptanzkriterien

- **AC-1** Ist `[plugins.limits.<kategorie>]` gesetzt, benutzt diese Kategorie den Wert; sonst gilt
  der gemeinsame aus `[plugins]`.
- **AC-2** `fuel` und `memory_mb` sind je Kategorie unabhängig überschreibbar — ein gesetztes Feld
  gilt, das andere fällt auf den gemeinsamen Wert zurück.
- **AC-3** Ohne den Abschnitt `[plugins.limits]` verhält sich alles wie bisher; eine Konfiguration
  von vor diesem Feature lädt unverändert und ergibt dieselben Grenzen.
- **AC-4** Ein Wert von null in einer Kategorie ist ein Konfigurationsfehler, der Kategorie und Feld
  nennt.
- **AC-5** Die Validierung der Grenzen greift auch, wenn nur `[plugins] embedding` gesetzt ist.
- **AC-6** Die Meldung bei gerissener Grenze nennt die Grenze, die gerissen wurde, und ihren Wert.

## Abgleich mit der Verfassung

- **Security 7** (Grenzen für Plugins): Die Grenzen bleiben gesetzt und werden je Kategorie
  **enger**, nicht weiter. Ein Export-Plugin verliert 1,5 GB, die es nie gebraucht hat.
- **Architektur 7** (Konfiguration an einer Stelle validiert und typisiert): Die Auflösung liegt in
  `crates/infrastructure`, die Validierung prüft alle Kategorien.
- **Defaults sicher**: ohne Konfigurationsdatei bleibt es bei 100 Mio. Fuel und 64 MB.
- **Architektur 1, 2, 3, 5**: unberührt. Kein neuer Port, keine neue Abhängigkeit, dieselbe Sandbox.
- **Strikte Regel 5**: Tests je Kriterium, alle rot gesehen.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `cargo test --workspace --all-targets`, Clippy, `fmt --check` grün
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- ADR 0002 geschrieben, README nachgeführt
- Pull Request mit `Closes #79`
