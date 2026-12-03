#!/usr/bin/env bash
# Baut die auslieferbaren Artefakte eines Ziels.
#
#   tools/package.sh --binary target/release/photopersons \
#                    --version 0.1.0 \
#                    --target aarch64-apple-darwin \
#                    --out dist
#
# Ergebnis im Zielverzeichnis:
#   photopersons-<version>-<target>.tar.gz
#   photopersons_<version>_<arch>.deb      (nur Linux)
#   SHA256SUMS
#
# Zwei Eigenschaften sind Absicht und werden geprüft:
#   * Zwei Läufe über dasselbe Binary ergeben bytegleiche Dateien.
#   * Ein fehlender oder unbrauchbarer Parameter erzeugt kein halbes Paket.
set -euo pipefail

FIXED_DATE="202001010000"
DEFAULT_MAINTAINER="ZHENG Robert <zheng.bote@googlemail.com>"

binary=""
version=""
target=""
out=""
maintainer="$DEFAULT_MAINTAINER"

die() {
    printf 'package.sh: %s\n' "$1" >&2
    exit 2
}

usage() {
    sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
}

while [ $# -gt 0 ]; do
    case "$1" in
        --binary|--version|--target|--out|--maintainer)
            [ $# -ge 2 ] || die "$1 verlangt einen Wert"
            case "$1" in
                --binary) binary="$2" ;;
                --version) version="$2" ;;
                --target) target="$2" ;;
                --out) out="$2" ;;
                --maintainer) maintainer="$2" ;;
            esac
            shift 2
            ;;
        -h|--help) usage ;;
        *) die "unbekannte Angabe: $1" ;;
    esac
done

[ -n "$binary" ] || die "--binary fehlt"
[ -n "$version" ] || die "--version fehlt"
[ -n "$target" ] || die "--target fehlt"
[ -n "$out" ] || die "--out fehlt"

# Ein Paket mit falscher Version im Namen ist schlimmer als keines: Es sieht
# aus wie ein Beleg und ist keiner.
printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.+-]+)?$' \
    || die "keine Version der Form X.Y.Z: $version"

case "$target" in
    aarch64-apple-darwin|aarch64-unknown-linux-gnu|x86_64-unknown-linux-gnu) ;;
    *) die "unbekanntes Ziel: $target (erlaubt: aarch64-apple-darwin, aarch64-unknown-linux-gnu, x86_64-unknown-linux-gnu)" ;;
esac

[ -f "$binary" ] || die "Binary nicht gefunden: $binary"
[ -x "$binary" ] || die "Binary ist nicht ausführbar: $binary"

root="$(cd "$(dirname "$0")/.." && pwd)"
for document in README.md NOTICE LICENSE; do
    [ -f "$root/$document" ] || die "Dokument fehlt: $document"
done

mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

name="photopersons-$version-$target"
stage="$work/$name"
mkdir -p "$stage"
cp "$binary" "$stage/photopersons"
chmod 755 "$stage/photopersons"
for document in README.md NOTICE LICENSE; do
    cp "$root/$document" "$stage/$document"
done

# Feste Zeitstempel: Ohne sie steckt der Bauzeitpunkt im Archiv und die
# Prüfsumme ändert sich bei jedem Lauf (AC-5).
find "$work" -exec touch -t "$FIXED_DATE" {} +

tarball="$out/$name.tar.gz"
# `-n` unterdrückt den Zeitstempel im gzip-Kopf, `COPYFILE_DISABLE` verhindert
# AppleDouble-Einträge (`._*`) im Archiv unter macOS.
( cd "$work" && COPYFILE_DISABLE=1 tar -cf - "$name" ) | gzip -n -9 > "$tarball"

artifacts="$tarball"

case "$target" in
    *linux*)
        case "$target" in
            x86_64-*) arch="amd64" ;;
            aarch64-*) arch="arm64" ;;
            *) die "keine Debian-Architektur für $target" ;;
        esac

        control="$work/control"
        data="$work/data"
        mkdir -p "$control" "$data/usr/bin" "$data/usr/share/doc/photopersons"
        cp "$binary" "$data/usr/bin/photopersons"
        chmod 755 "$data/usr/bin/photopersons"
        for document in README.md NOTICE LICENSE; do
            cp "$root/$document" "$data/usr/share/doc/photopersons/$document"
        done

        # `Depends` nennt die glibc-Mindestversion nicht: Sie hängt vom Runner
        # ab und wird im Release-Workflow geprüft, nicht hier geraten.
        cat > "$control/control" <<EOF
Package: photopersons
Version: $version
Architecture: $arch
Maintainer: $maintainer
Section: graphics
Priority: optional
Homepage: https://github.com/Zheng-Bote/PhotoPersons
Description: Lokale Gesichtserkennung fuer grosse Fotobestaende
 Findet Gesichter, gruppiert sie, benennt Personen und ordnet neue Fotos zu.
 Vollstaendig lokal: kein Netzwerk, keine Cloud, keine Telemetrie.
 .
 Modelle sind nicht enthalten; der Pfad steht in models.detector und
 models.embedding der Konfiguration.
EOF

        deb="$out/photopersons_${version}_${arch}.deb"
        python3 "$root/tools/deb.py" "$deb" "$control" "$data"
        artifacts="$artifacts
$deb"
        ;;
esac

# Eine Zeile je Artefakt, das wirklich entstand (AC-4). `sha256sum` gibt es
# nicht überall; `shasum` ist der Weg auf macOS.
sums="$out/SHA256SUMS"
: > "$sums"
printf '%s\n' "$artifacts" | while IFS= read -r artifact; do
    [ -n "$artifact" ] || continue
    if command -v sha256sum >/dev/null 2>&1; then
        ( cd "$out" && sha256sum "$(basename "$artifact")" )
    else
        ( cd "$out" && shasum -a 256 "$(basename "$artifact")" )
    fi
done >> "$sums"

printf '%s\n' "$artifacts"
