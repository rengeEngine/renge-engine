#!/bin/sh
# Usage: tools/plain-paths.sh PROGRAM...
set -eu
# The compiler leaves the paths of source files in the programs, and with them
# the builder's user name. Same length, so nothing in the files moves.
# The source folder's own name goes the same way, and so does the one message
# of rbx_types that names another engine.
repo=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
HOME="$HOME" repo="$repo" LC_ALL=C perl -0777 -pi -e '
    BEGIN {
        $home = $ENV{HOME}; ($blank = $home) =~ s{([^/]+)$}{"x" x length $1}e;
        ($name) = $ENV{repo} =~ m{([^/]+)$};
        $plain = substr("renge-engine" . "-" x length $name, 0, length $name);
    }
    s/\Q$home\E/$blank/g;
    s{(?<=[/\\])\Q$name\E(?=[/\\A-Z.])}{$plain}g;
    s/a Roblox referent/an Instance\x27s Ref/g' "$@"
if LC_ALL=C grep -lF "$HOME" "$@"; then
    echo "the files above still name $HOME" >&2
    exit 1
fi
