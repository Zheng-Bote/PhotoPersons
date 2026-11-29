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

# PRD — Plugin-System mit WIT-Schnittstelle (`plugin-system`)

## Problem

Zwölf Features sind gebaut, jedes mit in-process umgesetzten Ports. Wer heute einen
Detektor, ein Embedding-Modell, ein Clustering-Verfahren oder ein Ausgabeformat austauschen
will, muss den Quelltext ändern und neu bauen. Die Verfassung verlangt das Gegenteil:
Erweiterungen laufen als WASI-Component-Model-Komponenten unter Wasmtime, die
Schnittstellen sind deklarativ in WIT definiert, und Plugins erhalten keine Autorität über
diese Schnittstellen hinaus (Architektur 5).

Die Roadmap hat das bewusst ans Ende gelegt: *„Eine WIT-Schnittstelle, die vor der ersten
echten Implementierung entworfen wird, beschreibt Wunschdenken."* Inzwischen sind alle
Ports in-process belegt — die Datenformen sind bekannt, nicht geraten.

**Warum ein erster Schnitt statt fünf auf einmal.** Die Roadmap nennt fünf Kategorien
(Detektor, Embedding, Clustering, Metadaten, Export). Alle fünf gleichzeitig zu entwerfen
wiederholte genau den Fehler, vor dem die Roadmap warnt: vier ABI-Formen raten, bevor eine
davon mit einer echten Komponente gelaufen ist. Deshalb umfasst dieses Feature den **Host,
die ABI-Mechanik und eine Kategorie vollständig** — Export — und die übrigen vier folgen
als eigene Features, sobald die Mechanik belegt ist.

**Export ist die richtige erste Kategorie**, weil sie die ABI am härtesten prüft, ohne
Inferenz-Ballast: strukturierte Daten rein, Zeichenkette raus, kein Tensor, kein Bild. Und
sie schließt eine Lücke, die `export` offengelassen hat — weitere Formate (CSV) ohne
Änderung am Kern.

## Ziel

`photopersons export <ziel>` kann das Ausgabeformat über ein Plugin beziehen. Ein Plugin
ist eine `.wasm`-Komponente, die in der Konfiguration genannt wird; ohne Plugin bleibt es
beim eingebauten JSON.

**Ein Plugin kann nur rechnen.** Kein Dateisystem, kein Netz, keine Umgebung, kein Zugriff
auf den Bestand. Es bekommt das Dokument als Wert und gibt eine Zeichenkette zurück. Zeit
und Speicher sind begrenzt; ein Plugin, das beides überschreitet, wird abgebrochen, nicht
ignoriert.

## Nutzer

- **Wer ein anderes Ausgabeformat braucht** (CSV, Markdown, ein Format für ein anderes
  Werkzeug), ohne auf eine Änderung im Kern zu warten.
- **Wer den Kern nicht anfassen will, um etwas auszuprobieren:** Ein Plugin ist eine Datei,
  kein Fork.
- **Wer den Bestand schützt:** Ein Plugin kann Namen und Pfade ausgeben — es kann sie nicht
  selbst aus der Datenbank holen.

## Umfang

- `crates/adapter-plugin`: Host, der eine Component lädt, begrenzt und aufruft.
- `wit/formatter.wit`: die Schnittstelle — `document` als Wert, `format` als Funktion,
  `result<string, string>` als Rückgabe.
- Neuer Port `ExportFormatter` im Kern; der JSON-Weg bleibt die eingebaute Implementierung.
- Konfiguration `[plugins] export = "pfad/zur/komponente.wasm"`, dazu `fuel` und
  `memory_mb` als Grenzen.
- Beispiel-Plugin unter `plugins/export-csv/` (Quelltext, kein Blindflug) mit dem Befehl
  zum Neubauen; die gebaute Komponente als Fixture für Tests.
- Fehlerfälle mit eigenen Meldungen: Datei fehlt, keine Komponente, falsches WIT-Paket,
  Limit überschritten, Plugin meldet einen Fehler.
- README und `docs/arc42.md` nachgeführt.

## Nicht-Ziele

- **Detektor, Embedding, Clustering und Metadaten als Plugins.** Eigene Features, sobald
  diese ABI belegt ist — siehe oben.
- **Kein Plugin-Zugriff auf den Bestand.** Ein Plugin bekommt Werte, keine Ports. Ein
  Plugin, das SQLite lesen darf, ist keine Erweiterung, sondern ein zweiter Kern.
- **Kein WASI-Dateisystem, kein Netz, keine Umgebungsvariablen, keine Argumente.** Der Gast
  importiert WASI, weil `std` es tut; der Host gibt ihm eine leere Umgebung.
- **Keine Signaturen für Plugins.** Herkunft prüft der, der das Plugin einsetzt. Eine
  Signaturprüfung ohne Schlüsselverwaltung wäre Sicherheitstheater.
- **Kein Plugin-Marktplatz, kein Download.** Plugins sind lokale Dateien.
- **Keine Hot-Reload-Fähigkeit.** Ein Plugin wird beim Start geladen.
- **Kein Plugin für die Kommandozeile selbst.** `Command` bleibt fest.

