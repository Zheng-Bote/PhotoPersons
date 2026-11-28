---
feature: clustering-fallback
status: implemented
archive-after:
touches:
  - crates/**
  - README.md
---

# PRD — Sichtbarer Rückfall von HDBSCAN auf DBSCAN (`clustering-fallback`)

## Problem

Die Messung mit echten Gewichten (`docs/notes/measurement-2026-11-28.md`) hat einen Befund ergeben, der die Vorgabe im Code betrifft.

Auf 20 echten Gesichtern liefert **HDBSCAN** — das voreingestellte Verfahren — in **jeder** geprüften Einstellung 1 bis 2 nachweislich falsche Gruppen: Zwei Gesichter **aus demselben Foto** landen in derselben Gruppe. Das ist ein hartes Falschheitskriterium, keine Geschmacksfrage.

DBSCAN mit einem Schwellwert zwischen 0,45 und 0,75 liefert auf demselben Bestand vier stabile Gruppen ohne eine einzige Verletzung, mit einer Trennlücke von +0,214.

HDBSCAN ist nicht schlecht — es ist für größere Bestände gedacht, in denen die Dichtehierarchie genug Stufen hat. Unter einer bestimmten Datenmenge ist sie zu dünn, die Einzelverknüpfung springt über eine Brücke zwischen zwei Personen, und die Gruppen werden falsch. Die Vorgabe `method = "hdbscan"` gilt aber auch für einen Bestand mit 20 Gesichtern.

## Ziel

HDBSCAN bleibt das Vorgebene, fällt aber unterhalb einer Mindestzahl von Gesichtern auf DBSCAN zurück.

Der Rückfall ist **sichtbar** — in drei Stufen:

1. Das Log enthält eine Warnung mit angefordertem und ausgeführtem Verfahren, der Zahl der Gesichter und der Schwelle.
2. Die Zusammenfassung auf stdout nennt das tatsächliche Verfahren und den Grund.
3. Gespeichert wird das **ausgeführte** Verfahren, nicht das angeforderte.

Ein stiller Rückfall wäre derselbe Fehlertyp wie die unsichtbar falsche Zuversicht aus `detector-accuracy`: plausible Zahlen, falsche Bedeutung, niemand merkt es.

## Nutzer

- **Menschen mit kleinem Bestand** (ein paar hundert Fotos, wenige Personen): bekommen brauchbare Gruppen statt nachweislich falscher.
- **Menschen mit großem Bestand:** merken nichts — dort greift der Rückfall nicht.
- **Wer HDBSCAN bewusst will** (etwa zum Vergleich): kann den Rückfall mit `0` abschalten und bekommt genau das, was er verlangt hat.

## Umfang

- Reine Funktion im Kern: angefordertes Verfahren, Zahl der Gesichter, Mindestzahl → tatsächliches Verfahren.
- Konfigurationswert `[clustering] hdbscan_min_faces`, Vorgabe 200, `0` schaltet den Rückfall ab.
- `ClusterService` verwendet das tatsächliche Verfahren und meldet beides in der Zusammenfassung.
- `clusters.method` speichert das ausgeführte Verfahren.
- CLI-Zeile `verfahren:` mit dem tatsächlichen Verfahren und, bei Rückfall, dem angeforderten und dem Grund.
- README nachgeführt. Der Nachtrag in der Messnotiz folgt mit #26, das die Datei anlegt; ein zweiter Entwurf derselben Datei in zwei offenen PRs wäre ein vermeidbarer Konflikt.

## Nicht-Ziele

- **Keine Änderung an den Verfahren selbst.** Weder DBSCAN noch HDBSCAN werden angepasst; der Befund ist eine Eigenschaft von HDBSCAN bei kleinen Stichproben, nicht ein Fehler in der Umsetzung.
- **Keine automatische Wahl des Schwellwerts.** Der Rückfall benutzt den konfigurierten `threshold`; ob der zum Bestand passt, bleibt eine eigene Frage.
- **Keine Anpassung von `min_points` oder `min_cluster_size` beim Rückfall.** Wer sie ändert, ändert sie selbst.
- **Keine Qualitätsaussage über größere Bestände.** Die Schwelle 200 ist aus einer Messung mit 20 Gesichtern abgeleitet und bewusst konservativ; sie ist keine Kurve, an der die Qualität umschlägt.
- **Keine Änderung der Vorgabe von `method`.** HDBSCAN bleibt voreingestellt, weil es für den Zielbestand (über 100.000 Fotos) die bessere Wahl ist.

## Akzeptanzkriterien

- **AC-1** Unterhalb der Mindestzahl wird ein angefordertes HDBSCAN tatsächlich als DBSCAN ausgeführt; ab der Mindestzahl bleibt es HDBSCAN. Geprüft an beiden Seiten des Grenzwerts.
- **AC-2** `hdbscan_min_faces = 0` schaltet den Rückfall ab; HDBSCAN läuft dann auch bei wenigen Gesichtern.
- **AC-3** Der Rückfall ist sichtbar: Die Zusammenfassung nennt angefordertes und ausgeführtes Verfahren, das Log enthält eine Warnung mit dem Grund, und `clusters.method` trägt das ausgeführte Verfahren.
- **AC-4** Ein angefordertes DBSCAN ist vom Rückfall unberührt, unabhängig von der Datenmenge.
- **AC-5** Ein unbrauchbarer Konfigurationswert wird mit Feldnamen abgelehnt; die Vorgabe 200 ist getestet und dokumentiert.

## Abgleich mit der Verfassung

- **Layering:** Die Entscheidung ist eine reine Funktion im Kern (`effective_method`), die Konfiguration liegt in der Infrastruktur, die Verdrahtung im CLI.
- **Austauschbarkeit:** Das Verfahren bleibt Konfiguration. Der Rückfall ist eine dokumentierte Regel über die Datenmenge, keine stille Annahme über den Anwendungsfall.
- **Lokal und offline:** unverändert.
- **Datenschutz:** unverändert; es werden keine Daten zusätzlich gespeichert.
- **Rust 2024:** kein `unsafe`, keine neuen Abhängigkeiten (im Produktivcode).
- **Performance:** unverändert bis besser — auf kleinen Beständen ist DBSCAN schneller als HDBSCAN (kein Minimalbaum).
