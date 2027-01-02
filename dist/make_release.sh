#!/usr/bin/env bash
# Builds the release artefacts for mimizan.
#
# Result (always under dist/, not committed):
#   dist/mimizan_<version>_amd64.deb                 the programs, cameras/, look/,
#                                                     lensfun/, desktop file, README, license,
#                                                     third-party/
#   dist/mimizan-<version>-x86_64-linux.tar.gz       the same as a plain tarball
#
# Usage:  dist/make_release.sh [--skip-build]
#
# One-time prerequisite for the .deb:  cargo install cargo-deb --locked

set -euo pipefail

PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$PROJECT_DIR/target}"
CLI="$TARGET_DIR/dist/mimizan"
GUI="$TARGET_DIR/dist/mimizan-gui"

if [[ "${1:-}" != "--skip-build" ]]; then
    echo "==> cargo build --profile dist"
    (cd "$PROJECT_DIR" && cargo build --profile dist -p mimizan-cli -p mimizan-gui)
fi
for b in "$CLI" "$GUI"; do
    [[ -x "$b" ]] || { echo "ERROR: $b missing"; exit 1; }
    echo "==> binary: $b ($(du -h "$b" | cut -f1))"
done
# The download carries the demosaics of others. A window built for a
# store package does not, and is not packed here.
"$PROJECT_DIR/dist/check_ports.sh" with "$GUI"

VERSION=$("$CLI" --version | awk '{print $2}')
[[ -n "$VERSION" ]] || { echo "ERROR: could not read version"; exit 1; }
echo "==> version $VERSION"

# Smoke test: the synthetic bench must run without any input files and
# report finite numbers (512 is the smallest size the wedge insets allow).
SMOKE=$("$CLI" measure synth --scene wedge --size 512 --json) || { echo "ERROR: measure synth failed"; exit 1; }
if grep -qiE '"rmse[a-z_]*":\s*(null|"?NaN"?)' <<<"$SMOKE"; then
    echo "ERROR: measure synth reported NaN"; exit 1
fi

# --- tarball -----------------------------------------------------------------
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
NAME="mimizan-$VERSION${MIMIZAN_RC:-}-x86_64-linux"
mkdir -p "$STAGE/$NAME"
cp "$CLI" "$GUI" "$STAGE/$NAME/"
cp -r "$PROJECT_DIR/cameras" "$PROJECT_DIR/look" "$PROJECT_DIR/lensfun" "$STAGE/$NAME/"
cp "$PROJECT_DIR/README.md" "$PROJECT_DIR/LICENSE" "$STAGE/$NAME/"
# The libraries of others the programs link, and the license text one of
# them asks to travel with them.
cp -r "$PROJECT_DIR/dist/third-party" "$STAGE/$NAME/"
cp "$PROJECT_DIR/dist/mimizan-gui.desktop" "$STAGE/$NAME/"
mkdir -p "$STAGE/$NAME/icons"
cp "$PROJECT_DIR"/dist/icons/mimizan-*.png "$STAGE/$NAME/icons/"
TARBALL="$PROJECT_DIR/dist/$NAME.tar.gz"
rm -f "$PROJECT_DIR"/dist/mimizan-*-x86_64-linux.tar.gz
tar -C "$STAGE" -czf "$TARBALL" "$NAME"
TAR_LISTING=$(tar -tzf "$TARBALL")
for f in third-party/THIRD-PARTY.txt third-party/LGPL-2.1.txt LICENSE lensfun/NOTICE.txt lensfun/COPYING.CC_BY-SA_3.0 lensfun/mil-nikon.xml; do
    grep -qx "$NAME/$f" <<<"$TAR_LISTING" || { echo "ERROR: $f missing in the tarball"; exit 1; }
done
echo "==> $TARBALL ($(du -h "$TARBALL" | cut -f1))"

# --- .deb --------------------------------------------------------------------
if command -v cargo-deb >/dev/null; then
    rm -f "$PROJECT_DIR"/dist/mimizan_*.deb
    # Debian orders 0.99.46~rc2 before 0.99.46, so the stable build upgrades it.
    deb_args=()
    if [[ -n "${MIMIZAN_RC:-}" ]]; then
        deb_args=(--deb-version "$VERSION~${MIMIZAN_RC#-}-1")
    fi
    DEB=$(cd "$PROJECT_DIR" && cargo deb -p mimizan-cli --profile dist --no-build "${deb_args[@]}" -o "$PROJECT_DIR/dist/" | tail -1)
    [[ -f "$DEB" ]] || { echo "ERROR: cargo deb produced no package"; exit 1; }
    LISTING=$(dpkg-deb -c "$DEB")
    for f in \
        ./usr/bin/mimizan \
        ./usr/bin/mimizan-gui \
        ./usr/share/mimizan/cameras/nikon_z_f.json \
        ./usr/share/mimizan/look/neutral.json \
        ./usr/share/mimizan/lensfun/NOTICE.txt \
        ./usr/share/mimizan/lensfun/COPYING.CC_BY-SA_3.0 \
        ./usr/share/mimizan/lensfun/mil-nikon.xml \
        ./usr/share/applications/mimizan-gui.desktop \
        ./usr/share/icons/hicolor/256x256/apps/mimizan.png \
        ./usr/share/icons/hicolor/48x48/apps/mimizan.png \
        ./usr/share/doc/mimizan/README.md \
        ./usr/share/doc/mimizan/LICENSE.txt \
        ./usr/share/doc/mimizan/third-party/THIRD-PARTY.txt \
        ./usr/share/doc/mimizan/third-party/LGPL-2.1.txt
    do
        grep -q " $f\$" <<<"$LISTING" || { echo "ERROR: $f missing in deb"; exit 1; }
    done
    if grep -qE '\.git/|/target/|testdata/|\.nef|\.dng' <<<"$LISTING"; then
        echo "ERROR: source tree or RAW samples leaked into deb"; exit 1
    fi
    echo "==> $DEB ($(du -h "$DEB" | cut -f1))"
else
    echo "NOTE: cargo-deb not installed, .deb skipped (cargo install cargo-deb --locked)"
fi

echo
echo "Release assets (do not commit):"
ls -lh "$PROJECT_DIR"/dist/mimizan_*.deb "$PROJECT_DIR"/dist/mimizan-*.tar.gz 2>/dev/null || true
