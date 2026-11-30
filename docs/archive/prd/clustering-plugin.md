---
feature: clustering-plugin
status: archived
archive-after:
touches:
  - wit/clusterer.wit
  - crates/domain/**
  - crates/application/**
  - crates/adapter-plugin/**
  - crates/infrastructure/**
  - crates/cli/**
  - plugins/**
  - docs/prd/**
  - docs/design/**
  - docs/notes/**
  - README.md
  - docs/arc42.md
release: 0.1.3
---

# PRD — Clustering als Plugin-Kategorie (`clustering-plugin`)

## Problem

Das Plugin-System (`plugin-system`, #48) belegt genau eine Kategorie: den Export. Eine
Kategorie ist eine Form, kein Beweis, dass die Mechanik über sie hinaus trägt.

Für die Gruppierung gibt es zwei fest eingebaute Verfahren im Kern — `dbscan` und
`hdbscan` — und **keinen Port**: `ClusterService` ruft die freien Funktionen aus
`domain::cluster` direkt auf. Wer ein anderes Verfahren will (agglomerativ, Spectral,
ein eigenes), muss den Kern ändern und neu bauen. Das widerspricht Verfassung
Architektur 3, die Gruppierung ausdrücklich unter die austauschbaren Ports zählt.

Zugleich ist Clustering die einzige der vier offenen Kategorien, die **keine
Bilddaten** braucht. Über die Grenze gehen Kennungen und Vektoren, ein Aufruf je
Lauf statt je Foto. Damit ist sie die risikoärmste Stelle, an der sich prüfen lässt,
ob die ABI über die Form „Dokument rein, Zeichenkette raus" hinaus trägt — bevor
Detektor, Embedding und Metadaten folgen.

## Ziel

`photopersons cluster` gruppiert über eine Wasm-Komponente, wenn eine konfiguriert
ist, und unverändert eingebaut, wenn nicht. Ein Plugin nennt Gruppen und Rauschen;
der Kern prüft die Antwort und schreibt sie wie bisher.

## Nutzer

Wer ein Gruppierungsverfahren braucht, das der Kern nicht anbietet, und dafür nicht
das Projekt forken will. Und die nächste Kategorie: Wer Detektor oder Metadaten als
Plugin baut, soll ein ausgearbeitetes Beispiel für eine Nicht-Formatter-Kategorie
vorfinden statt einer zweiten Erfindung.

## Umfang

- Neuer Port `Clusterer` in `domain` — die Kategorie bekommt denselben Rang wie
  Detektor und Embedder.
- `wit/clusterer.wit` mit eigener ABI-Version (`photopersons:clusterer@0.1.0`).
- `WasmClusterer` im `adapter-plugin`, mit denselben Grenzen (Fuel, Speicher) wie
  der Formatter.
- `[plugins] clustering` in der Konfiguration; leer = eingebautes Verfahren.
- Vorabprüfung der Speichergrenze: Was nicht hineinpasst, wird nicht erst im Gast
  scheitern.
- Beispiel-Komponente `plugins/cluster-demo/` und Fixture für die Host-Tests.

## Nicht-Ziele

- **Kein Ersatz der eingebauten Verfahren.** Ohne Konfigurationseintrag ändert sich
  nichts; `cluster` bleibt so schnell wie heute.
- **Kein Durchsatzversprechen für konfigurierte Plugins.** Die Verfassung verlangt,
  dass der eingebaute Weg 100.000 Fotos trägt. Ein fremder Algorithmus im Gast tut
  das vielleicht nicht; das ist seine Sache, nicht die des Kerns.
- **Kein Chunking.** Clustering ist global; Häppchen wären ein anderes Verfahren mit
  anderem Ergebnis.
- **Keine weiteren Kategorien** — Detektor, Embedding und Metadaten bleiben offen.
- **Kein Vektorindex**, keine Änderung der Schwellen, keine neue Messung und keine
  Änderung der Rückfallregel (`hdbscan_min_faces`).

## Akzeptanzkriterien

- **AC-1** Der Port `Clusterer` liefert dieselbe Form wie die eingebauten Verfahren
  (`Labels`). Die Konstruktion von `Labels` aus fremden Zuordnungen lehnt Lücken in
  der Nummerierung, doppelte und unbekannte Gesichter ab, statt sie zu reparieren.
- **AC-2** `WasmClusterer` übergibt Verfahren, Schwellwert, Einstellungen und alle
  Vektoren; die Antwort wird über Gesichtskennungen zurückgeführt, nicht über die
  Reihenfolge der Liste.
- **AC-3** Fehlt ein Gesicht in der Antwort, nennt das Plugin ein unbekanntes oder
  doppeltes, bricht der Lauf mit einer Meldung ab, die das Gesicht nennt — und es
  wird nichts gespeichert.
- **AC-4** Übersteigt der Bestand die konfigurierte Speichergrenze, wird das Plugin
  nicht aufgerufen; die Meldung nennt Bestand, geschätzten Bedarf und Grenze.
- **AC-5** Ohne `[plugins] clustering` läuft der eingebaute Weg unverändert, und die
  Zusammenfassung nennt Verfahren und Zahlen wie bisher.

## Abgleich mit der Verfassung

- **Layering (1, 2):** Der Port liegt in `domain`, die Laufzeit im Adapter. `domain`
  bleibt frei von Wasmtime; der bestehende Architekturtest prüft das.
- **Austauschbarkeit (3):** Der Punkt dieses Features. Ein Verfahrenswechsel wird
  eine Konfigurationsänderung, keine Quellcodeänderung.
- **Ports statt Plugins (5):** Die Schnittstelle steht deklarativ in WIT; ein Plugin
  erreicht nur, was dort steht.
- **Lokal und offline (Security 1):** unberührt. Ein Clustering-Plugin bekommt keine
  Datei-, Netz- oder Umgebungszugriffe — nur Vektoren.
- **Datenschutz (Security 2):** Ein Clustering-Plugin **sieht Embeddings**, also
  biometrische Daten. Das ist die Grenze dieses Features, sie steht in der Tech Spec
  und im README, und sie ist der Preis für die Kategorie. Ein Plugin läuft lokal im
  selben Prozess; nichts wird gesendet.
- **Limits (Security 7):** Fuel und Speicher wie beim Formatter, plus Vorabprüfung.
- **Performance (Strikte Regeln 8):** Der eingebaute Weg bleibt Vorgabe; ohne
  Konfiguration ändert sich der Durchsatz nicht. Das wird belegt, nicht behauptet.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- README und `docs/arc42.md` nachgeführt
- Pull Request mit `Closes #61`
