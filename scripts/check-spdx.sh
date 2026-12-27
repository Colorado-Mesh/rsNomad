#!/usr/bin/env bash
# Verify every Rust source file has the project's SPDX license and copyright header.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT

# Discovery errors must fail the check rather than silently scanning a subset.
find crates fuzz -name '*.rs' -not -path '*/target/*' -print0 > "$tmp"

missing=0
while IFS= read -r -d '' file; do
    if ! grep -q '^// SPDX-License-Identifier: AGPL-3.0-or-later$' "$file" ||
       ! grep -q '^// Copyright (c) rsNomad contributors$' "$file"; then
        echo "missing SPDX/copyright header: $file" >&2
        missing=1
    fi
done < "$tmp"

if [ "$missing" -ne 0 ]; then
    echo "Add the SPDX-License-Identifier and Copyright header to the files above." >&2
    exit 1
fi
echo "SPDX headers OK"
