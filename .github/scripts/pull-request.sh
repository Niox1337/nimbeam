#!/usr/bin/env bash
# Checks the title, description, commits and size of a pull request.
# Needs GH_TOKEN, REPO and NUMBER.
set -euo pipefail

MOST_LINES=800
MOST_OPEN=2
failed=()
refuse() {
    echo "::error::$1"
    failed+=("$1")
}

pull=$(gh api "repos/$REPO/pulls/$NUMBER")
title=$(jq -r .title <<<"$pull")
author=$(jq -r .user.login <<<"$pull")
# The owner decides about the size, the issue and the points of the template.
advise=refuse
if [ "$author" = "${REPO%%/*}" ]; then
    advise=warn
fi
warn() {
    echo "::warning::$1"
}
# Hints of the template do not count, and the address of an issue counts as its number.
body=$(jq -r '.body // ""' <<<"$pull" | tr -d '\r' | perl -0pe 's/<!--.*?-->//gs' |
    perl -pe 's{(https://github\.com/)?\Q$ENV{REPO}\E(/issues/|#)(?=\d)}{#}gi')
commits=$(gh api --paginate "repos/$REPO/pulls/$NUMBER/commits" --jq '.[].commit.message')
lines=$(gh api --paginate "repos/$REPO/pulls/$NUMBER/files" --jq '.[]
    | select(.filename | test("^(Cargo\\.lock|docs/config\\.schema\\.json|crates/nimbeam-locale/.*\\.json)$") | not)
    | .changes' | awk '{ n += $1 } END { print n + 0 }')

if ! grep -Eq '^(feat|fix|perf|refactor|docs|test|build|ci|chore): [^ ]' <<<"$title"; then
    refuse "The title has to be \"type: subject\", for example \"fix: keep the draft after a restart\"."
fi

issues=$(grep -Eio '\b(close[sd]?|fix(e[sd])?|resolve[sd]?|part of):? +#[0-9]+' <<<"$body" | grep -Eo '[0-9]+$' | sort -u || true)
if [ -z "$issues" ]; then
    $advise "The description has to name an issue with \"Closes #123\" or \"Part of #123\"."
fi
for issue in $issues; do
    state=$(gh api "repos/$REPO/issues/$issue" --jq 'if .pull_request then "pull request" else .state end' 2>/dev/null || echo missing)
    [ "$state" = open ] || $advise "#$issue is not an open issue."
done

ai='claude|anthropic|openai|chatgpt|codex|copilot|cursor|gemini|antigravity|devin|windsurf|aider|opencode|deepseek|grok|\[bot\]'
if grep -Eiq "^[[:space:]]*co-authored-by:.*($ai)" <<<"$commits"$'\n'"$body"; then
    refuse "Remove the AI co-authors from the commits and the description."
fi
if grep -Eiq "^[^[:alnum:]]*(generated|created|written|co-written) (with|by) [^[:alnum:]]*($ai)" <<<"$commits"$'\n'"$body"; then
    refuse "Remove the \"Generated with\" lines from the commits and the description."
fi

ticked=$(grep -Eic '^[[:space:]]*[-*] \[x\]' <<<"$body" || true)
if [ "$ticked" -lt 4 ] || grep -Eq '^[[:space:]]*[-*] \[ \]' <<<"$body"; then
    $advise "All four points at the end of the template have to be done and ticked."
fi

if [ "$lines" -gt "$MOST_LINES" ]; then
    $advise "$lines changed lines are too many, the limit is $MOST_LINES. Split the pull request."
fi

if [ "$advise" = refuse ]; then
    open=$(gh api --paginate "repos/$REPO/pulls?state=open&per_page=100" --jq '.[].user.login' | grep -Fxc -- "$author" || true)
    if [ "$open" -gt "$MOST_OPEN" ]; then
        refuse "$author has $open open pull requests, the limit is $MOST_OPEN."
    fi
fi

if [ ${#failed[@]} = 0 ]; then
    echo "Nothing stands in the way."
    exit
fi
{
    echo "## Not ready yet"
    printf -- '- %s\n' "${failed[@]}"
    echo
    echo "Edit the title or the description and this check runs again. The rules are in [CONTRIBUTING](https://github.com/$REPO/blob/dev/.github/CONTRIBUTING.md)."
} >> "${GITHUB_STEP_SUMMARY:-/dev/stdout}"
exit 1
