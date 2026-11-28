"""Erzeugt die Liste der Drittanbieter-Pakete für die NOTICE-Datei.

Die Liste stammt aus `cargo metadata`, also aus dem aufgelösten Abhängigkeits-
graph und nicht aus dem, was in `Cargo.toml` steht. Damit erscheinen auch
mittelbare Abhängigkeiten, und die Angaben können nicht veralten, ohne dass
`Cargo.lock` sich ändert.

Aufruf:

    python3 tools/third-party-list.py            # Ausgabe nach stdout
    python3 tools/third-party-list.py --write    # Anhang in NOTICE ersetzen
"""

from __future__ import annotations

import json
import pathlib
import subprocess
import sys

MARKER_BEGIN = "<!-- third-party:begin -->"
MARKER_END = "<!-- third-party:end -->"
NOTICE = pathlib.Path(__file__).resolve().parent.parent / "NOTICE"

# Eigene Crates erscheinen nicht als Drittanbieter.
WORKSPACE = {
    "photopersons-domain",
    "photopersons-application",
    "photopersons-infrastructure",
    "photopersons-adapter-persistence",
    "photopersons-adapter-scan",
    "photopersons-adapter-sqlite",
    "photopersons-adapter-vision",
    "photopersons-cli",
}


def packages() -> list[dict]:
    raw = subprocess.run(
        ["cargo", "metadata", "--format-version", "1"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    metadata = json.loads(raw)
    return sorted(
        (p for p in metadata["packages"] if p["name"] not in WORKSPACE),
        key=lambda p: (p["name"].lower(), p["version"]),
    )


def render() -> str:
    lines = [MARKER_BEGIN, "", f"Stand: {len(packages())} Pakete, aus Cargo.lock.", ""]
    for package in packages():
        license_text = package.get("license") or "keine Angabe in Cargo.toml"
        lines.append(f"- `{package['name']} {package['version']}` — {license_text}")
    lines.append("")
    lines.append(MARKER_END)
    return "\n".join(lines)


def main(argv: list[str]) -> int:
    block = render()
    if "--write" in argv:
        text = NOTICE.read_text()
        start = text.index(MARKER_BEGIN)
        end = text.index(MARKER_END) + len(MARKER_END)
        NOTICE.write_text(text[:start] + block + text[end:])
        print(f"{NOTICE}: Anhang ersetzt ({len(packages())} Pakete)")
    else:
        print(block)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
