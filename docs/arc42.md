---
status: active
release: 0.1.2
---
<!--
Gliederung: arc42-Template 9.1, © Dr. Peter Hruschka, Dr. Gernot Starke und Mitwirkende, https://arc42.org
Lizenz: Creative Commons Attribution-ShareAlike 4.0 International (CC BY-SA 4.0), https://creativecommons.org/licenses/by-sa/4.0/
Geändert: deutsche Übersetzung der Gliederung, Hilfetexte gekürzt (SDD Studio, ADR 0006). Der Inhalt, den das Projekt einträgt, gehört dem Projekt.
-->

# Architekturdokumentation — PhotoPersons

Gliederung nach dem [arc42](https://arc42.org)-Template 9.1 (© Dr. Peter Hruschka,
Dr. Gernot Starke und Mitwirkende), lizenziert unter
[CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/); deutsche Fassung der
Gliederung. Stand **0.1.2** (2026-11-30). Nachgeführt je Release, nicht als Feature
geplant (`docs/notes/roadmap.md`).

Ranghöchstes Artefakt bleibt `constitution.md`. Wo diese Dokumentation ihr
widerspricht, gilt die Verfassung.

# Einführung und Ziele {#section-introduction-and-goals}

## Aufgabenstellung {#_requirements_overview}

PhotoPersons findet Gesichter in großen lokalen Fotobeständen, gruppiert sie, macht aus
Gruppen benannte Personen, ordnet neue Fotos zu und gibt den Bestand aus — als JSON
oder in einem Format, das ein Plugin liefert.
Vollständig lokal: keine Cloud, kein Konto, keine Telemetrie.

Dreizehn Features sind umgesetzt und archiviert, jedes mit PRD, Tech Spec und Tests je
Akzeptanzkriterium. Sieben davon bilden die Pipeline:

```text
scan → detect → embed → cluster → assign-cluster → persons → recognize → export
```

Dazu vier, die keinen eigenen Befehl haben: `workspace-scaffold` (Grundgerüst),
`detector-accuracy` und `clustering-fallback` (Korrekturen aus Messungen),
`release-build-fix` (Bau auf macOS). Das zwölfte ist `packaging`, das dreizehnte
`plugin-system` (Ausgabe-Plugins unter Wasmtime).

Details je Feature stehen im jeweiligen archivierten PRD; die Regeln in
`constitution.md`.

**Was das Werkzeug nicht ist:** keine Identifikation von Personen, die es nicht kennt,
keine biometrische Verifikation, kein Dienst. Es benennt Gruppen und ordnet zu, was der
Nutzer vorher ausdrücklich benannt hat.

## Qualitätsziele {#_quality_goals}

Nach Priorität:

1. **Lokal und offline.** Gesichtsvektoren sind biometrische Daten. Sie verlassen das
   Gerät nicht — nicht als Zusage, sondern als Eigenschaft ohne Netzwerkcode.
2. **Skalierung.** Ausgelegt auf über 100.000 Fotos, nicht auf Alben.
3. **Austauschbarkeit.** Detektor, Embedding-Modell und Backend sind Konfiguration,
   nicht Code.
4. **Nachvollziehbarkeit.** Jede Zuordnung ist begründet; keine stille Entscheidung,
   kein stiller Rückfall.
5. **Prüfbarkeit.** Jedes Akzeptanzkriterium hat einen Test, der es benennt.

## Stakeholder {#_stakeholders}

| Rolle | Erwartung |
|---|---|
| Menschen mit großem Fotobestand | Findet und benennt Personen, ohne Fotos hochzuladen |
| Betreiber | Ein Binary, eine Datenbank, keine Infrastruktur |
| Personen auf den Fotos | Ihr Name landet nicht an fremden Fotos; im Zweifel keine Zuordnung |
| Beitragende | Klare Schichtgrenzen, erzwungen statt vereinbart |
| Prüfende | Jede Entscheidung ist belegbar: Messung, Test oder benannte Annahme |

# Randbedingungen {#section-architecture-constraints}

**Technisch**

- Rust 2024; `#![forbid(unsafe_code)]` über `[workspace.lints.rust]`.
- macOS 13.4+ auf Apple Silicon, Linux x86_64/aarch64 (CPU Pflicht, GPU optional).
- SQLite als einzige Datenbank (`rusqlite`, `bundled`).
- ONNX Runtime als erster Inferenz-Backend (ADR 0001); Modelle zur Laufzeit geladen,
  nie einkompiliert.

