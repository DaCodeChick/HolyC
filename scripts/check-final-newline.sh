#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Final-newline convention check (rule: AGENTS.md).
#
# Every non-empty, human-maintained text file must end with exactly one LF.
# Skips: binary files, empty files, generated artifacts (*.lock), and
# everything git ignores (target/, .DS_Store, ...). Run from anywhere inside
# the repository.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

fail=0
checked=0
while IFS= read -r -d '' f; do
    case "$f" in
    *.lock) continue ;; # generated artifact
    esac
    # `grep -Iq .` exits nonzero for binary files and empty files: skip both.
    grep -Iq . "$f" 2>/dev/null || continue
    checked=$((checked + 1))
    last=$(tail -c 1 "$f" | od -An -c | tr -d ' \n')
    if [ "$last" != '\n' ]; then
        echo "missing final newline: $f"
        fail=1
        continue
    fi
    second_last=$(tail -c 2 "$f" | od -An -c | tr -d ' \n')
    if [ "$second_last" = '\n\n' ]; then
        echo "multiple final newlines: $f"
        fail=1
    fi
done < <(git ls-files --cached --others --exclude-standard -z)

if [ "$fail" -ne 0 ]; then
    echo "final-newline check FAILED (rule: AGENTS.md)" >&2
    exit 1
fi
echo "final-newline check: ok ($checked text files)"
