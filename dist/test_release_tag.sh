#!/usr/bin/env bash
# Exercise both publishing paths without pushing tags or contacting GitHub.
set -euo pipefail

fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
mkdir "$fixture/dist"
cp "$(dirname "$0")/check_release_tag.sh" "$fixture/dist/"
cd "$fixture"
printf '[workspace.package]\nversion = "1.2.3"\n' > Cargo.toml
export GITHUB_OUTPUT="$fixture/result"

for suffix in '' -rc1 -rc2 -rc10; do
    : > "$GITHUB_OUTPUT"
    bash dist/check_release_tag.sh "v1.2.3$suffix"
    [[ "$(cat "$GITHUB_OUTPUT")" == "rc=$suffix" ]]
done

for tag in 1.2.3 v1.2.30 v1x2x3 v1.2.4-rc1 v1.2.3-rc v1.2.3-rc0 v1.2.3-rc01 v1.2.3-rc2-extra; do
    : > "$GITHUB_OUTPUT"
    if bash dist/check_release_tag.sh "$tag" 2>/dev/null || [[ -s "$GITHUB_OUTPUT" ]]; then
        echo "Invalid release tag accepted: $tag" >&2
        exit 1
    fi
done
