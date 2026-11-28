---
feature: detector-accuracy
status: implemented
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - tools/**
---

# Tech Spec — Zuversichten und Farbkanäle im Detektor korrigieren (`detector-accuracy`)

Setzt das PRD `docs/prd/detector-accuracy.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Zwei neue Aufzählungstypen, die eine Eigenschaft des Modells beschreiben, und drei Stellen, an denen sie wirken:

```text
[detector] confidence, channel_order          (Konfiguration, TOML)
        │
        ▼
photopersons-infrastructure::config           Confidence, Channel
        │  Abbildung im CLI
        ▼
photopersons-adapter-vision                   ConfidenceMode, ChannelOrder
        ├── preprocess::prepare(...)          Kanaltausch vor dem Mittelwertabzug
        └── retinaface::decode(...)           Softmax oder Logits
```

Die Typen existieren doppelt: einmal in der Infrastruktur mit `serde`, einmal im Vision-Adapter ohne. Das ist Absicht — der Kern soll keine Serde-Abhängigkeit erben, nur weil die Konfiguration abbildbar sein muss. Die Abbildung ist ein `match` im CLI, an derselben Stelle, an der schon die Adapter gewählt werden.

## Schnittstellen

**Konfiguration** (`[detector]`, neue Felder):

```toml
[detector]
confidence = "softmax"   # softmax | logits
channel_order = "bgr"    # rgb | bgr
```

Default: `softmax`, `bgr`, `mean = [104, 117, 123]`, `std = [1, 1, 1]`, `size = 640`. Damit startet ein Aufruf ohne Konfigurationsdatei mit den Annahmen der Referenzfamilie (biubug6/RetinaFace, ResNet50 und mobilenet0.25).

**Vision-Adapter:**

| Typ | Bedeutung |
|---|---|
| `ConfidenceMode::Softmax` | Der zweite Wert je Anker ist die Wahrscheinlichkeit; wird unverändert übernommen. |
| `ConfidenceMode::Logits` | Der zweite Wert ist ein Logit; die Wahrscheinlichkeit folgt aus `sigmoid(face − background)`. |
| `ChannelOrder::Rgb` / `Bgr` | Reihenfolge der Kanäle im NCHW-Tensor. `Bgr` spiegelt die Kanäle, `Rgb` lässt sie. |

Beide sind Felder von `DetectorSettings`; `retinaface::decode` bekommt den Modus als Parameter, `preprocess::prepare` die Reihenfolge. Keine der beiden Funktionen hat einen versteckten Default.

## Datenmodell

Keine Änderung am Schema. Die Tabelle `faces` speichert weiterhin `confidence` als `REAL`; der Wert ist jetzt korrekt skaliert.

**Bestehende Einträge bleiben unverändert.** Ein Bestand, der mit dem falschen Modus gerechnet wurde, enthält Werte um 0,7 statt 0,99. Sie werden nicht migriert, weil sich die Herkunft nicht eindeutig rekonstruieren lässt: Wer die Fotos neu untersuchen will, entfernt die Einträge des Modells und lässt `detect` erneut laufen.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `retinaface::decode` verzweigt über `ConfidenceMode`; `ConfidenceMode::Softmax` liest `conf[i*2+1]` direkt, `Logits` rechnet `sigmoid(face − background)` | `retinaface::tests::{confidence_mode_decides_how_the_second_value_is_read, softmax_mode_passes_a_threshold_that_logits_mode_would_miss}`, `adapter-vision/tests/detect.rs::{softmax_output_is_read_as_probability, softmax_output_misread_as_logits_is_measurably_wrong}` |
| AC-2 | `ChannelOrder::source_channel` bildet den Zielkanal auf den Quellkanal ab; `prepare` liest den Pixel entsprechend | `adapter-vision/tests/detect.rs::channel_order_changes_the_tensor` |
| AC-3 | `Confidence` und `Channel` sind `#[serde(rename_all = "lowercase")]`; ein unbekannter Wert scheitert beim Parsen, `ConfigError::Parse` nennt Datei und Feld | `config::tests::unknown_detector_choice_names_file_and_field` |
| AC-4 | Defaults in `Detector::default` und `Config::default` | `config::tests::detector_defaults_match_the_reference_family` |
| AC-5 | `adapter-vision/tests/real-model.rs`, gesteuert über `PHOTOPERSONS_TEST_MODEL` und `PHOTOPERSONS_TEST_IMAGE`; ohne Variablen übersprungen | `real_model_reports_high_confidence` (ignoriert) |

## Sicherheit

- **Keine neuen Abhängigkeiten**, kein Netzwerkzugriff, kein `unsafe`.
- **Die Zuversichten werden genauer, nicht persönlicher:** gespeichert bleibt ein Skalar je Gesicht, kein Bildausschnitt.
- **Ein falscher Konfigurationswert ist ein Fehler, kein Rückfall.** Ein Tippfehler bei `confidence` bricht den Lauf mit einer Meldung ab, statt stillschweigend die falsche Formel zu benutzen. Das ist der Kern dieses Features: Der vorherige Fehler war unsichtbar, weil es keine Wahl gab und die Annahme im Code stand.

## Offene Punkte

- **Gespeicherte Altwerte sind nicht migriert.** Siehe Datenmodell. Für den Bestand aus der Erprobung heißt das: Einträge des Modells löschen und `detect` erneut laufen lassen.
- **Kein `auto`-Modus.** Eine Heuristik („wenn die beiden Werte je Anker auf 1 summieren, ist es Softmax“) wäre verführerisch, rät aber stillschweigend. Wenn sie kommt, dann als eigenes Feature mit Tests gegen mehrere Modellfamilien.
- **Kanalreihenfolge wirkt auf den Mittelwert.** `mean` wird in der Zielreihenfolge angewendet, nicht in RGB. Für `bgr` heißt das: `[104, 117, 123]` gilt für Blau, Grün, Rot — wie in der Referenzimplementierung. Wer `rgb` mit BGR-Mittelwerten kombiniert, bekommt ein falsches Ergebnis; die README sagt es.
- **Nur mit ResNet50 geprüft.** Die Wirkung der Kanalreihenfolge wurde auf 26 Fotos gemessen (Unterschied der höchsten Zuversicht rund 0,002). Für mobilenet0.25 ist sie nicht gemessen; dort könnte sie größer sein.
- **Der Test gegen echte Gewichte läuft nicht in der CI.** Er braucht eine 109-MB-Datei, die aus Lizenzgründen nicht ins Repository gehört (siehe NOTICE). CI prüft die Kette, nicht die Erkennungsleistung.
