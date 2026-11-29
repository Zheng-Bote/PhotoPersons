---
feature: packaging
status: archived
archive-after:
touches:
  - Cargo.toml
  - Cargo.lock
  - crates/**
  - README.md
  - sdd.config.yaml
  - .github/**
  - tools/**
  - packaging/**
---

# PRD — Installierbare Pakete (`packaging`)

## Problem

v0.1.0 ist als Pre-Release veröffentlicht, aber erreichbar nur für Menschen mit
Rust-Toolchain: `cargo build --release`. Für alle anderen gibt es kein Artefakt. Ein
Release, das man selbst bauen muss, ist für die meisten Nutzer keines.

Dazu kommt, dass die Zielplattformen unterschiedliche Erwartungen haben: Auf macOS
erwartet man `brew install`, auf Debian und Ubuntu ein `.deb`. Ein Tarball allein wäre
ein Kompromiss, der niemanden bedient.

## Ziel

Ein Tag `v*` erzeugt automatisch auslieferbare Artefakte und hängt sie an das
GitHub-Release: ein Tarball je Zielplattform, ein `.deb` für Linux und eine
Prüfsummendatei. Dazu eine Homebrew-Formel als Vorlage.

**Was nicht mitkommt: die Modelle.** RetinaFace- und ArcFace-Gewichte sind aus Lizenz-
und Größengründen nicht im Repository. Ein Paket enthält deshalb das Werkzeug, nicht die
Modelle; der Weg dorthin steht in der README.

## Nutzer

- **Menschen ohne Rust-Kenntnisse:** laden ein Paket, entpacken es, benutzen es.
- **Wer einem Paket nicht traut, das er nicht selbst gebaut hat:** bekommt Prüfsummen,
  mit denen er das Heruntergeladene gegen die Quelle abgleichen kann.
- **Der Betreiber:** veröffentlicht mit einem Tag, ohne einen lokalen Build auf zwei
  Plattformen.

## Umfang

- `tools/package.sh`: erzeugt aus einem Binary, einer Version und einem Ziel ein Tarball
  und ein `.deb`, dazu `SHA256SUMS`.
- `.github/workflows/release.yml`: bei Tag `v*` bauen, paketieren, an das Release hängen.
- Ziele: `aarch64-apple-darwin` (macOS) und `x86_64-unknown-linux-gnu` (Linux).
- Homebrew-Formel als Vorlage unter `packaging/homebrew/`.
- README nennt Installation je Plattform, mit dem Hinweis auf die Modelle.
- Die veraltete README-Einleitung („Der aktuelle Stand ist das Grundgerüst") wird
  korrigiert — sie wird mit ausgeliefert.

## Nicht-Ziele

- **Kein AppImage.** Es braucht `appimagetool` und FUSE, erzeugt einen dritten
  Wartungspfad und ist erst sinnvoll, wenn jemand den Tarball benutzt hat. Die Roadmap
  nennt es; verschoben wird es hier mit Begründung, nicht stillschweigend.
- **Keine eigenen Repositories** (Homebrew-Tap, apt-Repository, PPA). Das wäre eine
  Betriebszusage: Hosting, Signierschlüssel, Aktualisierung. Die Formel liegt als
  Vorlage bei und wird in einen Tap kopiert, wenn es einen gibt.
- **Keine Kreuzkompilierung.** Jedes Ziel wird auf seinem eigenen Runner gebaut; ONNX
  Runtime wird von `ort-sys` nachgeladen und ist plattformspezifisch.
- **Keine Code-Signierung und Notarisierung.** Ein unsigniertes macOS-Binary löst
  Gatekeeper aus. Das ist eine Entscheidung mit Zertifikat und laufenden Kosten, nicht
  mit Code — und sie gehört dem Betreiber.
- **Keine Modellgewichte** im Paket.
- **Kein Docker-Image.** Ein Container ohne Modell wäre ein weiteres Artefakt, das
  niemanden weiterbringt.
- **Keine 32-Bit- oder Windows-Pakete.** Die Verfassung nennt macOS auf Apple Silicon
  und Linux auf x86_64/aarch64; alles andere wäre eine Zusage ohne Prüfung.

## Akzeptanzkriterien

- **AC-1** `tools/package.sh` erzeugt für ein gegebenes Binary, eine Version und ein Ziel
  ein Tarball mit dem Binary, `README.md`, `NOTICE` und `LICENSE`; die Namen enthalten
  Version und Ziel.
- **AC-2** Der Tarball entpackt sich in **ein** Verzeichnis, das Binary darin ist
  ausführbar (Recht 755), und die Dokumente liegen neben ihm. Kein Archiv, das Dateien
  ins aktuelle Verzeichnis streut.
- **AC-3** `tools/package.sh` erzeugt ein `.deb` mit gültigem `control`-Feld
  (Paketname, Version, Architektur, Maintainer, Beschreibung), das das Binary nach
  `/usr/bin/photopersons` legt und die Lizenzdateien unter
  `/usr/share/doc/photopersons/`.
- **AC-4** `SHA256SUMS` enthält für jedes erzeugte Artefakt genau eine Zeile mit
  korrekter Prüfsumme; ein Artefakt, das nicht entstand, steht nicht darin.
- **AC-5** Zwei Läufe über dasselbe Binary erzeugen bytegleiche Artefakte.
- **AC-6** Eine fehlende oder unbrauchbare Angabe (Binary fehlt, Version leer, Ziel
  unbekannt) wird mit Exit-Code ungleich 0 und einer Meldung abgelehnt, statt ein halbes
  Paket zu erzeugen.
- **AC-7** Der Workflow `.github/workflows/release.yml` läuft bei Tag `v*`, baut je Ziel,
  paketiert und hängt Tarball, `.deb` und `SHA256SUMS` an das GitHub-Release.
- **AC-8** Die README nennt für macOS und Linux den Weg zum Binary und sagt ausdrücklich,
  dass Modelle nicht im Paket sind.

## Abgleich mit der Verfassung

- **Layering:** keine Änderung am Rust-Code; Paketierung ist Werkzeug.
- **Austauschbarkeit:** unberührt — Modelle bleiben Konfiguration.
- **Lokal und offline:** Pakete enthalten keinen Netzwerkcode; Modelle kommen weiterhin
  zur Laufzeit aus der Konfiguration.
- **Datenschutz:** unberührt; ein Paket enthält keine Daten, nur das Programm.
- **Rust 2024:** unberührt. Das Paketwerkzeug ist Shell, kein Teil der Implementierung —
  wie die bestehenden Skripte unter `tools/`.
- **Performance:** unberührt.

## Definition of Done

- Test je Akzeptanzkriterium, Kennung als Kommentar direkt über dem Test
- `sdd lint` ohne Befund, `sdd gate pre-merge` grün
- README und Tech Spec nachgeführt
- Pull Request mit `Closes #43`

## Offene Punkte

1. **glibc-Abhängigkeit auf Linux.** Das Binary wird auf dem CI-Runner gebaut und bindet
   dessen glibc. Auf Ubuntu 24.04 gebaut heißt: läuft ab 24.04, nicht auf 22.04. Der
   `Depends`-Eintrag im `.deb` sagt das ausdrücklich, statt es zu verschweigen. Wer ältere
   Distributionen bedienen will, baut auf einem älteren Runner — eine Entscheidung, keine
   Einstellung.
2. **Keine Signierung.** `brew install` aus einem Tap akzeptiert unsignierte Binaries;
   ein direkt geladenes `.tar.gz` löst unter macOS Gatekeeper aus (`xattr -d
   com.apple.quarantine`). Das steht in der README, weil es sonst als Fehler des
   Programms erscheint.
3. **Reproduzierbarkeit über Rechner hinweg** ist nicht zugesagt, nur über Läufe auf
   demselben Rechner (AC-5). Benutzer- und Gruppenkennungen im Archiv hängen von der
   Umgebung ab. Eine Zusage darüber wäre eine eigene Entscheidung.
4. **Ein Tap existiert nicht.** Die Formel ist eine Vorlage; bis jemand einen Tap
   anlegt, ist `brew install` kein Weg. Die README sagt das, statt einen Befehl zu
   zeigen, der scheitert.
