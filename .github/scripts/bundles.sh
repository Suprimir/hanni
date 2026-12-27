#!/usr/bin/env bash
# Promote the exact push build, never a PR artifact or a different main revision.
set -euo pipefail
version=${1:?Missing version}
repo="repos/$GITHUB_REPOSITORY"
run=$(gh api --method GET "$repo/actions/workflows/ci.yml/runs" \
  -f branch=main -f event=push -f head_sha="$GITHUB_SHA" \
  --jq '.workflow_runs[0] | select(.conclusion == "success") | .id')
if [[ -z "$run" ]]; then
  echo "No successful main CI run for $GITHUB_SHA. Wait for CI or rerun it." >&2
  exit 1
fi
artifacts=$(gh api "$repo/actions/runs/$run/artifacts")
mkdir dist
cd dist

download() {
  local metadata id digest
  metadata=$(jq -er --arg name "$1" '
    [.artifacts[] | select(.name == $name and .expired == false)]
    | if length != 1 then error("Missing or expired artifact: " + $name)
      else .[0] | [.id, .digest] | @tsv end' <<< "$artifacts")
  read -r id digest <<< "$metadata"
  gh api "$repo/actions/artifacts/$id/zip" > "$2"
  printf '%s  %s\n' "${digest#sha256:}" "$2" | sha256sum --check
}

download hanni-linux-x86_64.AppImage "hanni-$version-linux-x86_64.AppImage"
download hanni-linux-x86_64.tar.gz "hanni-$version-linux-x86_64.tar.gz"
download hanni-windows-x86_64 "hanni-$version-windows-x86_64.zip"
download hanni-windows-x86_64-setup.exe "hanni-$version-windows-x86_64-setup.exe"
download hanni-macos-universal.dmg "hanni-$version-macos-universal.dmg"
sha256sum -- *.AppImage *.tar.gz *.zip *.exe *.dmg > SHA256SUMS
