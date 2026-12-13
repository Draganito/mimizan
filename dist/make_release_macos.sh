#!/usr/bin/env bash
# Apple silicon release archive for mimizan.
#
# Result (always under dist/, not committed):
#   dist/mimizan-<version>-aarch64-macos.zip
#     Mimizan Lab.app  (double click starts mimizan-gui; no Terminal)
#     README.md, LICENSE
#
# The two programs link only the frameworks that ship with macOS.
# cameras/ and look/ sit in Contents/Resources. MacOS holds the two programs.
# mimizan-compare is built with them and packed beside the app. The Store
# package is the window alone, so that build does not compile it.
#
# Usage:  dist/make_release_macos.sh [--skip-build] [--app-store | --store]
#
# --app-store builds the window the workflow uploads
# (macos-store.yml, then dist/sign_macos_appstore.sh). Whether that
# window sells anything is dist/macos-purchase.sh. While PURCHASE=0 it
# links no StoreKit. While PURCHASE=1 it is the `store` feature, for
# macOS 12, where its StoreKit begins. Either way this build is no
# download and no zip is made of it.
# --store builds that purchase on its own, for a check. The signer
# refuses to package it while the purchase is off. Without either flag
# nothing is sold and nothing is locked, and the script refuses a window
# that carries the purchase.
#
# The download has the demosaics of others: AMaZE, RCD, LMMSE, DCB, DHT
# and Markesteijn (the `ports` feature). A store window is built without
# them, and dist/check_ports.sh looks at what was built either way.

set -euo pipefail

PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$PROJECT_DIR/target}"
CLI="$TARGET_DIR/dist/mimizan"
GUI="$TARGET_DIR/dist/mimizan-gui"
COMPARE="$TARGET_DIR/dist/mimizan-compare"

if [[ "$(uname -m)" != "arm64" ]]; then
    echo "ERROR: this archive is the Apple silicon build (uname -m is $(uname -m))"
    exit 1
fi

BUILD=1
STORE=0
APP_STORE=0
for arg in "$@"; do
    case "$arg" in
        --skip-build) BUILD=0 ;;
        --store) STORE=1 ;;
        --app-store) APP_STORE=1 ;;
        *) echo "ERROR: unknown argument $arg"; exit 2 ;;
    esac
done

if [[ "$APP_STORE" == 1 && "$STORE" == 1 ]]; then
    echo "ERROR: --app-store reads dist/macos-purchase.sh; do not pass --store as well" >&2
    exit 2
fi
if [[ "$APP_STORE" == 1 ]]; then
    # shellcheck source=dist/macos-purchase.sh
    source "$PROJECT_DIR/dist/macos-purchase.sh"
    case "${PURCHASE:-}" in
        0) STORE=0 ;;
        1) STORE=1 ;;
        *) echo "ERROR: PURCHASE must be 0 or 1 in dist/macos-purchase.sh" >&2; exit 1 ;;
    esac
    [[ -n "${GRANTED_THROUGH:-}" ]] || { echo "ERROR: GRANTED_THROUGH is empty in dist/macos-purchase.sh" >&2; exit 1; }
    echo "==> Mac App Store purchase: $PURCHASE (through $GRANTED_THROUGH keep the files when it is on)"
fi

if [[ "$BUILD" == 1 ]]; then
    # A store window is built without the default features: the demosaics
    # of others (`ports`) are in the download and not in a store package.
    if [[ "$STORE" == 1 ]]; then
        echo "==> cargo build --profile dist, the Mac App Store window with the purchase"
        (cd "$PROJECT_DIR" && MACOSX_DEPLOYMENT_TARGET=12.0 \
            cargo build --profile dist -p mimizan-cli -p mimizan-gui --no-default-features \
                --features mimizan-gui/store)
    elif [[ "$APP_STORE" == 1 ]]; then
        echo "==> cargo build --profile dist, the Mac App Store window"
        (cd "$PROJECT_DIR" && MACOSX_DEPLOYMENT_TARGET=12.0 \
            cargo build --profile dist -p mimizan-cli -p mimizan-gui --no-default-features)
    else
        echo "==> cargo build --profile dist"
        (cd "$PROJECT_DIR" && cargo build --profile dist -p mimizan-cli -p mimizan-gui -p mimizan-compare)
    fi
fi
bins=("$CLI" "$GUI")
if [[ "$STORE" == 0 && "$APP_STORE" == 0 ]]; then
    bins+=("$COMPARE")
fi
for b in "${bins[@]}"; do
    [[ -x "$b" ]] || { echo "ERROR: $b missing"; exit 1; }
    echo "==> binary: $b ($(du -h "$b" | cut -f1))"
done

"$PROJECT_DIR/dist/check_macos_links.sh" "${bins[@]}"

# The demosaics of others are in the download and in no store window.
# The programs are looked at, so a build left over from the other kind
# is refused here and not packed.
if [[ "$STORE" == 1 || "$APP_STORE" == 1 ]]; then
    "$PROJECT_DIR/dist/check_ports.sh" without "$CLI" "$GUI"
else
    "$PROJECT_DIR/dist/check_ports.sh" with "$GUI"
fi

# The purchase is in the Mac App Store window and in no other. StoreKit
# among the window's frameworks is the sign of it.
if grep -q 'StoreKit\.framework' <<<"$(otool -L "$GUI")"; then
    [[ "$STORE" == 1 ]] || { echo "ERROR: $GUI carries the App Store purchase; the download is built without it"; exit 1; }
else
    [[ "$STORE" == 0 ]] || { echo "ERROR: $GUI was built without the App Store purchase"; exit 1; }
fi

VERSION=$("$CLI" --version | awk '{print $2}')
[[ -n "$VERSION" ]] || { echo "ERROR: could not read version"; exit 1; }
echo "==> version $VERSION"

# Smoke test: the synthetic bench must run without any input files and
# report finite numbers (512 is the smallest size the wedge insets allow).
SMOKE=$("$CLI" measure synth --scene wedge --size 512 --json) || { echo "ERROR: measure synth failed"; exit 1; }
if grep -qiE '"rmse[a-z_]*":\s*(null|"?NaN"?)' <<<"$SMOKE"; then
    echo "ERROR: measure synth reported NaN"; exit 1
fi

if [[ "$STORE" == 1 || "$APP_STORE" == 1 ]]; then
    echo "==> the Mac App Store window is built; dist/sign_macos_appstore.sh makes its package"
    exit 0
fi

STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
NAME="mimizan-$VERSION-aarch64-macos"
mkdir -p "$STAGE/$NAME"
"$PROJECT_DIR/dist/assemble_macos_app.sh" "$CLI" "$GUI" "$STAGE/$NAME/Mimizan Lab.app" "$VERSION"
cp "$COMPARE" "$STAGE/$NAME/"
cp "$PROJECT_DIR/README.md" "$PROJECT_DIR/LICENSE" "$STAGE/$NAME/"

DIST="$PROJECT_DIR/dist"
mkdir -p "$DIST"
rm -f "$DIST"/mimizan-*-aarch64-macos.zip
ZIP="$DIST/$NAME.zip"
ditto -c -k --keepParent "$STAGE/$NAME" "$ZIP"
echo "==> $ZIP ($(du -h "$ZIP" | cut -f1))"
