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

# Tech Spec — Installierbare Pakete (`packaging`)

Setzt das PRD `docs/prd/packaging.md` um. Die Verfassung hat Vorrang; diese Tech Spec
darf sie präzisieren, nie lockern.

## Architektur

```text
Tag v* ──► release.yml ──┬─ ubuntu-latest ──► cargo build --release ──► package.sh ──► .tar.gz + .deb
                         └─ macos-latest  ──► cargo build --release ──► package.sh ──► .tar.gz + .formel
                                                  │
                                                  ▼
                                     publish: eine SHA256SUMS, gh release upload
```

Drei Teile mit klarer Grenze:

- **`tools/package.sh`** kennt nur drei Eingaben (Binary, Version, Ziel) und ein
  Ausgabeverzeichnis. Es weiß nichts von GitHub, Tags oder Jobs — damit ist es lokal
  ausführbar und in Tests prüfbar.
- **`tools/deb.py`** schreibt das ar-Archiv. Es ist die einzige Stelle, an der das
  `.deb`-Format vorkommt.
- **`release.yml`** verbindet beides mit einem Tag. Es enthält keine Formatkenntnis.

Warum Shell und Python, wo die Verfassung Rust verlangt: Das ist Werkzeug, keine
Implementierung. `tools/` enthält bereits Python (`model-fixture.py`,
`third-party-list.py`); Paketierung ist kein Teil des Programms und wird nicht
ausgeliefert.

**Kein `ar`.** Das `ar` von macOS fügt beim Anlegen ein `__.SYMDEF`-Verzeichnis ein — im
ar-Format eines Debian-Pakets hat das nichts zu suchen, und `dpkg-deb` fehlt unter macOS
zum Gegenprüfen. Getestet und verworfen; deshalb schreibt `deb.py` die 60-Byte-Köpfe
selbst.

**Kein `dpkg-deb` zum Bauen**, aber zum Prüfen: Der Linux-Job ruft `dpkg-deb --info` und
`--contents` auf. Was der Workflow behauptet, prüft dort ein Werkzeug, das es wissen muss.

## Schnittstellen

`tools/package.sh`:

| Angabe | Pflicht | Bedeutung |
|---|---|---|
| `--binary` | ja | Pfad zum gebauten Binary |
| `--version` | ja | `X.Y.Z`, ohne `v` |
| `--target` | ja | `aarch64-apple-darwin`, `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu` |
| `--out` | ja | Ausgabeverzeichnis, wird angelegt |
| `--maintainer` | nein | `Maintainer`-Feld des `.deb` |

Ausgabe (Pfade auf stdout, je einer pro Zeile):

```text
photopersons-<version>-<target>.tar.gz
photopersons_<version>_<arch>.deb      nur bei *-linux-*
SHA256SUMS
```

Exit-Code 2 bei unbrauchbaren Angaben, mit Meldung auf stderr. Es wird geprüft, **bevor**
etwas geschrieben wird: Binary vorhanden und ausführbar, Version wohlgeformt, Ziel bekannt,
`README.md`/`NOTICE`/`LICENSE` vorhanden.

**Aufbau des Tarballs**

```text
photopersons-<version>-<target>/
    photopersons     (0755)
    README.md
    NOTICE
    LICENSE
```

Eine Wurzel, darin flach. Kein `bin/` — das Archiv ersetzt keine Paketverwaltung, es ist
ein Archiv zum Auspacken.

**Aufbau des `.deb`**

```text
debian-binary          "2.0\n"
control.tar.gz         ./control
data.tar.gz            ./usr/bin/photopersons              0755
                       ./usr/share/doc/photopersons/{README.md,NOTICE,LICENSE}  0644
```

`Architecture` wird abgebildet: `x86_64` → `amd64`, `aarch64` → `arm64`. `Depends` nennt
**keine** glibc-Version: Sie hängt vom Runner ab, und ein geratener Eintrag wäre schlimmer
als keiner. Das PRD nennt die Folge offen.

