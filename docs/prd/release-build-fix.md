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

# PRD — Release-Bau auf macOS reparieren (`release-build-fix`)

## Problem

`cargo build --release --workspace` bricht auf macOS ab. Der Linker meldet fehlende Symbole: `___isPlatformVersionAtLeast`, referenziert aus den CoreML-Objekten der vorgebauten ONNX Runtime.

Zwei Ursachen greifen zusammen:

1. **LTO im Release-Profil.** Mit `lto = "thin"` zieht der Linker alle Objekte der statischen ONNX-Runtime-Bibliothek herein, auch die CoreML-Teile. Ohne LTO werden ungenutzte Objekte verworfen, und der Konflikt entsteht nicht.
2. **Mindestversion.** Die vorgebaute ONNX Runtime verlangt macOS 13.4, das Standardziel der Rust-Toolchain ist 11.0.

Bemerkenswert ist, wie der Fehler durchkam: Debug-Bau, Tests und CI waren grün, weil das Release-Profil ein anderes Linkverhalten hat (Optimierung, LTO). Ein Werkzeug, das sich nicht als Release bauen lässt, ist als Lieferung unbrauchbar — und bemerkt hätte es erst die Paketierung, zwei Features später.

## Ziel

`cargo build --release --workspace` läuft auf macOS und Linux durch. Die CI prüft den Release-Bau, damit ein Profilfehler nicht wieder unbemerkt bleibt. Die README nennt die Mindestversion, damit niemand mit älterem macOS vergeblich sucht.

## Nutzer

- **Entwickler:** können ein Release-Binary bauen, ohneerst die Profilfalle zu suchen.
- **Die Paketierung (`packaging`):** findet einen baufähigen Ausgangspunkt vor.
- **CI:** meldet Profilfehler, statt sie durchzulassen.

## Umfang

- `[profile.release]`: LTO abgeschaltet, mit Begründung im Kommentar.
- `.cargo/config.toml`: `MACOSX_DEPLOYMENT_TARGET = "13.4"`.
- CI: zusätzlicher Schritt `cargo build --release --workspace` in beiden Läufen.
- README: Mindestversion und Grund.

## Nicht-Ziele

- Keine Änderung an der Anwendung oder an der Erkennung.
- Keine Paketierung, keine Homebrew-Formula, kein `.deb`.
- Keine Rückkehr zu LTO mit Linker-Workaround. Der Workaround hinge an der Xcode-Version (`clang/21/.../libclang_rt.osx.a`), das wäre eine Zeitbombe.
- Keine Änderung an der Mindestversion der Anwendung selbst, außer der von ONNX Runtime erzwungenen.

## Akzeptanzkriterien

- **AC-1** `cargo build --release --workspace` läuft auf macOS aarch64 und auf Linux x86_64 ohne Fehler durch.
- **AC-2** Die CI führt den Release-Bau in beiden Matrixläufen aus; ein Fehler dort lässt den Lauf scheitern.
- **AC-3** Die README nennt macOS 13.4 als Mindestversion und den Grund dafür.

## Abgleich mit der Verfassung

- **Layering:** nicht berührt; nur Profil, Linkerziel und CI.
- **Austauschbarkeit:** nicht berührt; die Backendwahl bleibt, wie sie ist.
- **Lokal und offline:** das Bauen braucht weiterhin Netz (ADR 0001), der Betrieb nicht.
- **Datenschutz:** nicht berührt.
- **Rust 2024:** unverändert; kein `unsafe` hinzugefügt.
- **Performance:** LTO entfällt im Release; das kostet Laufzeit im einstelligen Prozentbereich. Für ein Werkzeug, dessen Engpass das Lesen von Bilddateien und die Inferenz ist, ist das der kleinere Preis gegenüber einem Bau, der nicht funktioniert.
