#!/bin/sh
# Fails when a commit in the given range names an AI tool (Claude, Anthropic,
# Codex, OpenAI) as author, committer or co-author, so they never show up as
# contributors. Usage: no-ai-credit.sh <rev-range>   e.g. origin/main..HEAD
set -eu
range="${1:?usage: no-ai-credit.sh <rev-range>}"
pattern='claude|anthropic|codex|openai'
bad=0
for c in $(git rev-list "$range"); do
  who=$(git log -1 --format='%an <%ae>%n%cn <%ce>' "$c")
  coauthors=$(git log -1 --format='%B' "$c" | grep -i '^co-authored-by:' || true)
  generated=$(git log -1 --format='%B' "$c" | grep -iE 'generated (with|by) .*(claude|codex)' || true)
  hits=$(printf '%s\n%s\n%s\n' "$who" "$coauthors" "$generated" | grep -iE "$pattern" || true)
  if [ -n "$hits" ]; then
    echo "::error::$(git log -1 --format='%h %s' "$c") credits an AI tool:"
    printf '%s\n' "$hits" | sed 's/^/    /'
    bad=1
  fi
done
if [ "$bad" -ne 0 ]; then
  echo "Remove the AI author or Co-authored-by lines (git commit --amend --reset-author, or an interactive rebase) and push again."
  exit 1
fi
echo "No AI author or co-author credits in $range."