**Determinismus.** Alle Zeitstempel im Archiv sind `2020-01-01T00:00:00Z`, gzip schreibt
`mtime=0` (`gzip -n`), die Einträge sind sortiert, `uid`/`gid` auf beiden Plattformen `0`.
Benutzer- und Gruppen**namen** bleiben die der Umgebung (`zb_bamboo staff` lokal,
`runner` in CI) — deshalb gilt AC-5 nur für Läufe auf demselben Rechner, wie im PRD unter
offene Punkte festgehalten.

**Rechte.** `deb.py` verdichtet die Rechte auf zwei Werte: `0755` (Verzeichnis oder Datei
mit irgendeinem Ausführungsbit) und `0644`. Die Rechte des Quellbaums zu übernehmen wäre
falsch — ein Binary, das sein Ausführungsrecht verliert, wäre installiert und trotzdem
nicht startbar. Im ersten Durchlauf war genau das der Fall; der Test hat es gefunden.

## Datenmodell

Keine Daten. Keine Schemaänderung. Das Paket enthält das Binary und drei Dokumente.

## Umsetzung der Akzeptanzkriterien

| AC | Umsetzung | Test |
|---|---|---|
| AC-1 | `package.sh` kopiert Binary und Dokumente, benennt nach Version und Ziel | `tarball_carries_version_target_and_documents` |
| AC-2 | Wurzelverzeichnis als einziger Pfadbestandteil, `chmod 755` | `tarball_has_single_root_and_executable_binary` |
| AC-3 | `control`-Datei in `deb.py`, `_mode()` für die Rechte | `deb_has_control_and_expected_paths` |
| AC-4 | Prüfsummen über die tatsächlich entstandenen Dateien | `checksums_cover_exactly_the_artifacts`, `macos_target_has_no_deb_entry` |
| AC-5 | feste Zeitstempel, `gzip -n`, sortierte Einträge | `two_runs_are_byte_identical` |
| AC-6 | Prüfungen vor dem ersten Schreiben, Exit 2 | `missing_or_invalid_input_is_rejected` |
| AC-7 | `release.yml` mit Tag-Auslöser, Matrix, `gh release upload` | `release_workflow_runs_on_tag_and_publishes` |
| AC-8 | README-Abschnitt „Installieren" und „Modelle" | `readme_documents_install_and_missing_models` |

AC-8 prüft zusätzlich, dass die alte Einleitung („Der aktuelle Stand ist das
Grundgerüst") verschwunden ist — sie wurde mit ausgeliefert und behauptete etwas Unwahres.

## Sicherheit

- **Das Paket enthält keine Daten**, nur das Programm und die Lizenzunterlagen.
- **Keine Modelle** — Gewichte sind lizenzrechtlich nicht frei weitergebbar und gehören
  nicht in ein öffentliches Artefakt.
- **Prüfsummen** liegen jedem Release bei; wer will, gleicht gegen die Quelle ab.
- **Keine Signierung** (PRD, Nicht-Ziele). Die README nennt die Folge unter macOS
  ausdrücklich, damit Gatekeeper nicht als Fehler des Programms erscheint.
- **Der Workflow hat `contents: write`** — nötig für `gh release upload`, und genau
  deshalb steht in derselben Datei nichts, was von außen gesteuert wird: kein
  `pull_request_target`, kein Ausführen von Skripten aus dem Tag-Inhalt.

## Offene Punkte

- **glibc:** Der Linux-Build bindet die glibc des Runners (Ubuntu 24.04). Ältere
  Distributionen scheitern mit einer Abhängigkeitsmeldung. Wer mehr Reichweite braucht,
  baut auf einem älteren Image — eine bewusste Entscheidung, keine Einstellung.
- **Kein Tap, kein apt-Repository.** Beides wäre eine Betriebszusage. Die Formel liegt
  als Vorlage bei und wird beim Release mit korrekter Prüfsumme erzeugt.
- **AppImage** ist nicht gebaut; Begründung im PRD.
- **`Depends` im `.deb`** nennt keine glibc-Mindestversion. Nachrüstbar, sobald die
  Bauumgebung festgelegt ist statt „was der Runner gerade hat".
- **Das Release wird automatisch angelegt**, wenn es fehlt, und vor 1.0 als `prerelease`
  markiert. Wer eine andere Markierung will, muss sie nach dem Lauf setzen oder den
  Workflow ändern.
