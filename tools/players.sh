#!/bin/sh
# The players that games for other systems are made from (File > Export Game).
#   tools/players.sh keep PLATFORM PLAYER STEAM_LIBRARY [SOUND_LIBRARY]
#       puts a built player into target/players/PLATFORM, packed
#   tools/players.sh give PLATFORM FOLDER
#       copies the ones for every other platform into FOLDER/players
# PLATFORM is Windows, macOS or Linux. The packaging scripts run both, so build
# for one system, then the next: each app gets the players made before it. To
# put in one made on another computer, copy its target/players folder here.
set -eu
repo=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
kept="${repo:?}/target/players"
case "$2" in Windows|macOS|Linux) ;; *) echo "unknown platform: $2" >&2; exit 1 ;; esac
case "$1" in
    keep)
        temp=$(mktemp -d)
        trap 'rm -rf "${temp:?}"' EXIT HUP INT TERM
        for file in "$3" "$4" ${5:+"$5"}; do cp "$file" "$temp/"; done
        player="$temp/$(basename "$3")"
        "$repo/tools/plain-paths.sh" "$player"
        # (changing it broke its signature)
        [ "$2" != macOS ] || codesign --force --sign - "$player"
        mkdir -p "$kept/$2"
        for file in "$temp"/*; do gzip -9 -n -c "$file" > "$kept/$2/$(basename "$file").gz"; done ;;
    give)
        # (the folder is a package being made: it has none yet)
        for platform in Windows macOS Linux; do
            [ "$platform" != "$2" ] || continue
            if [ -d "$kept/$platform" ]; then
                mkdir -p "$3/players/$platform"
                cp "$kept/$platform"/*.gz "$3/players/$platform/"
            else
                echo "note: without the player for $platform, which hasn't been built here" >&2
            fi
        done ;;
    *) echo "keep or give?" >&2; exit 1 ;;
esac