**Organisatorisch**

- Spec-Driven Development: Idee → PRD → Tech Spec → Plan → Tests je Kriterium →
  Umsetzung → `sdd gate pre-merge` → Merge → Release → Archiv.
- Issue zuerst, Feature-Branch, Pull Request. Mergen entscheidet der Mensch.
- `sdd lint` ohne Befund vor jedem Merge; Befunde werden behoben, nicht baselined.

**Rechtlich**

- Lizenz MIT oder Apache-2.0; keine GPL-Abhängigkeit ohne permissive Alternative
  (geprüft in `crates/cli/tests/quality.rs`).
- Herkunft der Modelle in `NOTICE`; Gewichte nicht im Repository.

# Kontextabgrenzung {#section-context-and-scope}

## Fachlicher Kontext {#_business_context}

```mermaid
flowchart LR
    Nutzer["Nutzer"] -->|"Befehle, Pfade, Namen"| System["photopersons"]
    System -->|"liest"| Fotos["Fotobestand (Dateisystem)"]
    System -->|"schreibt"| DB["photopersons.db (0600)"]
    System -->|"liest"| Modelle["ONNX-Modelle"]
    System -->|"schreibt, nur auf Aufruf"| Export["Exportziel (JSON)"]
```

Es gibt **keine** externen Systeme zur Laufzeit. Kein Netzwerk, keine Dienste, keine
Konten — eine Zusage der Verfassung (Security 1), nicht nur ein Ist-Zustand.

## Technischer Kontext {#_technical_context}

| Schnittstelle | Richtung | Form |
|---|---|---|
| Kommandozeile | Eingabe | clap, zehn Unterbefehle |
| TOML-Konfiguration | Eingabe | acht Abschnitte, einmal validiert |
| SQLite | Ein-/Ausgabe | Schema-Version 6, Vorwärtsmigration |
| Export-JSON | Ausgabe | `version: 1`, deterministisch |
| Log (`tracing`) | Ausgabe | Text oder JSON auf `stderr` |

# Lösungsstrategie {#section-solution-strategy}

1. **Hexagonale Architektur, ein Crate je Schicht.** Abhängigkeiten zeigen nach innen,
   erzwungen durch `crates/domain/tests/arch.rs` — nicht durch Disziplin.
2. **Reine Funktionen für alles, was gerechnet wird.** Distanz, DBSCAN, HDBSCAN,
   Erkennungsentscheidung und Export-Sortierung hängen von Zahlen und Vektoren ab,
   nicht von Datenbank, Dateisystem oder Laufzeit. Damit sind Grenzfälle prüfbar, die im
   Betrieb niemand nachstellen kann.
3. **Ports statt Adapter-Aufrufe.** Elf Traits beschreiben, was der Kern braucht.
4. **Rauschen und Unbekanntes sind Ergebnisse.** Ein Gesicht ohne Gruppe bleibt ohne
   Gruppe, ein Gesicht ohne sichere Person bleibt ohne Person. Beides wird gezählt und
   gemeldet, nie in die nächstbeste Antwort gedrückt.
5. **Defaults sind sicher.** EXIF aus, Referenzen nur ausdrücklich zugeordneter
   Gesichter, kein Schreiben ohne ausdrückliches Ziel.

# Bausteinsicht {#section-building-block-view}

## Whitebox Gesamtsystem {#_whitebox_overall_system}

```mermaid
flowchart TD
    CLI["photopersons-cli<br/>Argumente, Ausgabe"]
    APP["photopersons-application<br/>7 Anwendungsfälle"]
    DOM["photopersons-domain<br/>Kern: Werte, Ports, Verfahren"]
    SQL["adapter-sqlite"]
    PLG["adapter-plugin<br/>Wasmtime"]
    VIS["adapter-vision"]
    SCN["adapter-scan"]
    PER["adapter-persistence"]
    INF["infrastructure<br/>Konfiguration, Logging"]

    CLI --> APP
    CLI --> INF
    CLI --> SQL
    CLI --> VIS
    CLI --> SCN
    APP --> DOM
    SQL --> DOM
    PLG --> DOM
    VIS --> DOM
    SCN --> DOM
    PER --> DOM
```

