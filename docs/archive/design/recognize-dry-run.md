---
feature: recognize-dry-run
status: archived
archive-after:
touches:
  - crates/application/**
  - crates/cli/**
  - README.md
  - docs/prd/**
  - docs/design/**
  - docs/notes/**
release: 0.1.4
---

# Tech Spec — Probelauf für recognize (`recognize-dry-run`)

Setzt das PRD `docs/prd/recognize-dry-run.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Der Dienst trifft je Gesicht eine Entscheidung und schreibt sie. Der Probelauf trennt
genau diese beiden Schritte: Die Entscheidung entsteht wie bisher, der Schreibaufruf
entfällt.

```text
unassigned_faces ──► recognize() je Gesicht ──► Assigned ──► record_recognition   (echt)
                                                        └──► nur zählen            (Probelauf)
```

Der Unterschied liegt an **einer** Stelle, direkt vor dem einen Schreibaufruf. Die
Entscheidungslogik im Kern (`domain::recognize`) wird nicht angefasst — ein Probelauf,
der anders rechnet als der echte Lauf, wäre schlimmer als keiner.

## Schnittstellen

```rust
impl RecognizeSummary {
    /// Ob der Lauf nur gerechnet hat.
    pub dry_run: bool,
}

impl<'a> RecognizeService<'a> {
    /// Rechnet, schreibt nicht.
    pub const fn dry_run(mut self) -> Self;
}
```

`RecognizeSummary` ist `Copy` mit `Default`; das neue Feld erbt `false` — ein echter Lauf
bleibt unverändert.

**Was der Probelauf nicht kann.** Der echte Lauf fragt `record_recognition` und zählt nur,
wenn der Bestand `true` zurückgibt (also wenn das Gesicht nicht inzwischen vergeben war).
Im Probelauf entfällt diese Rückfrage; er zählt jedes zugeordnete Gesicht. Zwischen
`unassigned_faces` und dem Schreiben kann ohnehin kein anderer Prozess schreiben — SQLite
läuft hier mit einer Verbindung je Aufruf, und der Bestand ist lokal. Der Unterschied ist
deshalb theoretisch, wird aber im Log vermerkt, wenn er auftritt.

### CLI

```text
photopersons recognize --dry-run
```

Die Ausgabe bekommt eine Zeile, **immer** — nicht nur bei Treffern:

```text
probelauf:    ja — nichts geschrieben
```

Ohne die Zeile sähe ein Probelauf ohne Treffer aus wie ein echter Lauf ohne Treffer, und
wer die Ausgabe später liest, wüsste nicht, ob etwas geschrieben wurde. Die Zeile fehlt
beim echten Lauf ganz, statt „nein" zu sagen: Ein Wort, das nie etwas anderes bedeutet,
trägt nichts.

## Datenmodell

Keine Änderung.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | Verzweigung vor `record_recognition` | `application`: `dry_run_counts_like_a_real_run_without_writing` |
| AC-2 | `dry_run` im Summary, eigene Zeile in der Ausgabe | `application`: `dry_run_is_marked_in_the_summary`; `cli`: `dry_run_is_announced` |
| AC-3 | Der Probelauf schreibt nichts, der nächste Lauf sieht alles | `application`: `real_run_after_dry_run_still_assigns` |

Der CLI-Test prüft beide Richtungen: Mit `--dry-run` steht die Zeile da, ohne sie nicht.
Sonst wäre „die Zeile fehlt im echten Lauf" nicht belegt.

## Sicherheit

Der Probelauf schreibt nichts (Security 5) und nennt keine Personennamen (Security 3) —
die Ausgabe trägt Zahlen, wie im echten Lauf.

## Offene Punkte

- **Ein Bericht mit Namen wäre nützlich und ist bewusst nicht gebaut.** Wer wissen will,
  *welche* Zuordnung käme, braucht ihn — aber dann gehören Personennamen auf die
  Ausgabe, und das ist eine Entscheidung über Datenschutz, nicht über Bedienbarkeit.
- **Der Probelauf rechnet genauso lange wie der echte.** Er ist keine Abkürzung, sondern
  eine andere Endhandlung. Bei 100.000 Gesichtern heißt das: derselbe Aufwand.
