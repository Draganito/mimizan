#!/usr/bin/env bash
# Is the tag the version in Cargo.toml? A release is published under its
# tag, and the programs in it say the version they were built with: the
# two have to be one. `v0.99.20` is version 0.99.20, and so is a release
# candidate of it, `v0.99.20-rc1`.
#
# Usage:  dist/check_release_tag.sh <tag>

set -euo pipefail

TAG="${1:?usage: check_release_tag.sh <tag>}"
PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION=$(awk '/^\[workspace\.package\]/ { inside = 1; next }
               /^\[/ { inside = 0 }
               inside && /^version *=/ { gsub(/[" ]/, "", $0); sub(/^version=/, "", $0); print; exit }' \
    "$PROJECT_DIR/Cargo.toml")
[[ -n "$VERSION" ]] || { echo "ERROR: no version in Cargo.toml"; exit 1; }
if [[ ! "$TAG" =~ ^"v$VERSION"(-rc[1-9][0-9]*)?$ ]]; then
    echo "ERROR: expected v$VERSION or v$VERSION-rc<number>, got $TAG" >&2
    exit 1
fi
SUFFIX="${TAG#"v$VERSION"}"
echo "==> tag $TAG is version $VERSION$SUFFIX"
if [[ -n "${GITHUB_OUTPUT:-}" ]]; then
    echo "rc=$SUFFIX" >> "$GITHUB_OUTPUT"
fi
