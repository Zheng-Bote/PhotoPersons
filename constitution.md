---
status: active
---

# Verfassung — PhotoPersons

Diese Verfassung enthält die systemweiten, dauerhaften Regeln des Projekts. Feature-Inhalte (Anforderungen, Tasklisten, Planung) gehören in PRD, Tech Spec und Plan. Jede Änderung einer Regel verweist auf ein ADR unter `docs/adr`.

## Architektur/Layering

1. PhotoPersons folgt der Hexagonal Architecture mit den Schichten CLI → Application → Domain. Persistence, Vision, Plugin und Infrastructure sind Adapter; Abhängigkeiten zeigen ausschließlich nach innen. Der Domain-Kern kennt weder Datenbank, Dateisystem, Inferenz-Backend noch Plugin-Laufzeit.
2. Jede Schicht ist ein eigenes Crate im Cargo Workspace. Der Domain-Kern hängt an keiner Infrastruktur-Bibliothek; Zyklen zwischen Crates sind unzulässig.
3. Gesichtserkennung, Embedding-Erzeugung, Clustering und Metadaten werden über Traits (Ports) angesprochen. Detektoren, Embedding-Modelle und Laufzeit-Backends sind austauschbar: Ein Wechsel zwischen ONNX Runtime, Candle und Tract oder zwischen RetinaFace/SCRFD und ArcFace darf keine Änderung an Application- oder Domain-Code erfordern.
4. Modellgewichte werden nie einkompiliert, sondern zur Laufzeit aus der Konfiguration geladen. Ein neues Modell ist eine Konfigurationsänderung, keine Quellcodeänderung.
5. Erweiterungen laufen als WASI-Component-Model-Komponenten unter Wasmtime; alle Schnittstellen zwischen Kern und Plugins sind deklarativ in WIT definiert. Plugins erreichen den Kern nur über diese Schnittstellen und erhalten keine darüber hinausgehende Autorität.
6. Die einzige Datenbank ist SQLite. Embeddings werden persistent gespeichert und tragen die Kennung des erzeugenden Modells, damit ein Modellwechsel nachvollziehbar bleibt.
7. Konfiguration ist TOML, wird an genau einer Stelle validiert und typisiert an die Schichten gereicht. Defaults sind sicher: EXIF aus, rein lokale Ausführung.
8. Die Kommandooberfläche wird mit clap gebaut und enthält nur Argumentabbildung sowie Ausgabe, keine Fachlogik.

## Security

1. Der Betrieb braucht keinen Netzwerkzugriff: keine Cloud-Dienste, kein SaaS, keine Online-Konten, keine Telemetrie, kein Tracking. Abhängigkeiten, die im Betrieb Daten senden, sind unzulässig.
2. Face-Embeddings sind personenbezogene biometrische Daten. Sie verlassen das Gerät nicht, liegen ausschließlich in der lokalen SQLite-Datenbank und werden mit restriktiven Dateirechten (`0600`) angelegt.
3. Logs (`tracing`) enthalten weder Bildinhalte noch Embeddings noch Personennamen, solange diese nicht ausdrücklich für Debugging eingeschaltet wurden. Standardausgabe ist Text, JSON ist optional.
4. EXIF ist standardmäßig deaktiviert und nur über die Konfiguration einschaltbar. EXIF-Daten sind nie Voraussetzung für Erkennung oder Zuordnung; fehlende oder manipulierte EXIF-Daten dürfen kein Fehlverhalten auslösen.
5. Gelesen wird nur unter den vom Nutzer übergebenen Pfaden; Fotoquellen werden nie verändert. Geschrieben werden ausschließlich Datenbank, Konfiguration, Cache und ausdrücklich genannte Exportziele.
6. Bilder, Modelle und Plugins gelten als untrusted input: Dekodierung über gepflegte Bibliotheken, Plugin-Code nur innerhalb der WASI-Sandbox, keine Pfad- oder Kommandoübernahme aus Metadaten.
7. Plugins und Modelle laufen mit definierten Speicher- und Zeitlimits, damit eine fehlerhafte Komponente den Prozess nicht unbegrenzt bindet.
8. Keine Zugangsdaten, Schlüssel oder personenbezogenen Testdaten im Repository; Testbilder sind synthetisch oder nachweislich freigegeben.

## Strikte Regeln

1. Implementierung ausschließlich in Rust (Edition 2024); kein C++, kein Go. Fremdcode kommt nur als geprüfte Abhängigkeit oder als WASI-Plugin ins Projekt.
2. Crates setzen `#![forbid(unsafe_code)]`, wo es möglich ist. Jede Ausnahme braucht eine `// SAFETY:`-Begründung und Review.
3. Kein `todo!()`, `unimplemented!()`, Pseudocode oder leerer Stub in gemergtem Code.
4. Jedes Akzeptanzkriterium hat mindestens einen automatisierten Test. Der Test nennt sein Kriterium in der Zeile direkt darüber als Kommentar mit dem Präfix `AC-` und dem Feature-Slug.
5. Unit-, Integrations- und Benchmark-Tests sind Pflicht; Mindestabdeckung 80 %; `cargo test --workspace --all-targets` ist vor jedem Merge grün.
6. Issue zuerst, Arbeit auf `feature/<slug>`, Pull Request. Kein Commit auf dem Standard-Branch, kein Merge durch Agenten.
7. `sdd lint` ohne Befund und `sdd gate pre-merge` grün vor jedem Merge. Befunde werden behoben oder per ADR entschieden, nicht per Baseline stillgelegt.
8. Die Pipeline bleibt inkrementell, wiederaufsetzbar und batchfähig; eine Änderung darf den Durchsatz für Bestände über 100.000 Fotos nicht verschlechtern (Vergleich gegen die Benchmarks).
9. Lizenz MIT oder Apache-2.0; keine GPL-Abhängigkeiten und keine Abhängigkeit mit unklarer Lizenz.
10. macOS auf Apple Silicon (Metal, dann CPU) und Linux auf x86_64/aarch64 (CPU Pflicht, GPU optional) bleiben auch ohne GPU vollständig nutzbar.
