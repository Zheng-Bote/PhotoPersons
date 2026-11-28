---
feature: release-build-fix
status: implemented
archive-after:
touches:
  - Cargo.toml
  - .cargo/**
  - .github/**
  - README.md
  - crates/**
---

# Tech Spec — Release-Bau auf macOS reparieren (`release-build-fix`)

Setzt das PRD `docs/prd/release-build-fix.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern.

## Architektur

Drei Stellen, keine Zeile Anwendungscode:

- **`Cargo.toml`, `[profile.release]`** — `lto = false` statt `"thin"`, mit Kommentar, der den Grund nennt.
- **`.cargo/config.toml`** — `[env] MACOSX_DEPLOYMENT_TARGET = "13.4"`. Die Variable wird nur von der Apple-Toolchain gelesen; auf Linux ist sie wirkungslos.
- **`.github/workflows/sdd.yml`** — Schritt `cargo build --release --workspace` nach den Tests.

## Schnittstellen

Keine. Das Projektverhalten ändert sich nicht; nur die Bauumgebung.

## Datenmodell

Keine Änderung.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | Profil ohne LTO, gesetztes Linkziel | `crates/cli/tests/quality.rs::release_build_succeeds` (ignoriert, weil teuer; CI führt ihn) |
| AC-2 | CI-Schritt im Job `rust` | `crates/cli/tests/quality.rs::ci_checks_the_release_build` |
| AC-3 | Absatz in der README | `crates/cli/tests/quality.rs::readme_names_the_minimum_macos` |

## Sicherheit

Nicht berührt. Kein Netzwerkzugriff im Betrieb, keine neuen Abhängigkeiten.

## Offene Punkte

- **LTO ist weg.** Gemessen habe ich den Laufzeitunterschied nicht. Für dieses Projekt ist der Engpass Dateizugriff und Inferenz, nicht die vom Compiler optimierte Schleife; sollte sich das ändern, wäre der richtige Weg ein zweiter Build mit LTO und `libclang_rt.osx`, nicht ein Umbau am Anwendungscode.
- **`MACOSX_DEPLOYMENT_TARGET` gilt global**, nicht nur für macOS-Ziele. Die Variable ist auf anderen Plattformen wirkungslos, aber sie steht sichtbar in der Konfiguration — das ist besser als ein stiller Fehlschlag beim Linken.
- **Der Debug-Bau bleibt bei 11.0.** Nur der Release-Bau zieht die CoreML-Objekte herein. Ein Debug-Binary auf macOS 12 könnte also bauen, aber die CoreML-Pfade nicht nutzen; praktisch irrelevant, weil der Betrieb macOS 13.4 voraussetzt.