Der Kern hängt an keiner Infrastruktur-Bibliothek. Nur `photopersons-cli` wählt konkrete
Adapter — der einzige Ort, an dem die Außenwelt bekannt ist (Architektur 8).

## Ebene 2 {#_level_2}

| Crate | Verantwortung | Zeilen (mit Tests) |
|---|---|---|
| `domain` | Kennungen, Wertobjekte, Ports, reine Verfahren | 3.707 |
| `application` | scan, detect, embed, cluster, person, recognize, export | 3.529 |
| `adapter-vision` | ONNX Runtime, RetinaFace, ArcFace, Ausrichtung, Dekodierung | 2.904 |
| `cli` | Argumentabbildung und Ausgabe | 2.880 |
| `adapter-sqlite` | Schema, Migration, alle Speicher-Ports | 2.223 |
| `infrastructure` | TOML-Konfiguration, Validierung, `tracing` | 1.363 |
| `adapter-plugin` | Plugin-Host: lädt Komponenten beider Kategorien unter Wasmtime | 1.005 |
| `adapter-persistence` | In-Memory-Implementierung für Tests und Meldung | 375 |
| `adapter-scan` | Dateisystem als Bildquelle | 266 |

Zusammen 18.252 Zeilen in 58 Dateien (`git ls-files -co --exclude-standard 'crates/*.rs' | xargs cat | wc -l`).

Die Zahlen sind der Stand mit der zweiten Plugin-Kategorie; vorher waren es 17.250
Zeilen. Gezählt werden alle Rust-Dateien unter `crates/`, auch die noch nicht
eingecheckte `crates/adapter-plugin/tests/clustering.rs` — deshalb `-co`.

**Module im Kern**

| Modul | Inhalt |
|---|---|
| `ids` | `PhotoId`, `FaceId`, `PersonId`, `ClusterId` — typgetrennt, undurchsichtig |
| `photo`, `geometry`, `face` | Prüfsumme, Pfad, Gesichtsbereich, Landmarken |
| `embedding` | 512-dimensionale, normierte Vektoren mit Modellkennung |
| `cluster` | `cosine_distance`, `dbscan`, `hdbscan`, Rückfallentscheidung |
| `person` | `PersonName` (exakter Vergleich), `StoredPerson` |
| `recognition` | `recognize`, `Outcome`, `RecognitionSettings`, `ReferenceScope` |
| `export` | `ExportDocument` und die zugesagte Sortierung |
| `ports` | dreizehn Traits, jeweils mit Fehlervertrag |

**Die dreizehn Ports:** `PhotoRepository`, `PhotoSource`, `ImageLoader`, `FaceDetector`,
`FaceEmbedder`, `FaceStore`, `EmbeddingStore`, `ClusterStore`, `Clusterer`, `PersonStore`,
`RecognitionStore`, `ExportStore`, `ExportFormatter`.

Zwei Ports haben je zwei Implementierungen: `ExportFormatter` (eingebautes JSON oder
Ausgabe-Plugin) und `Clusterer` (die freien Funktionen `dbscan`/`hdbscan` im Kern oder
ein Gruppierungs-Plugin). Beide Paare sind gleichrangig; die Konfiguration entscheidet,
welche läuft. Der Port für die Gruppierung entstand erst mit der zweiten
Plugin-Kategorie — vorher rief der Anwendungsfall die Funktionen direkt auf.

# Laufzeitsicht {#section-runtime-view}

**Szene 1 — Erstlauf über einen Bestand**

```text
scan      → photos, photo_files        SHA-256, Duplikate, wiederaufsetzbar
detect    → faces                      RetinaFace, Landmarken
embed     → embeddings                 ArcFace, je Modell
cluster   → clusters, cluster_members  ersetzt die Gruppen des Modells
assign    → persons, person_faces      Name, dauerhafte Zugehörigkeit
```

**Szene 2 — neues Foto, bekannte Personen**

```text
scan → detect → embed → recognize
```

`recognize` liest nur Gesichter ohne Person, entscheidet je Gesicht und schreibt
`person_faces` mit `origin = 'recognized'`, `distance` und `reference_face_id`. Über der
Schwelle: nichts. Zwei Personen zu nah beieinander: nichts, aber im Log.

