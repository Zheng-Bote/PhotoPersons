# Feature-Roadmap

Reihenfolge der Features für PhotoPersons, abgeleitet aus `data/prompt.md`. Maßgeblich ist die Abhängigkeit der Daten, nicht die Sichtbarkeit des Ergebnisses: Jedes Feature verbraucht das Artefakt des vorherigen.

Die Liste ist kein Terminplan. Sie legt fest, was ohne Voraussetzung gar nicht sinnvoll gebaut werden kann.

## Reihenfolge

### 1. `workspace-scaffold` — Cargo Workspace und Schichtgrenzen

Ergebnis: Workspace mit einem Crate je Schicht (CLI, Application, Domain, Adapter für Persistence, Vision, Plugins, Infrastructure), Ports als Traits ohne Implementierung, typisierte TOML-Konfiguration, `tracing`-Aufbau, leeres CLI-Gerüst.

Voraussetzung: keine.

Warum zuerst: Ohne Crates greifen `thresholds.layers` und `touched_paths` in `sdd.config.yaml` nie, SDD-020/030 bleiben wirkungslos. Außerdem legt dieses Feature die Ports fest, an denen alle späteren Features hängen; nachträglich eingezogene Schichtgrenzen kosten ein Vielfaches.

### 2. `photo-scan` — rekursiver Scan und Bestandsaufnahme

Ergebnis: `photopersons scan <pfad>` findet Bilder der Pflichtformate, legt `photos` mit Pfad und SHA-256 an, erkennt Duplikate und ist wiederaufsetzbar. Inkrementell über Änderungszeit und Hash.

Voraussetzung: `workspace-scaffold` (Konfiguration, SQLite-Adapter, CLI).

Warum früh: Das erste Feature ohne Modellabhängigkeit und damit ohne Inferenzrisiko. Es liefert die Datenbasis für alles Weitere und trägt die Durchsatzzusage für über 100.000 Fotos zuerst — inklusive der Frage, wie HEIF/HEIC und EXIF-aus-by-default in der Praxis funktionieren.

### 3. `face-detection` — Bilddekodierung und Detektor-Port

Ergebnis: Gesichter werden im Bild gefunden und als `faces` mit Bildbereich persistiert. Detektor austauschbar (RetinaFace als Default, SCRFD als Alternative), Backend über Konfiguration.

Voraussetzung: `photo-scan` (Bilder und `photo_id`).

Warum früh: Hier liegt das größte technische Risiko des Projekts — ONNX Runtime beziehungsweise Candle auf macOS (Metal) und Linux (CPU) bauen und ausliefern. Ein Risiko gehört an den Anfang, nicht ans Ende einer Pipeline, die darauf wartet.

### 4. `face-embedding` — ArcFace und Embedding-Persistenz

Ergebnis: Je Gesicht ein 512-dimensionales Embedding, gespeichert mit Kennung des erzeugenden Modells. Batch-Inferenz und Caching.

Voraussetzung: `face-detection` (Bildbereiche), Detektor- und Backend-Ports.

Warum hier: Braucht die Gesichtsbereiche als Eingabe. Die Modellkennung am Embedding ist die Voraussetzung dafür, dass ein Modellwechsel später nachvollziehbar bleibt (Verfassung, Architektur 6).

### 5. `face-clustering` — Gruppierung ähnlicher Gesichter

Ergebnis: `photopersons cluster` gruppiert Embeddings (HDBSCAN und DBSCAN, optional agglomerativ) und zeigt Cluster mit ihren Fotos.

Voraussetzung: `face-embedding` (Vektoren), Persistenz.

Warum hier: Ohne Embeddings gibt es nichts zu clustern. Die Verfahrenswahl ist eine Qualitätsfrage und braucht echte Vektoren zum Messen.

### 6. `person-assignment` — Cluster zu Personen

Ergebnis: `photopersons assign-cluster <id> <name>`, `persons` und `clusters` als eigene Verwaltung, Umbenennen und Zusammenführen.

Voraussetzung: `face-clustering` (Cluster-IDs).

Warum hier: Benennt, was bereits gruppiert ist. Erst mit benannten Personen entsteht der Bestand, gegen den die Wiedererkennung laufen kann.

### 7. `face-recognition` — neue Fotos zuordnen

Ergebnis: `photopersons recognize <pfad>` ordnet neue Gesichter bekannten Personen zu, mit Schwellwert aus der Konfiguration und nachvollziehbarer Entscheidung je Zuordnung.

Voraussetzung: `person-assignment` (benannte Personen mit Embeddings).

Warum hier: Der eigentliche Nutzen des Werkzeugs, aber vollständig abhängig von allem davor. Ein Zuordnungs-Feature ohne benannte Referenzgruppe wäre nicht prüfbar.

### 8. `export` — Bestand ausgeben

Ergebnis: `photopersons export persons.json` (und weitere Formate) exportiert Personen mit ihren Fotos.

Voraussetzung: `person-assignment`; sinnvoll erst ab `face-recognition`.

Warum hier: Klein und unabhängig, aber erst lohnend, wenn es etwas zu exportieren gibt. Bewusst hinter die Erkennung gelegt, weil der Export sonst zweimal angefasst wird.

### 9. `plugin-system` — WASI-Component-Model unter Wasmtime

Ergebnis: Detektor, Embedding, Clustering, Metadaten und Export als ladbare Komponenten über WIT-Schnittstellen, mit Capability-Freigabe und Ressourcenlimits.

Voraussetzung: stabile Ports aus `workspace-scaffold`, mindestens ein in-process umgesetzter Port je Kategorie.

Warum nicht früher: Eine WIT-Schnittstelle, die vor der ersten echten Implementierung entworfen wird, beschreibt Wunschdenken. Erst wenn Detektor und Embedding in-process laufen, ist bekannt, welche Daten tatsächlich über die Grenze müssen. Die Verfassung verlangt Ports von Anfang an, nicht Plugins von Anfang an.

### 10. `packaging` — Homebrew, `.deb`, AppImage

Ergebnis: Installierbare Artefakte für Apple Silicon und Linux, reproduzierbar gebaut, inklusive Modellbezug.

Voraussetzung: eine nutzbare Pipeline (ab `face-recognition`).

Warum zuletzt: Paketierung fixiert, was ausgeliefert wird. Vorher festzulegen, wie Modelle mitkommen, wäre geraten statt entschieden.

## Was bewusst nicht in der Liste steht

- **GPU-Backends (CUDA, ROCm, OpenVINO, Metal-Optimierung).** Kommen als eigenes Feature, sobald die CPU-Pipeline steht und die Ports belegt sind. Die Verfassung verlangt, dass ohne GPU alles nutzbar bleibt; das ist mit der CPU-Pipeline erfüllt.
- **Perzeptueller Hash als Duplikaterkennung.** Optional laut `data/prompt.md`, gehört als Erweiterung zu `photo-scan`, nicht als eigenes Feature.
- **arc42-Dokumentation.** Wird je Release nachgeführt, nicht als Feature geplant.
