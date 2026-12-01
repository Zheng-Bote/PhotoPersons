---
feature: notes-path-fix
status: archived
archive-after:
touches:
  - .github/workflows/release.yml
  - crates/cli/tests/**
  - crates/application/tests/**
  - docs/notes/**
  - docs/prd/**
  - docs/design/**
release: 0.1.4
---

# PRD — Notizpfad im Release-Workflow (`notes-path-fix`)

## Problem

Der Tag `v0.1.3` erzeugte Pakete und ein Release — aber das Release trägt die
automatische Commit-Liste statt der Notiz aus dem Repo. Ursache:

```text
Workflow:  docs/notes/release-${TAG#v}.md   →  release-0.1.3.md
Repo:      docs/notes/release-v0.1.3.md
```

`${TAG#v}` schneidet das `v` ab; alle Notizdateien tragen es. Der `-f`-Test scheiterte,
der Rückfall auf `--generate-notes` griff — das Release blieb grün, die Absicht wurde
nicht erreicht.

**Warum kein Test das gefangen hat.** Der Test zu diesem Feature prüfte
`workflow.contains("docs/notes/release-")`. Beide Schreibweisen erfüllen das. Es war eine
Prüfung, die grün werden sollte, keine, die etwas fängt.

## Ziel

Der Workflow baut den Pfad, der zu den Dateien im Repo passt, und ein Test macht eine
Abweichung rot, bevor getaggt wird.

## Nutzer

Wer ein Release liest und dort den Text erwartet, der im Repository gepflegt und geprüft
wurde — nicht eine Liste von Pull-Request-Titeln.

## Umfang

- `release.yml`: `release-${TAG}.md` statt `release-${TAG#v}.md`.
- Der Test füllt die Pfadvorlage aus dem Workflow aus und gleicht sie mit der Datei zur
  aktuellen Workspace-Version ab.
- Notizen von v0.1.3 und Übergabe-Notiz auf den Befund nachgeführt.

## Nicht-Ziele

- Kein neues Release und kein Bewegtwerden des Tags `v0.1.3`.
- Kein Umbenennen der Notizdateien.
- Ob die Notes des bestehenden v0.1.3-Releases nachgezogen werden, ist eine eigene
  Entscheidung: Das ändert den veröffentlichten Text.

## Nebenfund, im selben Zug

`fallback_is_logged` (`crates/application/tests/cluster.rs`) war flaky — etwa jeder
fünfte Lauf rot, einzeln immer grün. `with_default` setzt und entfernt je Aufruf einen
Subscriber; tracing berechnet dabei den Interest-Cache neu, und ein Ereignis in diesem
Fenster geht verloren. Behoben durch einen globalen Subscriber, einmal gesetzt.

## Akzeptanzkriterien

- **AC-1** Der Test schlägt fehl, wenn der Workflow einen Notizpfad baut, den es im Repo
  nicht gibt.
- **AC-2** `fallback_is_logged` ist unter Parallelausführung stabil.

## Abgleich mit der Verfassung

Strikte Regeln 7: Der Befund wird behoben, nicht per Baseline stillgelegt. Alle übrigen
Punkte unberührt.

## Definition of Done

- `sdd lint` und `gate pre-merge` ohne Befund
- Pull Request mit `Closes #65`