**Szene 3 — wiederholter Clusterlauf**

Die Stelle, an der die Architektur am meisten leisten muss: `cluster` löscht die Gruppen
eines Modells und legt sie neu an, SQLite vergibt `rowid` erneut. Deshalb sind Personen
und ihre Gesichter dauerhaft (`persons`, `person_faces`), die Zuordnung Gruppe → Person
flüchtig (`clusters.person_id`), und der Lauf meldet jede Person, deren Gesichter in
keiner Gruppe mehr liegen. Ein Name kann damit nicht an eine fremde Gruppe wandern.

**Fehlerverhalten.** Jede Schicht hat einen eigenen Fehlertyp. Textfehler fremder
Bibliotheken werden im Adapter verdichtet. Kein `expect` in Bibliothekspfaden.

# Verteilungssicht {#section-deployment-view}

## Infrastruktur Ebene 1 {#_infrastructure_level_1}

```mermaid
flowchart LR
    subgraph Rechner["Rechner des Nutzers"]
        BIN["photopersons<br/>mit ONNX Runtime"]
        DB[("photopersons.db<br/>SQLite, 0600, Schema 6")]
        M1["retinaface.onnx"]
        M2["arcface.onnx"]
        OUT["exportziel.json"]
        BIN --- DB
        BIN --- M1
        BIN --- M2
        BIN -.->|"nur auf Aufruf"| OUT
    end
```

Ein Binary, eine Datenbank, keine Dienste.

**Auslieferung.** Ein Tag `v*` löst `.github/workflows/release.yml` aus: je Plattform ein
Tarball, für Linux zusätzlich ein `.deb`, dazu eine `SHA256SUMS` und die
Homebrew-Formel mit passender Prüfsumme. Gebaut wird `tools/package.sh` — dasselbe
Werkzeug, das lokal läuft. AppImage ist **nicht** umgesetzt; Begründung im archivierten
PRD `packaging`.

Die Pakete enthalten das Programm, **nicht** die Modelle: Gewichte sind lizenzrechtlich
nicht frei weitergebbar und würden das Artefakt vervielfachen.

# Querschnittliche Konzepte {#section-concepts}

**Konfiguration.** TOML, acht Abschnitte (`database`, `models`, `inference`, `metadata`,
`clustering`, `recognition`, `embedding`, `detector`), alle optional. Validierung an genau
einer Stelle (`infrastructure::config`), danach typisiert weitergereicht. Unbekannte
Felder werden abgelehnt (`deny_unknown_fields`): Ein Tippfehler ist ein Fehler, kein
stiller Default.

**Persistenz und Migration.** `migrate` schreitet über `PRAGMA user_version` vorwärts, je
Version ein Block in einer Transaktion. Eine Datenbank mit höherer Version wird abgelehnt
statt halb gelesen. Keine Rückwärtsmigration.

```text
1 photos, photo_files
2 faces
3 landmarks, embeddings
4 clusters, cluster_members
5 persons, person_faces, clusters.person_id
6 person_faces.origin, distance, reference_face_id
```

**Datenschutz.** Vektoren, Bildbereiche und Bildinhalte verlassen das Gerät nicht. Logs
enthalten weder Bildinhalte noch Vektoren noch fremde Namen — bei Mehrdeutigkeit stehen
Kennungen im Log. EXIF ist aus.

**Teststrategie.** 25 Suiten, 240 Tests.

| Ebene | Was geprüft wird |
|---|---|
| Kern | Verfahren gegen synthetische Daten mit bekannter Antwort |
| Anwendung | Entscheidungen und Zählungen gegen Testdoppel |
| Adapter | echtes SQLite, echte Migrationen, echte Constraints |
| CLI | echter Prozess: Exit-Code, stdout, stderr |
| Qualität | Clippy, Formatierung, Lizenzen, Release-Bau, NOTICE |

**Plugins.** Eine Plugin-Kategorie ist eine WASI-Component-Model-Komponente unter
Wasmtime (`crates/adapter-plugin`). Zwei Kategorien sind belegt, jede mit eigener
ABI: Ausgabe (`wit/formatter.wit`, `photopersons:formatter@0.1.0`) und Gruppierung
(`wit/clusterer.wit`, `photopersons:clusterer@0.1.0`). Beide Gäste bekommen ihre
Eingabe als Wert und geben einen Wert zurück; beide erhalten eine `WasiCtx` ohne
Verzeichnisse, Umgebung, Argumente und ohne Socket-Host, dazu Grenzen für Speicher
(`StoreLimits`) und Rechenzeit (Fuel).

