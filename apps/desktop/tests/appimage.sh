#!/usr/bin/env bash
# Exercise a mounted or extracted AppImage without the build tree on PATH.
set -euo pipefail
bin=$(realpath "${1:?Specify the AppDir}/usr/bin")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
lib="$tmp/Test Library"
printf 'Hanni conversion test.\n%.0s' {1..30} > "$tmp/story.txt"
cp "$tmp/story.txt" "$tmp/original"
"$bin/hanni-desktop" --version
cli=("$bin/hanni-convert" --library "$lib")
book=$("${cli[@]}" import "$tmp/story.txt")
for target in epub pdf; do
    "${cli[@]}" convert "$book" --target "$target"
    test -s "$(find "$lib/books" -name "*.$target" -print -quit)"
done
# Read the new PDF back in another library, where it is not a duplicate.
cp "$(find "$lib/books" -name '*.pdf' -print -quit)" "$tmp/story.pdf"
cli=("$bin/hanni-convert" --library "$tmp/PDF Library")
book=$("${cli[@]}" import "$tmp/story.pdf")
"${cli[@]}" convert "$book" --target txt
grep -rq --include='*.txt' 'Hanni conversion test' "$tmp/PDF Library/books"
python3 "$(dirname "$0")/publisher.py" "$bin/hanni-layout"
# A comic made and read by the packaged helpers.
mkdir "$tmp/pages"
base64 -d > "$tmp/pages/1.png" <<< iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==
"${cli[@]}" cbz "$tmp/pages" --out "$tmp/comic.cbz"
"${cli[@]}" import "$tmp/comic.cbz"
cmp "$tmp/original" "$tmp/story.txt"
cmp "$tmp/original" "$(find "$lib/books" -name '*.txt' -print -quit)"
