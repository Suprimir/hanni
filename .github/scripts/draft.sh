#!/usr/bin/env bash
# Draft the release of a version with the packages that this same CI run built. Never publish
# it or create a Git ref here.
set -euo pipefail
version=${1:?Missing version}
tag="v$version"
title="Hanni $version"
repo="repos/$GITHUB_REPOSITORY"

releases() {
  gh api --paginate "$repo/releases" | jq -s --arg tag "$tag" --arg title "$title" \
    '[.[][] | select(.tag_name == $tag or .name == $title)]'
}

found=$(releases)
if [[ "$found" != '[]' ]]; then
  # Another merge before publishing. Keep the draft that is under review.
  commit=$(jq -r '.[0].target_commitish' <<< "$found")
  echo "::notice::$title already has a draft or a release, from $commit. To draft this commit instead, delete that draft and run this job again."
  exit 0
fi

python3 .github/scripts/release.py "$version" > notes.md

artifacts=$(gh api --paginate "$repo/actions/runs/$GITHUB_RUN_ID/artifacts" | jq -s '[.[].artifacts[]]')
mkdir dist
cd dist
download() {
  local metadata id digest
  # Running CI again leaves the packages of the previous attempt, so take the newest.
  metadata=$(jq -er --arg name "$1" '
    [.[] | select(.name == $name and .expired == false)] | sort_by(.created_at)
    | if . == [] then error("Missing or expired artifact: " + $name)
      else last | [.id, .digest] | @tsv end' <<< "$artifacts")
  read -r id digest <<< "$metadata"
  gh api "$repo/actions/artifacts/$id/zip" > "$2"
  printf '%s  %s\n' "${digest#sha256:}" "$2" | sha256sum --check
}
download hanni-linux-x86_64.AppImage "hanni-$version-linux-x86_64.AppImage"
download hanni-windows-x86_64 "hanni-$version-windows-x86_64.zip"
download hanni-windows-x86_64-setup.exe "hanni-$version-windows-x86_64-setup.exe"
download hanni-macos-universal.dmg "hanni-$version-macos-universal.dmg"
sha256sum -- hanni-* > SHA256SUMS
cd ..

flags=()
if [[ "$version" == *-* ]]; then
  flags+=(--prerelease --latest=false)
fi
gh release create "$tag" --draft --target "$GITHUB_SHA" --title "$title" \
  --notes-file notes.md "${flags[@]}" dist/*

# GitHub can show an untagged-... draft URL even when tag_name is correct.
# Inspect the release metadata instead.
found=$(releases)
id=$(jq -er --arg sha "$GITHUB_SHA" --arg title "$title" '
  if length == 1 and .[0].draft == true and .[0].name == $title
     and .[0].target_commitish == $sha then .[0].id
  else error("Expected exactly one matching draft for this commit. Do not publish.") end
' <<< "$found")
# Repair only a provisional tag on the draft just staged for this exact SHA.
if jq -e '.[0].tag_name | startswith("untagged-")' <<< "$found" >/dev/null; then
  gh api --method PATCH "$repo/releases/$id" -f tag_name="$tag" -f target_commitish="$GITHUB_SHA" --silent
fi
gh api "$repo/releases/$id" | jq -e --arg tag "$tag" --arg title "$title" --arg sha "$GITHUB_SHA" \
  '.draft == true and .tag_name == $tag and .name == $title and .target_commitish == $sha' \
  >/dev/null || { echo "Draft verification failed. Do not publish release $id." >&2; exit 1; }

{
  echo "Verified draft #$id: \`$tag\` at \`$GITHUB_SHA\`."
  echo "Before publishing, confirm the tag field is \`$tag\`, even if the draft URL says untagged."
  echo
  echo '```'
  cat dist/SHA256SUMS
  echo '```'
  echo
  cat notes.md
} >> "$GITHUB_STEP_SUMMARY"