**Zwei Kategorien, zwei Schnittstellen.** Die ABI-Versionen sind getrennt, damit sich
eine Kategorie weiterentwickeln kann, ohne die andere zu brechen. Beim Laden prüft der
Host, welche Schnittstelle die Komponente anbietet, und nennt in der Meldung die
erwartete — nicht die der anderen Kategorie.

**Was ein Gast sieht.** Ein Ausgabe-Plugin bekommt das Dokument (Namen, Pfade). Ein
Gruppierungs-Plugin bekommt die Embeddings — biometrische Daten. Beides bleibt im
Prozess, und ohne Konfigurationseintrag sieht kein Gast etwas: Dann rechnet der Kern.

Der Import von `wasi:io/poll` ist unvermeidlich, solange der Gast `std` benutzt —
die Fähigkeit dahinter ist trotzdem nicht vorhanden. Geprüft wird das an einem Gast,
der eine Datei schreiben will: Er scheitert, und der Test prüft, dass die Datei
nicht entsteht.

**Grenzen vor dem Aufruf.** Für die Gruppierung schätzt der Host den Speicherbedarf
aus Anzahl und Dimension der Vektoren und lehnt ab, wenn er die Grenze überschreitet —
der Nutzer liest dann Bestand, Bedarf und Limit statt eines Abbruchs im Gast.

**Rückfall mit Ansage.** Wo das Programm eine Vorgabe verwirft (HDBSCAN → DBSCAN unter
200 Gesichtern), steht das in der Ausgabe und im Log.

# Architekturentscheidungen {#section-design-decisions}

| Ort | Entscheidung | Warum |
|---|---|---|
| ADR 0001 | ONNX Runtime als erster Backend | Reifste Laufzeit für RetinaFace und ArcFace auf beiden Zielplattformen; Alternativen bleiben über den Port möglich |
| `clustering-fallback` | HDBSCAN fällt unter 200 Gesichtern auf DBSCAN zurück | Gemessen: HDBSCAN warf auf 20 echten Gesichtern zwei Personen zusammen, darunter zwei Gesichter desselben Fotos |
| `person-assignment` | Name hängt an der Person, nicht an der Gruppe | Gruppenkennungen sind Momentaufnahmen; `rowid` wird nach dem Löschen neu vergeben |
| `face-recognition` | Schwelle 0,68; mehrdeutige Fälle werden nicht entschieden | Mitte der gemessenen Lücke 0,60–0,75; ein Münzwurf als Zuordnung ist schlimmer als keine |
| `face-recognition` | Erkannte Gesichter sind in der Vorgabe keine Referenz | Im Test zog eine Zuordnung die nächste nach; zwei Läufe ergaben verschiedene Ergebnisse |
| `export` | Kein Zeitstempel im Dokument | Sonst wäre jeder Export eine andere Datei und `diff` unbrauchbar |

# Qualitätsanforderungen {#section-quality-scenarios}

## Übersicht der Qualitätsanforderungen {#_quality_requirements_overview}

| Merkmal | Ziel | Beleg |
|---|---|---|
| Durchsatz Scan | über 100.000 Fotos | 5.000 Dateien in 0,6 s (gemessen) |
| Durchsatz Clustering | 100.000 Gesichter rechenbar | 5.000 in 9,3 s, hochgerechnet ~60 min |
| Gruppierung | korrekt bei bekannter Wahrheit | 50 Personen bei jeder Bestandsgröße korrekt (synthetisch); 20 echte Gesichter ohne Verletzung |
| Reproduzierbarkeit | Export bytegleich | `exports_are_reproducible` |
| Warnungsfreiheit | Clippy ohne Befund | `crates/cli/tests/quality.rs` |
| Testabdeckung | mindestens 80 % | Verfassung, Strikte Regeln 5 |

## Qualitätsszenarien {#_quality_scenarios}

