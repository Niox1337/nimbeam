#!/usr/bin/env bash
# Sets the type of an issue that has none and adds labels for its subject.
# Needs GH_TOKEN, REPO and NUMBER. With DRY set it only prints them.
set -euo pipefail

path="repos/$REPO/issues/$NUMBER"
found=$(gh api "$path" | jq -cf "$(dirname "$0")/issue.jq")
echo "$found"
[ -z "${DRY:-}" ] || exit 0

if [ "$(jq '.labels | length' <<<"$found")" -gt 0 ]; then
    jq '{labels}' <<<"$found" | gh api "$path/labels" --input - --silent
fi
type=$(jq -r '.type // ""' <<<"$found")
if [ -n "$type" ]; then
    gh api -X PATCH "$path" -f type="$type" --silent
fi
