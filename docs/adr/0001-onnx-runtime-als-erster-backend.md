---
status: proposed
date: 2026-11-28
supersedes: []
references:
  - constitution.md
---

# ADR 0001 — ONNX Runtime als erster Inferenz-Backend

## Kontext

Die Verfassung verlangt Detektoren, Embedding-Modelle und Laufzeit-Backends austauschbar (Architektur 3) und verbietet einkompilierte Gewichte (Architektur 4). Sie nennt ONNX Runtime, Candle und Tract als mögliche Backends, legt aber keinen ersten fest.

Die Randbedingungen für die erste Implementierung:

- **macOS ist die primäre Plattform.** Metal bevorzugt, CPU als Rückfall; Apple Silicon.
- **Linux muss ohne GPU vollständig nutzbar bleiben**, CUDA/ROCm/OpenVINO sind optional.
- **Rein lokal, kein Netzwerk im Betrieb.** Modelle liegen als Datei vor.
- **RetinaFace und ArcFace sind als ONNX verfügbar.** Das ist das Format, in dem es die Modelle tatsächlich gibt; eine Eigenimplementierung wäre ein Forschungsprojekt.
- **Ein Projekt, kein Forschungslabor.** Die erste Runtime soll die Modelle ausführen, die es gibt — nicht beweisen, dass eine eigene Laufzeit möglich wäre.

Damit stehen drei Wege offen:

- **ONNX Runtime (`ort`)** — ausgereift, Metal/CoreML und CPU aus einer Hand, volle ONNX-Abdeckung. Preis: `ort-sys` lädt beim Bauen vorgebaute Bibliotheken nach, das Bauen braucht also Netz; das Binary wird größer.
- **Candle** — reines Rust, Metal und CPU nativ, kein externer Runtime. Preis: RetinaFace/ArcFace müssten in Candle nachgebaut und die Gewichte nach safetensors konvertiert werden; ONNX-Unterstützung ist nur teilweise vorhanden. Das wäre ein eigenes Feature mit eigenem Risiko.
- **Tract** — volles ONNX in reinem Rust, kein Netz beim Bauen. Preis: nur CPU. Auf macOS wäre das ein Rückfall gegen „Metal bevorzugt“.

## Entscheidung

Der erste Inferenz-Backend ist **ONNX Runtime über das Crate `ort`**.

Das Projekt bindet dafür nichts an den Backend-Namen: `FaceDetector` und `FaceEmbedder` bleiben Ports, das Modell kommt aus der Konfiguration (`models.detector`, `models.embedding`), die Backendwahl aus `inference.backend`.

In der Umgebung geprüft (macOS aarch64, Rust 1.100):

- `ort` 2.0.0-rc.15 baut durch und linkt ONNX Runtime statisch; kein zusätzliches Dylib zur Laufzeit.
- `ort::environment::init()` läuft, `Session::builder` funktioniert, ein fehlendes Modell liefert einen typisierten Fehler statt eines Abbruchs.
- Das Bauen lädt etwa 30 MB nach; ohne Netz schlägt es fehl.

## Konsequenzen

**Positiv**

- Ein Backend für macOS (Metal/CoreML) und Linux (CPU), mit denselben ONNX-Dateien.
- Volle ONNX-Abdeckung: RetinaFace und ArcFace laufen ohne Konvertierung.
- Die Optionen CUDA, ROCm und OpenVINO sind über Execution Provider erreichbar, ohne den Code umzubauen.
- Gegen Candle und Tract bleibt die Entscheidung revidierbar: Der Port ist die Grenze, ein zweiter Adapter kann daneben entstehen.

**Negativ**

- **Das Bauen braucht Netz.** Das ist der ernsteste Preis. Ohne Netz schlägt `cargo build` fehl. Für reproduzierbare Builds in CI gehört ein Cache für den Download; für Lieferungen an Nutzer ohne Netz bleibt ein vorab gebautes Artefakt oder `ORT_LIB_LOCATION` auf eine lokale Kopie.
- Das Binary wächst um die Laufzeit.
- Eine zweite C++-Abhängigkeit im Baum, indirekt über `ort-sys`. Der Projektcode bleibt `unsafe`-frei.
- `ort` 2.0 ist eine Release Candidate; die API kann sich bis zum Final noch bewegen. Ein Update ist dann eine bewusste Änderung, kein stiller Sprung — die Version steht fest im `Cargo.lock`.

**Folgen für den Prozess**

- Ein Build ohne Netz ist kein unterstützter Fall und muss in der README stehen, damit niemand vergeblich sucht.
- Sollte ein zweiter Backend hinzukommen, entsteht dafür ein eigenes ADR mit Vergleichsmessungen; dieser hier beschreibt nur die erste Wahl.

**Status**

`proposed`. Das Entscheiden (`status: accepted`) ist laut `AGENTS.md` eine Aufgabe des Menschen, nicht des Agenten. Die Umsetzung folgt der Wahl, die im Issue getroffen wurde; dieser ADR hält sie fest.