**Szenario „neuer Bestand, keine benannten Personen".** `recognize` findet keine
Referenz, meldet das im Log und lässt jedes Gesicht offen. Es entstehen keine Personen
und keine Zuordnungen — die Ausgabe sagt, warum.

**Szenario „falsche Zuordnung".** Liegt der zweitnächste Abstand unter dem Spielraum,
wird nicht entschieden. Falsch zugeordnete Personen fallen niemandem auf; unzugeordnete
schon.

**Szenario „Modellwechsel".** Die Referenzen werden je Modell gelesen. Ein neues
Embedding-Modell macht alte Vektoren unbrauchbar, aber nicht falsch: Sie werden für das
neue Modell nicht gefunden, statt mit fremden Vektoren verglichen zu werden.

# Risiken und technische Schulden {#section-technical-risks}

| Risiko | Wirkung | Umgang |
|---|---|---|
| Erkennungsschwelle ungemessen | Falsche Zuordnungen bleiben unbemerkt | Konservativer Default, Mehrdeutigkeit wird nicht entschieden; ein beschrifteter Bestand fehlt |
| `hdbscan_min_faces = 200` gesetzt, nicht gemessen | Falsche Gruppen oberhalb der Schwelle möglich | Aus 20 Gesichtern folgt nur, dass HDBSCAN dort versagt — nicht, ab wann es trägt |
| Kein Vektorindex | Quadratische Laufzeit, ~60 min bei 100.000 | Bewusst; HNSW wäre ein eigenes Feature mit eigener Messung |
| HEIF/HEIC nicht dekodierbar | Erfasst, aber nicht verarbeitet | Eine C-Bibliothek würde die CI plattformabhängig machen |
| Detektion ist der Engpass | 331 ms je Foto, ~9 h für 100.000 | Wer die Laufzeit halbieren will, arbeitet dort |
| Kein `--dry-run` für `recognize` | Erster Lauf auf fremdem Bestand nicht vorab prüfbar | Kandidat für 0.2 |
| Diese Datei wird durch kein Gate erzwungen | Sie kann veralten, ohne dass es auffällt | Bewusst in dieser Tabelle; Nachführung ist Zusage, nicht Mechanik |
| `.deb` bindet die glibc des Bau-Runners | Ältere Distributionen scheitern an einer Symbolversion | `Depends` nennt keine Mindestversion, weil sie vom Runner abhängt — ehrlicher als geraten |
| Kein Homebrew-Tap, kein apt-Repository | `brew install` ist kein Weg, solange niemand einen Tap anlegt | Formel liegt jedem Release bei; ein Tap wäre eine Betriebszusage |
| Keine Signierung des macOS-Binary | Gatekeeper blockiert den ersten Start | In der README benannt, mit dem Schritt zum Entfernen des Quarantäne-Merkmals |

# Glossar {#section-glossary}

| Begriff | Bedeutung |
|---|---|
| **Gesicht** | Ein erkannter Bildbereich mit Kennung, Zuversicht und optionalen Landmarken. Keine Person. |
| **Embedding** | 512-dimensionaler, normierter Vektor eines ausgerichteten Gesichts. |
| **Gruppe** | Ergebnis eines Clustering-Laufs: eine Menge Gesichter mit Kennung. Flüchtig. |
| **Person** | Eine benannte Gruppe von Gesichtern. Dauerhaft. |
| **Zuordnung** | Verknüpfung Person → Gesicht, mit Herkunft (`assigned` oder `recognized`). |
| **Kosinusabstand** | `1 − Skalarprodukt` normierter Vektoren; 0 identisch, 1 rechtwinklig, 2 entgegengesetzt. |
| **Schwelle** | Kosinusabstand, bis zu dem eine Zuordnung erfolgt. Vorgabe 0,68. |
| **Spielraum** | Mindestabstand zwischen erster und zweiter Person, damit entschieden wird. Vorgabe 0,02. |
| **Rauschen** | Ein Gesicht, das zu keiner Gruppe passt. Ein Ergebnis, kein Rest. |
| **Rückfall** | Verfahrenswechsel mit Ansage: HDBSCAN → DBSCAN unterhalb `hdbscan_min_faces`. |
| **Port** | Trait, über den der Kern mit der Außenwelt spricht. |
| **AC** | Akzeptanzkriterium, im PRD mit `AC-<n>` bezeichnet, durch einen Test belegt. |
