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

# Tech Spec — Notizpfad im Release-Workflow (`notes-path-fix`)

Setzt das PRD `docs/prd/notes-path-fix.md` um. Die Verfassung hat Vorrang.

## Architektur

Keine. Eine Zeile im Release-Workflow und zwei Tests.

```text
TAG=v0.1.3
  └─► "docs/notes/release-${TAG}.md"  →  docs/notes/release-v0.1.3.md   (existiert)
```

Der frühere Ausdruck `${TAG#v}` entstand aus der Annahme, der Dateiname folge dem
Versionsstring ohne Präfix. Die Dateien im Repo tragen das `v` — vier Releases lang.

## Schnittstellen

| Ort | Änderung |
|---|---|
| `.github/workflows/release.yml` | `${TAG}` statt `${TAG#v}` im Notizpfad |
| `crates/cli/tests/packaging.rs` | Test füllt die Vorlage aus und gleicht sie mit dem Repo ab |
| `crates/application/tests/cluster.rs` | globaler Log-Subscriber statt `with_default` je Aufruf |

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | Vorlage aus dem Workflow lesen, `${TAG}`/`${TAG#v}` wie die Shell ersetzen, Datei prüfen | `cli`: `release_workflow_prefers_the_notes_in_the_repository` |
| AC-2 | Subscriber einmal global, Lesen serialisiert | `application`: alle, 30 Läufe |

Der Test liest den Pfad **aus dem Workflow**, statt ihn zu wiederholen: Eine zweite
Kopie der Regel wäre wieder nur eine Behauptung. Mit dem alten Ausdruck ist er rot
(nachgeprüft: `der Workflow erwartet docs/notes/release-0.1.3.md`).

## Sicherheit

Unberührt.

## Offene Punkte

- **Der behobene Workflow ist erst mit dem nächsten Tag belegt.** Dieses Release hat ihn
  nicht mehr durchlaufen; der nächste Tag ist der erste echte Beweis.
- **Die Notes von v0.1.3 tragen weiterhin die Commit-Liste**, bis jemand sie nachzieht.
