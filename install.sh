#!/bin/sh
# Install Renge Engine for the current user on Linux: uses a bundled binary or builds,
# then adds it to your PATH, your app launcher and your icon theme.

#   ./install.sh               install bundle (or build source) into ~/.local
#   ./install.sh --no-build    install the binary already in target/release
#   ./install.sh --prefix DIR  install somewhere else (default: ~/.local)
#   ./install.sh --uninstall   remove everything this script installed

# Your places, settings, sign-in and the downloaded Studio content
# (~/.local/share/renge, ~/.config/renge) are never touched.
set -eu

if [ "$(uname -s)" = Darwin ]; then
    echo "On macOS, build the app instead: tools/macos/bundle.sh (then move" >&2
    echo "target/macos/Renge Engine.app to Applications)." >&2
    exit 1
fi

prefix="$HOME/.local"
build=1
repo=$(cd "$(dirname "$0")" && pwd)
[ ! -f "$repo/renge-engine" ] || build=0
uninstall=0

while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) [ -n "${2-}" ] || { echo "--prefix needs a folder" >&2; exit 1; }
                  prefix="$2"; shift ;;
        --prefix=) echo "--prefix needs a folder" >&2; exit 1 ;;
        --prefix=*) prefix="${1#--prefix=}" ;;
        --no-build) build=0 ;;
        --uninstall) uninstall=1 ;;
        -h|--help) sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown option: $1 (see --help)" >&2; exit 1 ;;
    esac
    shift
done

