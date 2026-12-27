#!/usr/bin/env bash
# Check that every non-merge commit in a range carries a DCO Signed-off-by line
# matching the commit author's email.
#
# Usage: scripts/check-dco.sh <base-sha> <head-sha>
set -euo pipefail

if [ "$#" -lt 1 ]; then
    echo "usage: $0 <base-sha> [head-sha]" >&2
    exit 2
fi

base="$1"
head="${2:-HEAD}"

# Zero SHA (new branch) compares against the merge base with the default branch if
# available; empty range passes.
if ! git cat-file -e "${base}^{commit}" 2>/dev/null; then
    echo "base commit $base not found (shallow clone?); fetching..." >&2
    git fetch --no-tags origin "$base" >/dev/null 2>&1 || true
fi

failed=0
count=0

if ! commits="$(git log --no-merges --format=$'%H\t%ae' "${base}..${head}")"; then
    echo "failed to enumerate commits in range ${base}..${head}" >&2
    exit 1
fi

while IFS=$'\t' read -r sha email; do
    [ -z "$sha" ] && continue
    count=$((count + 1))
    email_lc="$(printf '%s' "$email" | tr '[:upper:]' '[:lower:]')"
    matched=0
    while IFS= read -r signer; do
        [ -z "$signer" ] && continue
        signer_lc="$(printf '%s' "$signer" | tr '[:upper:]' '[:lower:]')"
        if [ "$signer_lc" = "$email_lc" ]; then
            matched=1
            break
        fi
    done < <(git show -s --format=%B "$sha" \
        | grep -i '^Signed-off-by: ' \
        | sed -nE 's/.*<([^>]+)>.*/\1/p')

    if [ "$matched" -ne 1 ]; then
        echo "missing DCO Signed-off-by matching author <$email> in commit $sha" >&2
        git show -s --format='  subject: %s' "$sha" >&2
        failed=1
    fi
done <<< "$commits"

if [ "$failed" -ne 0 ]; then
    echo >&2
    echo "Every commit must be signed off with: git commit -s" >&2
    echo "See CONTRIBUTING.md (Developer Certificate of Origin)." >&2
    exit 1
fi

echo "DCO check passed ($count commit(s))"
