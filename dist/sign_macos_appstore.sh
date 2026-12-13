#!/usr/bin/env bash
# Sign the Apple silicon darkroom for the Mac App Store and wrap it in a pkg.
#
# The unsigned zip from dist/make_release_macos.sh is a different bundle and
# stays unsigned. This one embeds the store profile and the sandbox
# entitlements, so it only sees folders the user picked in the system dialog.
# It ships the window only. The command line stays in the unsigned zip.
#
# Run on macOS after the dist-profile build of the store's window
# (dist/make_release_macos.sh --app-store). Whether the window sells
# anything is dist/macos-purchase.sh, and a window that disagrees with
# that file is refused. The programs are taken from target/dist.
# Passwords and files come from the environment, never from the repository.
#
#   MAC_DISTRIBUTION_P12              Apple Distribution, PKCS#12
#   MAC_DISTRIBUTION_P12_PASSWORD
#   MAC_INSTALLER_P12                 Mac Installer Distribution, PKCS#12
#   MAC_INSTALLER_P12_PASSWORD
#   MAC_APPSTORE_PROFILE              the Mac App Store provisioning profile
#   MAC_BUILD_NUMBER                  CFBundleVersion, default 1

set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "ERROR: Mac App Store signing runs on macOS" >&2
    exit 1
fi

for v in MAC_DISTRIBUTION_P12 MAC_DISTRIBUTION_P12_PASSWORD MAC_INSTALLER_P12 MAC_INSTALLER_P12_PASSWORD MAC_APPSTORE_PROFILE; do
    if [[ -z "${!v:-}" ]]; then
        echo "ERROR: $v is empty" >&2
        exit 1
    fi
done
for f in "$MAC_DISTRIBUTION_P12" "$MAC_INSTALLER_P12" "$MAC_APPSTORE_PROFILE"; do
    [[ -f "$f" ]] || { echo "ERROR: missing $f" >&2; exit 1; }
done

PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$PROJECT_DIR/target}"
CLI="$TARGET_DIR/dist/mimizan"
GUI="$TARGET_DIR/dist/mimizan-gui"
ENTITLEMENTS="$PROJECT_DIR/dist/macos-entitlements.plist"
BUILD_NUMBER="${MAC_BUILD_NUMBER:-1}"

[[ -x "$CLI" && -x "$GUI" ]] || { echo "ERROR: build the programs first (dist/make_release_macos.sh --app-store)" >&2; exit 1; }
# shellcheck source=dist/macos-purchase.sh
source "$PROJECT_DIR/dist/macos-purchase.sh"
case "${PURCHASE:-}" in
    0|1) ;;
    *) echo "ERROR: PURCHASE must be 0 or 1 in dist/macos-purchase.sh" >&2; exit 1 ;;
esac
[[ -n "${GRANTED_THROUGH:-}" ]] || { echo "ERROR: GRANTED_THROUGH is empty in dist/macos-purchase.sh" >&2; exit 1; }
echo "==> purchase: $PURCHASE (through $GRANTED_THROUGH keep the TIFF and the negative when it is on)"
# The package agrees with the switch. StoreKit in the window is the purchase.
if grep -q 'StoreKit\.framework' <<<"$(otool -L "$GUI")"; then
    [[ "$PURCHASE" == 1 ]] || { echo "ERROR: the purchase is off and $GUI links StoreKit. Build with dist/make_release_macos.sh --app-store" >&2; exit 1; }
else
    [[ "$PURCHASE" == 0 ]] || { echo "ERROR: the purchase is on and $GUI was built without it. Build with dist/make_release_macos.sh --app-store" >&2; exit 1; }
fi
[[ -f "$ENTITLEMENTS" ]] || { echo "ERROR: $ENTITLEMENTS missing" >&2; exit 1; }
# The demosaics of others are not in a store package. A window left over
# from the download's build is refused.
"$PROJECT_DIR/dist/check_ports.sh" without "$CLI" "$GUI"

VERSION=$("$CLI" --version | awk '{print $2}')
[[ -n "$VERSION" ]] || { echo "ERROR: could not read version" >&2; exit 1; }
echo "==> version $VERSION build $BUILD_NUMBER"

STAGE=$(mktemp -d)
KEYCHAIN="$STAGE/appstore.keychain-db"
KEYCHAIN_PASSWORD=$(openssl rand -base64 24)
OLD_KEYCHAIN=$(security default-keychain | sed 's/^ *"//;s/" *$//')
# The user's search list as it was, one keychain a line; put back on exit,
# or a developer's Mac would be left with only its login keychain listed.
OLD_SEARCH_LIST=()
while IFS= read -r line; do
    OLD_SEARCH_LIST+=("$line")
