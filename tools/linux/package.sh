#!/bin/sh
# Usage: tools/linux/package.sh BINARY OUTPUT.tar.gz
# Packages an already-built Linux executable; does not invoke Cargo.
set -eu
repo=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
[ "$#" = 2 ] || { echo "usage: $0 BINARY OUTPUT.tar.gz" >&2; exit 1; }
[ -x "$1" ] || { echo "not executable: $1" >&2; exit 1; }
temp=$(mktemp -d)
name=$(basename "$2" .tar.gz)
stage="$temp/$name"
mkdir -p "$stage"
trap 'rm -rf "$temp"' EXIT HUP INT TERM
install -m 755 "$1" "$stage/renge-engine"
# The player, which exported games are made from.
player="$(dirname "$1")/renge-player"
[ ! -f "$player" ] || install -m 755 "$player" "$stage/renge-player"
# Steam's library, built beside the binary.
steam="$(dirname "$1")/libsteam_api.so"
[ ! -f "$steam" ] || install -m 755 "$steam" "$stage/libsteam_api.so"
# Steam Audio. (There is none for ARM: sound is panned there.)
sound="$(dirname "$1")/libphonon.so"
if [ -f "$sound" ]; then
    install -m 755 "$sound" "$stage/libphonon.so"
    cp "$repo/crates/renge-steam-audio/STEAM-AUDIO-LICENSE.txt" "$stage/"
else
    sound=
fi
# Players for the other systems, to export games for them.
if [ -f "$player" ] && [ -f "$steam" ]; then
    "$repo/tools/players.sh" keep Linux "$stage/renge-player" "$stage/libsteam_api.so" ${sound:+"$stage/libphonon.so"}
fi
"$repo/tools/players.sh" give Linux "$stage"
install -m 755 "$repo/install.sh" "$stage/install.sh"
cp "$repo/api-dump.json" "$stage/"
[ ! -f "$repo/README.md" ] || cp "$repo/README.md" "$stage/"
cp -R "$repo/materials" "$stage/materials"
for license in "$repo"/LICENSE*; do
    [ ! -f "$license" ] || cp "$license" "$stage/"
done
mkdir -p "$stage/assets/icons" "$stage/assets/linux"
cp "$repo"/assets/icons/renge-*.png "$repo/assets/icons/renge.svg" "$stage/assets/icons/"
cp "$repo/assets/linux/renge-engine.desktop" "$stage/assets/linux/"
[ ! -d "$repo/plugins" ] || cp -R "$repo/plugins" "$stage/plugins"
mkdir -p "$(dirname "$2")"
tar -czf "$2" -C "$temp" "$name"
