---
feature: embedding-plugin
status: archived
archive-after:
touches:
  - wit/**
  - crates/adapter-plugin/**
  - crates/cli/**
  - crates/infrastructure/**
  - plugins/**
  - photopersons.toml
  - README.md
  - docs/prd/**
  - docs/design/**
  - docs/notes/**
release: 0.1.4
---

# PRD — Embedding als Plugin-Kategorie (`embedding-plugin`)

## Problem

Das Plugin-System belegt zwei von fünf Kategorien: Export und Clustering. Embedding ist
nach dem Detektor die heißeste Stelle der Pipeline — 20 Gesichter aus 26 Fotos kosten
1,5 s mit CoreML und 2,7 s auf der CPU. Wer ein anderes Embedding-Modell oder eine andere
Laufzeit will, muss heute den Quelltext ändern und neu bauen. Die Verfassung nennt
Embedding ausdrücklich als Port und als Plugin-Kategorie.

Vor dem Entwurf stand eine Messung, die es vorher nicht gab
(`docs/notes/measurement-2026-12-01.md`):

| Variante | ms je Gesicht | Speicher |
|---|---|---|
| ort + CoreML (der Kern heute) | 75,6 | — |
| ort CPU (der Kern portabel) | 137,4 | — |
| tract nativ | ~512 | — |
| tract in wasm, mit SIMD | ~845 | > 1 GB |
| tract in wasm, ohne SIMD | ~3 747 | > 1 GB |

Der Gast rechnet richtig: derselbe Ausschnitt ergibt denselben Vektor wie der Kern
(Kosinusabstand −3 · 10⁻⁷, größte Einzelabweichung 4,7 · 10⁻⁵). Die Kategorie ist machbar —
sie ist rund sechsmal so teuer wie der portable Kernweg und braucht etwa dreißigmal so viel
Speicher wie die heutige Vorgabe. Beides ist der Preis der Kategorie, nicht ein Fehler, und
beides gehört in die Entscheidung des Betreibers, der das Plugin einschaltet.

**Warum die ABI einen Ausschnitt bekommt und kein Bild.** Zwei Gründe, beide gemessen oder
belegt:

1. **Ausrichtung ist Geometrie des Kerns.** `align.rs` bildet die fünf Landmarken auf die
   ArcFace-Vorlage ab. Gäbe man dem Plugin das Rohbild, müsste jedes Plugin diese Rechnung
   nachbauen — und zwei Umsetzungen derselben Geometrie ergeben Vektoren, die sich
   unterscheiden, ohne dass es jemand merkt. Der Fehler wäre nicht der Absturz, sondern die
   stille Abweichung.
2. **Dekodieren kostet 35 ms je Foto.** Beim eingebauten Weg wird das JPEG je Gesicht
   erneut dekodiert; bei drei Gesichtern sind das 105 ms für 52 ms Inferenz. Ein Plugin, das
   das Bild bekäme, würde diesen Fehler erben und zusätzlich einen Dekodierer mitbringen
   müssen. Der Ausschnitt ist 150 KB roh, 37 KB als Bytes — durch die Grenze kostet er
   0,007 ms.

## Ziel

`photopersons embed` kann das Verfahren über eine Komponente beziehen. Der Kern dekodiert
und richtet aus, der Gast rechnet; der Rest der Pipeline sieht keinen Unterschied. Ohne
Plugin bleibt es beim eingebauten ArcFace.

## Nutzer

- **Wer ein anderes Modell will** (kleiner, schneller, anderes Training), ohne den Kern zu
  forken.
- **Wer eine andere Laufzeit will** — etwa tract statt ONNX Runtime, wenn `ort` auf einer
  Plattform nicht baut.
- **Wer ein Verfahren ausprobieren will**, ohne es zu mergen: Ein Plugin ist eine Datei.

## Umfang

- `wit/embedder.wit` mit `load(model, settings) -> result<u32, string>` und
  `embed(crop) -> result<list<f32>, string>`.
- Kein neuer Port: `WasmEmbedder` erfüllt den vorhandenen `FaceEmbedder`.
- `[plugins] embedding` (Pfad zur Komponente) und `[plugins] embedding_model` (Gewichte,
  optional).
- Der Host dekodiert und richtet aus — mit demselben Code wie der eingebaute Adapter — und
  übergibt RGB-8-Bit, `size × size`.
- Der Host prüft Dimension, Endlichkeit und Nullvektor und normalisiert auf Länge eins. Die
  Domain-Zusage „Vektoren haben Länge eins" wird nicht vom Gast geglaubt.
- Prüfplugin `plugins/embed-demo/` als Fixture, Bautenzettel im `plugins/README.md`.
- README, Tech Spec, Tests je Kriterium.

## Nicht-Ziele

- **Der Gast dekodiert keine Bilder und richtet nichts aus.** Siehe Problem.
- **Kein einkompiliertes Modell.** Die Gewichte kommen zur Laufzeit aus der Konfiguration
  (Verfassung, Architektur 4).
- **Keine Änderung an `memory_mb = 64`.** Ein Gast, der ein Modell ausführt, braucht mehr und
  sagt es in seiner Konfiguration. Die Vorgabe bleibt für die Kategorien sicher, die kein
  Modell laden. Wer sie anhebt, hebt sie für alle Plugins an — das ist eine bewusste
  Entscheidung und steht in der README.
- **Kein Detektor-Plugin.** `ort` lässt sich nicht nach wasm übersetzen; der Detektor ist der
  Engpass und braucht eine eigene Machbarkeitsprüfung.
- **Kein Qualitätsversprechen.** Ein Plugin kann ein schlechteres Modell liefern. Geprüft
  wird die Form des Vektors, nicht seine Güte. Ein schlechtes Modell erkennt man an den
  Gruppen, nicht an einer Zahl im Log.
- **Keine Messstufe im Benchmark.** Die Zahlen dieser Kategorie stehen fest; eine Stufe im
  Gerüst brauchte einen echten Gast im Repo, und der ist 18 MB.

## Akzeptanzkriterien

- **AC-1** Ist `[plugins] embedding` gesetzt, bezieht `embed` seine Vektoren von der
  Komponente; ist es leer, vom eingebauten Verfahren. Eine konfigurierte, aber kaputte
  Komponente ist ein Fehler — kein stiller Rückfall.
- **AC-2** Der Gast erhält einen ausgerichteten Ausschnitt als RGB-8-Bit in der Kantenlänge
  aus `settings.size`.
- **AC-3** Ein Vektor, dessen Dimension von der angekündigten abweicht, wird abgelehnt; die
  Meldung nennt beide Zahlen.
- **AC-4** Ein Vektor, der nicht endlich ist oder dessen Länge null ist, wird abgelehnt.
- **AC-5** Der zurückgegebene Vektor wird auf Länge eins normalisiert; gespeichert wird die
  normierte Fassung.
- **AC-6** Meldet die Komponente einen Fehler oder überschreitet sie Fuel oder Speicher,
  bricht der Lauf mit einer Meldung ab, die das Plugin nennt.
- **AC-7** Scheitert `load`, ist das ein Fehler beim Start, nicht je Gesicht.

## Abgleich mit der Verfassung

- **Architektur 1 und 3**: `WasmEmbedder` ist ein Adapter und erfüllt den vorhandenen Port.
  Der Kern und die Anwendung bleiben unverändert.
- **Architektur 4**: Die Gewichte kommen aus der Konfiguration. Ein anderes Modell ist eine
  Konfigurationsänderung.
- **Architektur 5**: Erweiterung als WASI-Component unter Wasmtime, Schnittstelle in WIT.
- **Security 1**: kein Netzwerkzugriff.
- **Security 2 und 3**: Ein Ausschnitt ist biometrisches Material. Er verlässt den Prozess
  nicht, aber ein fremdes Plugin liest ihn. Das steht im README, nicht nur im PRD.
- **Security 6**: Der Gast bleibt in der Sandbox; keine Pfad- oder Kommandoübernahme.
- **Security 7**: Speicher- und Zeitgrenzen gelten auch hier.
- **Strikte Regel 8**: Das Plugin ist optional und ändert den Standardweg nicht. Die
  gemessenen Kosten stehen in der Notiz; sie sind der Preis der Kategorie.
- **Strikte Regel 5**: Benchmark-Tests — erfüllt durch `bench`; diese Kategorie fügt keine
  Stufe hinzu (siehe Nicht-Ziele).

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `cargo test --workspace --all-targets`, Clippy und `fmt --check` grün
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- README nachgeführt, Messnotiz um die Gästezahlen ergänzt
- Pull Request mit `Closes #75`