done < <(security list-keychains -d user | sed 's/^ *"//;s/" *$//')
if [[ -z "${OLD_SEARCH_LIST[*]+x}" ]]; then
    OLD_SEARCH_LIST=("$OLD_KEYCHAIN")
fi

cleanup() {
    security default-keychain -s "$OLD_KEYCHAIN" >/dev/null 2>&1 || true
    security list-keychains -d user -s "${OLD_SEARCH_LIST[@]}" >/dev/null 2>&1 || true
    security delete-keychain "$KEYCHAIN" >/dev/null 2>&1 || true
    rm -rf "$STAGE"
}
trap cleanup EXIT

security create-keychain -p "$KEYCHAIN_PASSWORD" "$KEYCHAIN"
security set-keychain-settings -lut 3600 "$KEYCHAIN"
security unlock-keychain -p "$KEYCHAIN_PASSWORD" "$KEYCHAIN"
security default-keychain -s "$KEYCHAIN"
# The build keychain in front of the user's own list, so `codesign` finds
# the identities and the rest stays reachable.
security list-keychains -d user -s "$KEYCHAIN" "${OLD_SEARCH_LIST[@]}"

import_p12() {
    security import "$1" -k "$KEYCHAIN" -P "$2" -A -t cert -f pkcs12 \
        -T /usr/bin/codesign -T /usr/bin/productbuild -T /usr/bin/productsign
}
import_p12 "$MAC_DISTRIBUTION_P12" "$MAC_DISTRIBUTION_P12_PASSWORD"
import_p12 "$MAC_INSTALLER_P12" "$MAC_INSTALLER_P12_PASSWORD"
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$KEYCHAIN_PASSWORD" "$KEYCHAIN"

echo "==> identities"
security find-identity -v "$KEYCHAIN"

DIST_ID=$(security find-identity -v -p codesigning "$KEYCHAIN" | sed -n 's/.*"\(Apple Distribution:.*\)"/\1/p' | head -n 1)
INSTALLER_ID=$(security find-identity -v "$KEYCHAIN" | sed -n 's/.*"\(3rd Party Mac Developer Installer:.*\)"/\1/p' | head -n 1)
if [[ -z "$DIST_ID" || -z "$INSTALLER_ID" ]]; then
    echo "ERROR: the Apple Distribution or Mac Installer identity is not in the keychain" >&2
    exit 1
fi
echo "==> app: $DIST_ID"
echo "==> pkg: $INSTALLER_ID"

APP="$STAGE/Mimizan Lab.app"
"$PROJECT_DIR/dist/assemble_macos_app.sh" "$CLI" "$GUI" "$APP" "$VERSION"
plutil -replace CFBundleVersion -string "$BUILD_NUMBER" "$APP/Contents/Info.plist"
# An arm64-only store build is accepted only when the minimum system is 12.
# The unsigned zip keeps the 11.0 written by assemble_macos_app.sh.
plutil -replace LSMinimumSystemVersion -string "12.0" "$APP/Contents/Info.plist"
cp "$MAC_APPSTORE_PROFILE" "$APP/Contents/embedded.provisionprofile"
# Drop the command line after the shared layout step. A second executable
# signed with the app identifier has no profile of its own, and TestFlight
# warns about that. The window does not call it.
rm -f "$APP/Contents/MacOS/mimizan"
test ! -e "$APP/Contents/MacOS/mimizan"
# The loupe is packed beside the download, never into this bundle.
test ! -e "$APP/Contents/MacOS/mimizan-compare"
test -x "$APP/Contents/MacOS/mimizan-gui"
# The profile arrives mode 600. productbuild would ship it readable by root
# only, and Apple rejects that (90255). The rest of the bundle is opened the
# same way, in case the runner umask was tight.
chmod -R u+rwX,go+rX "$APP"

sign() {
    codesign --force --options runtime --timestamp --entitlements "$ENTITLEMENTS" --sign "$DIST_ID" "$1"
}
sign "$APP/Contents/MacOS/mimizan-gui"
sign "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

mkdir -p "$PROJECT_DIR/dist"
PKG="$PROJECT_DIR/dist/mimizan-${VERSION}-aarch64-macos-appstore.pkg"
rm -f "$PKG"
productbuild --component "$APP" /Applications --sign "$INSTALLER_ID" --product "$APP/Contents/Info.plist" "$PKG"
echo "==> $PKG"
