---
# `proposed`: Der Vorschlag steht, die Entscheidung trifft der Betreiber —
# `status: accepted` setzen und `sdd baseline` ausführen (AGENTS.md).
status: proposed
date: 2026-12-01
supersedes: []
references:
  - constitution.md
  - docs/design/embedding-plugin.md
  - docs/notes/measurement-2026-12-01.md
---

# ADR 0002 — Grenzen je Plugin-Kategorie statt einer gemeinsamen

## Kontext

Die Verfassung verlangt in Security 7, dass Plugins mit definierten Speicher- und Zeitlimits laufen,
„damit eine fehlerhafte Komponente den Prozess nicht unbegrenzt bindet". Seit `plugin-system` gibt
es dafür zwei Werte in `[plugins]`: `fuel` und `memory_mb`. Sie gelten für jeden Gast.

Die Tech Spec von `plugin-system` begründet das so: *„Getrennte Grenzen je Kategorie wären eine
zweite Wahrheit über dieselbe Sandbox."* Das war richtig, solange alle Kategorien dasselbe taten —
eine Zeichenkette erzeugen.

Mit der Embedding-Kategorie (`embedding-plugin`, #75) gilt das nicht mehr. Drei Kategorien, drei
Größenordnungen:

| Kategorie | Speicher | Rechenzeit |
|---|---|---|
| Export | Kilobytes (ein Dokument) | Millisekunden |
| Clustering | ~2 KB je Gesicht, 200 MB bei 100 000 | Sekunden, quadratisch |
| Embedding | **> 1 GB** (ein Modell im Gast) | ~850 ms je Gesicht |

Gemessen am 2026-12-01 (`docs/notes/measurement-2026-12-01.md`):

- Ein Gast, der ArcFace unter tract selbst ausführt, bricht bei **1030 MB** ab und läuft ab
  **1031 MB**.
- Derselbe Gast verbraucht **19,8 Mrd. Fuel für `load`** und **29,2 Mrd. Fuel je `embed`**.

Die Vorgabe war `fuel = 100 000 000` und `memory_mb = 64` — Faktor 290 bzw. 16 zu klein. Wer die
Embedding-Kategorie einschaltet, bekommt einen Abbruch beim Laden und muss beide Werte selbst
erraten.

**Der eigentliche Grund für getrennte Grenzen: eine gemeinsame Grenze wird immer von der
anspruchsvollsten Kategorie regiert.** Hebt man `memory_mb` auf 1536 an, damit Embedding läuft,
darf auch ein Export-Plugin — das ein paar Kilobyte braucht — 1,5 GB belegen, bevor es gestoppt
wird. Die Grenze schützt dann nicht mehr dort, wo sie am meisten nützt.

Dasselbe gilt für Fuel, und dort ist es subtiler: **Fuel lässt sich nicht in Millisekunden
umrechnen.** Gemessen an zwei Lasten auf derselben Maschine:

| Last | Fuel je Millisekunde |
|---|---|
| Skalare `f64`-Schleife (Messplugin) | ~1,57 Mio. |
| SIMD-Faltung (tract, ArcFace) | ~34,5 Mio. |

Faktor 22. Eine Fuel-Grenze ist eine Instruktionsgrenze, keine Zeitgrenze; wie lange eine
Instruktion dauert, hängt von der Last ab. Eine gemeinsame Grenze, die für Inferenz reicht
(50 Mrd.), lässt eine Endlosschleife in skalarer Arithmetik etwa 32 Sekunden laufen, bevor sie
greift. Eine Grenze, die eine Endlosschleife in einer Sekunde stoppt (1,5 Mrd.), bricht jede
Inferenz ab.

## Entscheidung

**Die Grenzen werden je Kategorie angegeben. Ein gemeinsamer Wert bleibt der Rückfall.**

```toml
[plugins]
fuel = 100000000          # Rückfall für Kategorien ohne eigenen Eintrag
memory_mb = 64            # Rückfall

[plugins.limits.embedding]
fuel = 50000000000
memory_mb = 1536
```

Jede Kategorie kann `fuel`, `memory_mb` oder beides setzen. Fehlt ein Feld, gilt der gemeinsame
Wert aus `[plugins]`. Fehlt der ganze Abschnitt, gilt der Rückfall für alle — das bisherige
Verhalten bleibt damit gültig, ohne dass eine bestehende Konfiguration angefasst werden muss.

Im Kern entsteht dafür eine Auflösungsfunktion (`Plugins::fuel_for(Category)` /
`memory_mb_for(Category)`), damit die Reihenfolge „eigener Wert vor gemeinsamem" an **einer**
Stelle steht und nicht an jeder Aufrufstelle neu.

Die Vorgaben im Code bleiben klein (100 Mio. Fuel, 64 MB). Sie sind der sichere Wert für alle, die
keine Konfigurationsdatei mitgeben (Verfassung, Security 7). Die Werte, die eine Kategorie
tatsächlich braucht, stehen in `photopersons.toml` — dort, wo man sie sieht und ändert.

## Alternativen

**Eine gemeinsame Grenze, auf den höchsten Bedarf angehoben** (der Zustand nach #77). Einfach, aber
sie gibt einem Export-Plugin 1,5 GB und 32 Sekunden Rechenzeit, obwohl es beides nie braucht. Der
Schutz, den Security 7 verlangt, wird schwächer, je mehr Kategorien dazukommen — und die vierte und
fünfte Kategorie (Detektor, Metadaten) stehen schon auf der Liste.

**Feste Grenzen je Kategorie im Code.** Würde die gemessenen Werte kodieren und wäre für einen
Betreiber nicht anpassbar. Ein größeres Modell bräuchte einen neuen Release.

**Ein eigener Abschnitt je Kategorie auf oberster Ebene** (`[plugin_embedding]`). Zersplittert die
Plugin-Konfiguration über das ganze Dokument und macht `deny_unknown_fields` unübersichtlich.

**Fuel in Millisekunden statt Instruktionen.** Wäre lesbarer, ist aber nicht messbar ohne eigene Uhr
im Gast und wäre bei jeder anderen Maschine falsch. Fuel ist die einzige Größe, die Wasmtime
deterministisch und plattformunabhängig durchsetzt.

## Folgen

**Gut:** Jede Kategorie bekommt die Grenze, die sie braucht, und keine mehr. Ein Export-Plugin kann
nicht 1,5 GB belegen, weil Embedding es darf. Der wirksame Wert steht in der Konfiguration und ist
prüfbar.

**Schlecht:** Die Konfiguration wird länger. Wer eine Kategorie hinzufügt, muss an drei Stellen
denken (Pfad, Standardwerte, Grenzen) statt an zwei.

**Risiko:** Zwei Grenzen können widersprüchlich aussehen — eine Kategorie mit 50 Mrd. Fuel und 64 MB
Speicher bricht trotzdem ab, nur an der anderen Grenze. Die Meldung muss deshalb sagen, **welche**
Grenze gerissen wurde; sie tut das bereits (`failure_message` unterscheidet Speicher und Fuel über
den Store-Zustand, nicht über den Fehlertext).

**Folgearbeit:** Die Vorgaben für `fuel` in `photopersons.toml` werden auf den gemessenen Bedarf
gesetzt (50 Mrd. für Embedding). Für Export und Clustering bleibt es bei 100 Mio.; beide rechnen
Millisekunden bis Sekunden und brauchen keine Anhebung.

**Nicht entschieden:** Ob `fuel` überhaupt die richtige Größe für Inferenz-Gäste ist. Eine
alternative Grenze wäre reine Wanduhrzeit; sie ist plattformabhängig und deshalb bisher abgelehnt.
Wer sie will, braucht einen eigenen ADR.