case "$prefix" in
    /*) ;;
    *) prefix="$PWD/$prefix" ;;
esac
# Reject characters that cannot safely appear in the generated launcher.
case "$prefix" in
    *'"'*|*'$'*|*'`'*|*'\'*|*'%'*|*'
'*) echo "unsupported character in installation prefix" >&2; exit 1 ;;
esac
bindir="$prefix/bin"
libdir="$prefix/lib/renge-engine"
appdir="$prefix/share/applications"
icondir="$prefix/share/icons/hicolor"
sizes="16 24 32 48 64 128 256 512"

refresh() {
    # Let the desktop notice the launcher and icons; all of these are optional.
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$appdir" 2>/dev/null || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$icondir" 2>/dev/null || true
    for k in kbuildsycoca6 kbuildsycoca5; do
        command -v "$k" >/dev/null 2>&1 && { "$k" >/dev/null 2>&1 || true; break; }
    done
    return 0
}

if [ "$uninstall" = 1 ]; then
    rm -f "$bindir/renge-engine" "$appdir/renge-engine.desktop"
    rm -f "$libdir/renge-engine" "$libdir/renge-player" "$libdir/libsteam_api.so" "$libdir/libphonon.so" "$libdir/STEAM-AUDIO-LICENSE.txt" "$libdir/api-dump.json"
    rm -rf "${libdir:?}/plugins" "${libdir:?}/players" "${libdir:?}/materials"
    rmdir "$libdir" 2>/dev/null || true
    for s in $sizes; do rm -f "$icondir/${s}x${s}/apps/renge-engine.png"; done
    rm -f "$icondir/scalable/apps/renge-engine.svg"
    refresh
    echo "Renge Engine uninstalled from $prefix"
    exit 0
fi

if [ "$build" = 1 ]; then
    cargo=$(command -v cargo || true)
    [ -n "$cargo" ] || [ ! -x "$HOME/.cargo/bin/cargo" ] || cargo="$HOME/.cargo/bin/cargo"
    if [ -z "$cargo" ]; then
        echo "cargo not found: install stable Rust (https://rustup.rs) and try again" >&2
        exit 1
    fi
    (cd "$repo" && "$cargo" build --release --locked --bin renge-engine --bin renge-player -p renge -p renge-player)
fi

target=${CARGO_TARGET_DIR:-target}
case "$target" in
    /*) ;;
    *) target="$repo/$target" ;;
esac
bin="$target/release/renge-engine"
[ ! -f "$repo/renge-engine" ] || bin="$repo/renge-engine"
if [ ! -x "$bin" ]; then
    echo "no build found at $bin (run without --no-build)" >&2
    exit 1
fi

# The binary and the API dump it reads at runtime live together, so the
# install keeps working after this folder is moved or deleted.
mkdir -p "$bindir" "$libdir" "$appdir"
install -m 755 "$bin" "$libdir/renge-engine.new"
mv -f "$libdir/renge-engine.new" "$libdir/renge-engine"
# The player, which exported games are made from.
player="$(dirname "$bin")/renge-player"
if [ -f "$player" ]; then
    install -m 755 "$player" "$libdir/renge-player.new"
    mv -f "$libdir/renge-player.new" "$libdir/renge-player"
fi
# Steam's library, which the binary looks for beside itself. (A build without
# the steam feature has none.)
steam="$(dirname "$bin")/libsteam_api.so"
if [ -f "$steam" ]; then
    install -m 755 "$steam" "$libdir/libsteam_api.so.new"
    mv -f "$libdir/libsteam_api.so.new" "$libdir/libsteam_api.so"
fi
# Steam Audio, for 3D sound. (There is none for ARM.)
sound="$(dirname "$bin")/libphonon.so"
if [ -f "$sound" ]; then
    install -m 755 "$sound" "$libdir/libphonon.so.new"
    mv -f "$libdir/libphonon.so.new" "$libdir/libphonon.so"
    license="$repo/STEAM-AUDIO-LICENSE.txt"
    [ -f "$license" ] || license="$repo/crates/renge-steam-audio/STEAM-AUDIO-LICENSE.txt"
    install -m 644 "$license" "$libdir/STEAM-AUDIO-LICENSE.txt"
fi
install -m 644 "$repo/api-dump.json" "$libdir/api-dump.json"
rm -rf "$libdir/plugins"
if [ -d "$repo/plugins" ]; then
    cp -R "$repo/plugins" "$libdir/plugins"
fi
# The pictures of the built-in materials.
rm -rf "${libdir:?}/materials"
cp -R "$repo/materials" "$libdir/materials"
# Players for other systems, to export games for them.
rm -rf "${libdir:?}/players"
if [ -d "$repo/players" ]; then
    cp -R "$repo/players" "$libdir/players"
fi

cat > "$bindir/renge-engine" <<EOF
#!/bin/sh
# Installed by Renge Engine's install.sh; ./install.sh --uninstall removes it.
: "\${RENGE_API_DUMP:=$libdir/api-dump.json}"
: "\${RENGE_SUITE_PLUGINS_DIR:=$libdir/plugins}"
export RENGE_API_DUMP RENGE_SUITE_PLUGINS_DIR
exec "$libdir/renge-engine" "\$@"
EOF
chmod 755 "$bindir/renge-engine"

for s in $sizes; do
    install -D -m 644 "$repo/assets/icons/renge-$s.png" "$icondir/${s}x${s}/apps/renge-engine.png"
done
install -D -m 644 "$repo/assets/icons/renge.svg" "$icondir/scalable/apps/renge-engine.svg"

# Point the launcher at the full path, so it works even when $bindir
# isn't on the desktop session's PATH.
while IFS= read -r line; do
    case "$line" in
        Exec=renge-engine*) printf 'Exec="%s/renge-engine"%s\n' "$bindir" "${line#Exec=renge-engine}" ;;
        *) printf '%s\n' "$line" ;;
    esac
done < "$repo/assets/linux/renge-engine.desktop" > "$appdir/renge-engine.desktop"
chmod 644 "$appdir/renge-engine.desktop"

refresh

echo "Renge Engine installed to $prefix"
case ":$PATH:" in
    *":$bindir:"*) echo "run it from your app launcher, or type: renge-engine" ;;
    *) echo "run it from your app launcher, or add $bindir to your PATH to type: renge-engine" ;;
esac
