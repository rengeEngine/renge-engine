#!/bin/sh
# Builds the portable Windows x64 version on macOS or Linux:
#   tools/windows/portable.sh [OUTPUT.zip] [--no-build]
# Needs `rustup target add x86_64-pc-windows-msvc`, `cargo install cargo-xwin`
# and LLVM (clang-cl, llvm-lib, llvm-rc); cargo-xwin fetches Microsoft's SDK
# the first time. The C runtime is linked in, so nothing has to be installed.
set -eu
repo=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
out="$repo/dist/renge-engine-windows-x64-portable.zip"
build=1
for arg in "$@"; do
    case "$arg" in
        --no-build) build= ;;
        /*) out=$arg ;;
        *) out="$PWD/$arg" ;;
    esac
done
cd "$repo"
target=x86_64-pc-windows-msvc
if [ -n "$build" ]; then
    [ ! -d /opt/homebrew/opt/llvm/bin ] || PATH="/opt/homebrew/opt/llvm/bin:$PATH"
    export PATH RUSTFLAGS="-C target-feature=+crt-static"
    cargo xwin build --release --locked --target "$target" -p renge -p renge-player
fi
from="target/$target/release"
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT HUP INT TERM
stage="$temp/Renge Engine"
mkdir -p "$stage" "$(dirname "$out")"
cp "$from/renge-engine.exe" "$from/renge-player.exe" "$from/steam_api64.dll" "$from/phonon.dll" api-dump.json "$stage/"
cp crates/renge-steam-audio/STEAM-AUDIO-LICENSE.txt "$stage/"
cp -R plugins "$stage/plugins"
cp -R materials "$stage/materials"
mkdir "$stage/examples" "$stage/guides"
cp examples/*.renge "$stage/examples/"
cp docs/CHAT.md docs/SHADERS.md docs/MATERIALS.md docs/CUSTOM-ASSETS.md docs/ANIMATION.md docs/MOVEMENT.md docs/EXPORT.md docs/SERVICES.md docs/STEAM.md docs/AUDIO.md "$stage/guides/"
"$repo/tools/plain-paths.sh" "$stage/renge-engine.exe" "$stage/renge-player.exe"
"$repo/tools/players.sh" keep Windows "$stage/renge-player.exe" "$stage/steam_api64.dll" "$stage/phonon.dll"
"$repo/tools/players.sh" give Windows "$stage"
if LC_ALL=C grep -rlF "$HOME" "$stage"; then
    echo "the files above still name $HOME" >&2
    exit 1
fi
for license in LICENSE*; do
    [ ! -f "$license" ] || cp "$license" "$stage/"
done
# (Notepad's line endings)
awk '{ printf "%s\r\n", $0 }' tools/windows/portable-readme.txt > "$stage/README.txt"
rm -f "$out"
(cd "$temp" && zip -qr -X "$out" "Renge Engine" -x '*.DS_Store')
echo "$out"
