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

def metadata() -> dict:
    raw = subprocess.run(
        ["cargo", "metadata", "--format-version", "1"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(raw)


def workspace_ids(meta: dict) -> set[str]:
    """Die eigenen Crates.

    Aus `workspace_members` statt aus einer Liste im Quelltext: Eine
    handgepflegte Liste veraltet, sobald ein Crate dazukommt, und dann stehen
    die eigenen Crates als Drittanbieter in der NOTICE — mit der Version des
    letzten Laufs. Genau das war mit `adapter-plugin` und `bench` passiert.
    """
    return set(meta.get("workspace_members", []))


def packages() -> list[dict]:
    meta = metadata()
    own = workspace_ids(meta)
    return sorted(
        (p for p in meta["packages"] if p["id"] not in own),
        key=lambda p: (p["name"].lower(), p["version"]),
    )


def render() -> str:
    third_party = packages()
    lines = [MARKER_BEGIN, "", f"Stand: {len(third_party)} Pakete, aus Cargo.lock.", ""]
    for package in third_party:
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
