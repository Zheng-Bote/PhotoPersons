---
feature: release-zero-one-three
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - README.md
  - docs/arc42.md
  - docs/notes/**
  - docs/prd/**
  - docs/design/**
  - docs/archive/**
  - crates/cli/tests/release.rs
release: 0.1.4
---

# PRD — Release 0.1.3: Clustering-Kategorie ausliefern (`release-zero-one-three`)

## Problem

`main` enthält seit #62 eine zweite Plugin-Kategorie, aber kein Paket trägt sie: Das
v0.1.2-Paket kennt nur `[plugins] export`. Wer installiert statt selbst zu bauen, hat
`Clusterer` und `[plugins] clustering` nicht und merkt es erst, wenn die Konfiguration
einen Eintrag hat, den das Binary ignoriert.

Zweitens liegen zwei abgeschlossene Features noch als `draft` unter
`docs/prd`/`docs/design` — `clustering-plugin` und `release-zero-one-two`. Wer die
aktiven Artefakte liest, liest erledigte Anforderungen als gültig; `sdd gate pre-release`
beanstandet genau das (SDD-050).

Drittens, und das ist der eigentliche Prüfpunkt: Der Release-Workflow nimmt seit #60 die
Notiz aus `docs/notes/release-<version>.md` statt `--generate-notes`. **Das ist noch nie
gelaufen.** v0.1.2 entstand vor dieser Änderung. Ein Workflow, der nur in CI läuft, ist
ungeprüft — diese Lehre steht schon einmal in der Notiz vom 2026-11-29, nachdem
`release.yml` beim ersten echten Lauf im `publish`-Schritt scheiterte.

## Ziel

`photopersons --version` meldet 0.1.3, die Pakete heißen 0.1.3 und enthalten die
Clustering-Kategorie. Beide abgeschlossenen Features sind archiviert, und die
Release-Notes stammen aus der Datei im Repo.

## Nutzer

Wer ein Paket installiert und `[plugins] clustering` nutzen will. Und der Betreiber: Nach
diesem Lauf ist belegt, dass der Notiz-Weg funktioniert — nicht nur behauptet.

## Umfang

- `version` in `[workspace.package]` auf 0.1.3 — eine Stelle, alle Crates erben.
- README-Dateinamen, `docs/arc42.md` auf `release: 0.1.3`.
- `docs/notes/release-v0.1.3.md`: der Text, den der Workflow veröffentlichen soll.
- `clustering-plugin` und `release-zero-one-two` nach `docs/archive/`.
- Dieselben version-agnostischen Prüfungen, ergänzt um die Kennung dieses Releases.

## Nicht-Ziele

- Keine neue Funktion. 0.1.3 ist `main` nach #62 und sonst nichts.
- Kein Bewegtwerden der Tags v0.1.0 bis v0.1.2.
- Keine weiteren Plugin-Kategorien — Detektor, Embedding und Metadaten bleiben offen.
- Kein AppImage, kein `--dry-run` für `recognize`, keine neue Messung.

## Akzeptanzkriterien

- **AC-1** Das gebaute Binary meldet die Version aus `[workspace.package]`; README und
  `docs/arc42.md` nennen dieselbe. Geprüft gegen die Version aus dem Build, nicht gegen
  ein Literal.
- **AC-2** Der Paketbau erzeugt Dateinamen mit dieser Version, für Tarball und `.deb`.
- **AC-3** `docs/notes/release-v0.1.3.md` existiert, ist nicht leer und nennt ihre
  Version — der Workflow nimmt sie statt der Commit-Liste.
- **AC-4** Kein abgeschlossenes Feature liegt mehr unter `docs/prd` oder `docs/design`.

## Abgleich mit der Verfassung

- **Performance (Strikte Regeln 8):** Der eingebaute Gruppierungsweg bleibt Vorgabe und
  unverändert; die neue Kategorie greift nur, wenn sie konfiguriert ist.
- Alle übrigen Punkte unberührt: Layering, Austauschbarkeit, Datenschutz und Offline-Zusage
  bleiben, wie sie sind. Geändert werden eine Zahl, Dokumente und zwei Ablageorte.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- Pull Request mit `Closes #63`
