#!/usr/bin/env bash
# GitHub can show an untagged-... draft URL even when tag_name is correct.
# Inspect the release metadata instead. Never publish or create a Git ref here.
set -euo pipefail
version=${1:?Missing version}
tag="v$version"
title="Hanni $version"
api="repos/$GITHUB_REPOSITORY/releases"
matches=$(gh api --paginate "$api" | jq -s --arg tag "$tag" --arg title "$title" \
  '[.[][] | select(.tag_name == $tag or .name == $title)]')

case "${2:?Expected check or verify}" in
  check)
    if [[ "$matches" != '[]' ]]; then
      echo "A release or draft already uses $tag or $title. Review it before retrying." >&2
      exit 1
    fi
    exit 0
    ;;
  verify) ;;
  *) exit 2 ;;
esac

id=$(jq -er --arg sha "$GITHUB_SHA" --arg title "$title" '
  if length == 1 and .[0].draft == true and .[0].name == $title
     and .[0].target_commitish == $sha then .[0].id
  else error("Expected exactly one matching draft for this commit. Do not publish.") end
' <<< "$matches")

# Repair only a provisional tag on the draft just staged for this exact SHA.
if jq -e '.[0].tag_name | startswith("untagged-")' <<< "$matches" >/dev/null; then
  gh api --method PATCH "$api/$id" -f tag_name="$tag" -f target_commitish="$GITHUB_SHA" --silent
fi
gh api "$api/$id" | jq -e --arg tag "$tag" --arg title "$title" --arg sha "$GITHUB_SHA" \
  '.draft == true and .tag_name == $tag and .name == $title and .target_commitish == $sha' \
  >/dev/null || { echo "Draft verification failed. Do not publish release $id." >&2; exit 1; }

{
  echo "Verified draft #$id: `$tag` at `$GITHUB_SHA`."
  echo "Before publishing, confirm the tag field is `$tag`, even if the draft URL says untagged."
} >> "$GITHUB_STEP_SUMMARY"
