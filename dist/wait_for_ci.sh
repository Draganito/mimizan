#!/usr/bin/env bash
# Wait until CI (ci.yml) has finished on a commit, and say whether it
# passed. A release is not published on a commit whose tests failed, or
# on one CI never ran on: a tag that is not on main.
#
# The release workflow does not call this since 0.99.25: a release is
# published without waiting for CI. It is kept so the wait can be put
# back as the job `ci` that `publish` needs.
#
# Usage:  dist/wait_for_ci.sh <owner/repo> <commit> [minutes]
# Needs gh, and GH_TOKEN where it is not signed in.

set -euo pipefail

REPO="${1:?usage: wait_for_ci.sh <owner/repo> <commit> [minutes]}"
SHA="${2:?usage: wait_for_ci.sh <owner/repo> <commit> [minutes]}"
MINUTES="${3:-120}"
# A push to main starts CI within seconds; this long without a run and
# there will be none.
NONE_AFTER=10

for ((minute = 0; minute <= MINUTES; minute++)); do
    RUN=$(gh run list --repo "$REPO" --workflow ci.yml --commit "$SHA" --event push --limit 1 \
        --json status,conclusion,url \
        --jq 'if length == 0 then "none" else .[0] | "\(.status) \(.conclusion) \(.url)" end')
    case "$RUN" in
        "completed success "*)
            echo "==> CI passed on $SHA: ${RUN##* }"
            exit 0
            ;;
        completed*)
            echo "ERROR: CI did not pass on $SHA ($RUN)"
            exit 1
            ;;
        none)
            if ((minute >= NONE_AFTER)); then
                echo "ERROR: CI has not run on $SHA; a release is tagged on a commit of main"
                exit 1
            fi
            ;;
    esac
    echo "    waiting for CI on $SHA: $RUN"
    ((minute < MINUTES)) && sleep 60
done
echo "ERROR: CI on $SHA was not finished after $MINUTES minutes"
exit 1
