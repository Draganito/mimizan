#!/usr/bin/env bash
# The demosaics of others are in the downloads and in no store package:
# AMaZE, RCD, LMMSE, DCB and DHT for a Bayer file, Markesteijn for X-Trans.
# They are the `ports` feature (crates/mimizan-cli/Cargo.toml). This looks
# at the built programs, whatever the build was asked for.
#
#   dist/check_ports.sh without <program>...
#       fails when a program holds a checkbox or a status line of one of
#       the six. A store package is made of programs that pass this.
#   dist/check_ports.sh with <mimizan-gui>...
#       fails when the window lacks one of the six checkboxes. A download
#       is made of a window that passes this, and it shows that the words
#       can be found in a program at all.
#
# The names alone are not looked for. The settings file keeps its keys,
# and the tag of a DNG another build wrote is still read.

set -euo pipefail

if [[ $# -lt 2 || ( "$1" != "with" && "$1" != "without" ) ]]; then
    echo "usage: dist/check_ports.sh with|without <program>..." >&2
    exit 2
fi
MODE=$1
shift

# The checkbox of each, as the window draws it.
BOXES=(
    "AMaZE demosaic"
    "RCD demosaic"
    "LMMSE demosaic"
    "DCB demosaic"
    "DHT demosaic"
    "Markesteijn demosaic"
)
# What the toolbar says while one of them works.
WORKING=(
    "demosaicing with AMaZE"
    "demosaicing with RCD"
    "demosaicing with LMMSE"
    "demosaicing with DCB"
    "demosaicing with DHT"
    "demosaicing with Markesteijn"
)

fail=0
for bin in "$@"; do
    [[ -f "$bin" ]] || { echo "ERROR: $bin missing" >&2; fail=1; continue; }
    if [[ "$MODE" == "without" ]]; then
        for words in "${BOXES[@]}" "${WORKING[@]}"; do
            if LC_ALL=C grep -a -q -F -e "$words" "$bin"; then
                echo "ERROR: $bin holds \"$words\"; a store package is built with --no-default-features" >&2
                fail=1
            fi
        done
        [[ "$fail" == 1 ]] || echo "==> $bin holds none of the demosaics of others"
    else
        for words in "${BOXES[@]}"; do
            if ! LC_ALL=C grep -a -q -F -e "$words" "$bin"; then
                echo "ERROR: $bin lacks \"$words\"; a download is built with the default features" >&2
                fail=1
            fi
        done
        [[ "$fail" == 1 ]] || echo "==> $bin holds the demosaics of others"
    fi
done

exit "$fail"