## Akzeptanzkriterien

- **AC-1** Eine gültige Komponente aus der Konfiguration wird geladen und liefert die
  Ausgabe; ohne Konfigurationseintrag entsteht unverändert JSON.
- **AC-2** Ein fehlender Pfad, eine Datei ohne Komponenten-Metadaten und eine Komponente mit
  fremdem WIT-Paket werden jeweils mit eigener Meldung abgelehnt, die den Pfad nennt.
- **AC-3** Das Plugin erhält das Dokument als Wert (Personen, Namen, Gesichterzahl, Fotos
  mit allen Pfaden) und gibt eine Zeichenkette zurück; die Ausgabe entspricht dem, was das
  Plugin erzeugt.
- **AC-4** Meldet das Plugin einen Fehler, endet der Befehl mit dieser Meldung und einem
  Exit-Code ungleich 0; es wird keine Zieldatei geschrieben.
- **AC-5** Ein Plugin, das das Fuel-Limit überschreitet, wird abgebrochen; der Befehl endet
  mit einer Meldung, die das Limit nennt, statt zu hängen.
- **AC-6** Ein Plugin, das das Speicherlimit überschreitet, wird abgebrochen; der Befehl
  endet mit einer Meldung, die das Limit nennt.
- **AC-7** Ein Plugin kann nicht auf das Dateisystem zugreifen: Ein Gast, der eine Datei
  öffnen will, scheitert, und der Host meldet das als Plugin-Fehler — nicht als Erfolg mit
  leerem Inhalt.
- **AC-8** Die Beispiel-Komponente unter `plugins/export-csv/` erzeugt CSV mit Kopfzeile und
  einer Zeile je Person; ein dokumentierter Befehl baut sie reproduzierbar neu.

## Abgleich mit der Verfassung

- **Layering:** Der Plugin-Host ist ein Adapter (`adapter-plugin`); der Kern kennt nur den
  Port `ExportFormatter`. Kein Plugin-Code läuft im Kern.
- **Austauschbarkeit:** Detektor, Embedding, Clustering und Backend bleiben unberührt; das
  Ausgabeformat wird austauschbar.
- **Lokal und offline:** Plugins sind lokale Dateien; kein Download, kein Netz — auch nicht
  für den Gast.
- **Datenschutz:** Ein Plugin bekommt Namen und Pfade, weil es sie ausgeben soll. Es bekommt
  **keine** Vektoren, keine Bildbereiche, keine Datenbank. Ein Plugin kann den Bestand
  nicht lesen.
- **Rust 2024:** Der Host ist Rust, `#![forbid(unsafe_code)]` bleibt. Wasmtime bringt
  `unsafe` in seiner eigenen Kiste mit; das ist eine geprüfte Abhängigkeit, kein eigener
  Code.
- **Performance:** Ein Plugin wird einmal geladen, nicht je Aufruf. Fuel und Speicher sind
  begrenzt, damit ein fehlerhaftes Plugin den Prozess nicht bindet.
- **Lizenz:** wasmtime und wit-bindgen sind Apache-2.0/MIT; der Lizenztest prüft es.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- README und `docs/arc42.md` nachgeführt
- Pull Request mit `Closes #47`

## Offene Punkte

1. **Wie streng ist „keine Autorität"?** Der Gast importiert WASI, weil `std` es braucht
   (`wasi:io/poll`). Der Host verweigert ihm Verzeichnisse, Netz, Umgebung und Argumente.
   Damit ist der Zugriff nicht vorhanden, aber die *Fähigkeit* zum Import besteht. Ein
   Gast ohne `std` könnte ganz ohne WASI auskommen; das zu verlangen hieße, jedes Plugin in
   `no_std` zu schreiben. Das ist eine Abwägung, keine Lücke — sie steht hier, damit sie
   nicht als Versehen gelesen wird.
2. **ABI-Versionierung.** Das WIT-Paket trägt `@0.1.0`. Ein Plugin mit anderer Version wird
   abgelehnt. Ob es später mehrere Versionen nebeneinander geben soll, ist offen; bis dahin
   gilt: eine Host-Version, eine ABI.
3. **Fuel ist nicht Zeit.** Ein Fuel-Wert ist reproduzierbar, aber er entspricht keiner
   Sekundenangabe — wie viel Fuel ein Plugin braucht, hängt von seinem Code ab. Der Wert
   ist eine Obergrenze gegen Endlosschleifen, keine Laufzeitzusage. Ob zusätzlich ein
   Epoch-Timeout nötig ist, zeigt sich mit echten Plugins.
4. **Keine Sandbox für Fehler im Host.** Ein Panic im Host bei fehlerhaften Daten aus dem
   Gast wäre ein Prozessabbruch. Wasmtime fängt Traps; ein Fehler in der Wandlung zwischen
   WIT-Typen und Host-Typen ist eigener Code und wird getestet, nicht angenommen.
