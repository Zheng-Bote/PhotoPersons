#!/usr/bin/env python3
"""Baut ein .deb ohne dpkg-deb.

Warum nicht `ar`? Das `ar` von macOS fügt ein `__.SYMDEF`-Verzeichnis ein, das
im ar-Format eines Debian-Pakets nichts zu suchen hat — das Paket wäre
unbrauchbar, und `dpkg-deb` gibt es unter macOS nicht zum Nachprüfen. Deshalb
schreibt dieses Skript das ar-Archiv selbst: rund zwanzig Zeilen, dafür
überall dasselbe Ergebnis.

Warum Determinismus? Ein Paket, dessen Prüfsumme sich bei jedem Bau ändert,
taugt nicht als Beleg. Alle Zeitstempel sind fest, alle Kennungen 0, alle
Einträge sortiert.

Aufruf:
    deb.py <ziel.deb> <control-verzeichnis> <daten-verzeichnis>

Das Datenverzeichnis bildet die Wurzel des Systems ab (`usr/bin/...`). Das
control-Verzeichnis enthält mindestens `control`.
"""

from __future__ import annotations

import gzip
import io
import os
import sys
import tarfile

# 2020-01-01T00:00:00Z: fest, damit zwei Läufe dasselbe Archiv ergeben.
FIXED_MTIME = 1_577_836_800
# Das Format verlangt den Vermerk `2.0` als erste Datei jedes .deb.
DEBIAN_BINARY = b"2.0\n"


def _sorted_entries(root: str) -> list[tuple[str, str]]:
    """Alle Dateien und Verzeichnisse unter `root`, relativ und sortiert."""
    entries: list[tuple[str, str]] = []
    for directory, subdirs, files in os.walk(root):
        subdirs.sort()
        relative_dir = os.path.relpath(directory, root)
        prefix = "" if relative_dir == "." else relative_dir + "/"
        entries.append((prefix, directory))
        for name in sorted(files):
            entries.append((prefix + name, os.path.join(directory, name)))
    return entries


def _mode(source: str) -> int:
    """Rechte eines Eintrags, auf zwei Werte verdichtet.

    Ausführbar oder nicht — mehr unterscheidet ein Paket nicht. Die Rechte des
    Quellbaums zu übernehmen wäre falsch: Ein Binary, das unterwegs sein
    Ausführungsrecht verliert, wäre installiert und trotzdem nicht startbar.
    """
    if os.path.isdir(source):
        return 0o755
    executable = os.stat(source).st_mode & 0o111
    return 0o755 if executable else 0o644


def _tarball(root: str) -> bytes:
    """Ein gzip-tar.gz mit festen Metadaten, Pfaden als `./…`."""
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.GNU_FORMAT) as archive:
        for name, source in _sorted_entries(root):
            info = tarfile.TarInfo(name="./" + name if name else "./")
            info.mtime = FIXED_MTIME
            info.uid = 0
            info.gid = 0
            info.uname = "root"
            info.gname = "root"
            if os.path.isdir(source):
                info.type = tarfile.DIRTYPE
                info.mode = _mode(source)
                archive.addfile(info)
                continue
            with open(source, "rb") as handle:
                payload = handle.read()
            info.type = tarfile.REGTYPE
            info.mode = _mode(source)
            info.size = len(payload)
            archive.addfile(info, io.BytesIO(payload))

    # mtime=0 im gzip-Kopf: Ohne das steckt die Uhrzeit im Archiv und die
    # Prüfsumme ändert sich bei jedem Bau.
    packed = io.BytesIO()
    with gzip.GzipFile(fileobj=packed, mode="wb", mtime=0, compresslevel=9) as gz:
        gz.write(raw.getvalue())
    return packed.getvalue()


def _ar_member(header: io.BytesIO, name: str, payload: bytes) -> None:
    """Ein Eintrag im ar-Format: 60 Byte Kopf, dann Daten, auf gerade Länge."""
    if len(name) > 15:
        raise SystemExit(f"deb.py: Name zu lang fürs ar-Format: {name}")
    header.write(name.ljust(16).encode("ascii"))
    header.write(str(FIXED_MTIME).ljust(12).encode("ascii"))
    header.write("0".ljust(6).encode("ascii"))
    header.write("0".ljust(6).encode("ascii"))
    header.write("100644".ljust(8).encode("ascii"))
    header.write(str(len(payload)).ljust(10).encode("ascii"))
    header.write(b"`\n")
    header.write(payload)
    if len(payload) % 2:
        header.write(b"\n")


def write_deb(target: str, control_dir: str, data_dir: str) -> None:
    for required in ("control",):
        if not os.path.isfile(os.path.join(control_dir, required)):
            raise SystemExit(f"deb.py: {required} fehlt in {control_dir}")
    if not os.path.isdir(data_dir):
        raise SystemExit(f"deb.py: Datenverzeichnis fehlt: {data_dir}")

    archive = io.BytesIO()
    archive.write(b"!<arch>\n")
    _ar_member(archive, "debian-binary", DEBIAN_BINARY)
    _ar_member(archive, "control.tar.gz", _tarball(control_dir))
    _ar_member(archive, "data.tar.gz", _tarball(data_dir))

    with open(target, "wb") as handle:
        handle.write(archive.getvalue())


def main(argv: list[str]) -> int:
    if len(argv) != 4:
        print(__doc__.strip().splitlines()[-3:][0], file=sys.stderr)
        print("Aufruf: deb.py <ziel.deb> <control-verzeichnis> <daten-verzeichnis>",
              file=sys.stderr)
        return 2
    write_deb(argv[1], argv[2], argv[3])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
