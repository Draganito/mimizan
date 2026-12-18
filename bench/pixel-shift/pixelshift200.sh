#!/bin/sh
# The 109 pixel-shift series of PixelShift200 (Qian et al., ICCP 2022,
# CC BY 4.0; Sony A7R III), fetched from Hugging Face and put together by
# assemble.py, for `mosaic_lokal -- --shift`.
#
#     sh bench/pixel-shift/pixelshift200.sh testdata/shift
#
# Writes DIR/ps200/pixelshift_N_K.ARW (37 GB), DIR/ps200_NNN.ppm, .pgm and
# .still.pgm (42 GB) and DIR/ps200.log with what assemble.py printed. A
# file that is there is not fetched again, a series that is there is not
# put together again.
set -eu
dir=${1:?where to}
here=$(cd "$(dirname "$0")" && pwd)
from=https://huggingface.co/datasets/guochengqian/PixelShift200/resolve/main/PixelShift200_RawFiles/ARW
mkdir -p "$dir/ps200"
for n in $(seq 1 109); do
    for k in 1 2 3 4; do
        echo "pixelshift_${n}_$k.ARW"
    done
done | (
    cd "$dir/ps200"
    xargs -P 6 -I{} sh -c "test -s {} || { curl -sfL --retry 5 -o {}.part $from/{} && mv {}.part {}; } || echo 'not fetched: {}' >&2"
)
seq 1 109 | xargs -P "${JOBS:-3}" -I{} sh -c '
    out=$(printf "%s/ps200_%03d" "$1" {})
    test -s "$out.still.pgm" && exit 0
    in="$1/ps200/pixelshift_{}"
    python3 "$2/assemble.py" "$out" "${in}_1.ARW" "${in}_2.ARW" "${in}_3.ARW" "${in}_4.ARW" > "$out.log" 2>&1 || true
' sh "$dir" "$here"
for n in $(seq 1 109); do
    out=$(printf "%s/ps200_%03d" "$dir" "$n")
    echo "== ps200_$(printf %03d "$n")"
    cat "$out.log"
done > "$dir/ps200.log"
