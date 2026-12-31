#!/usr/bin/env bash
# Open Hanni.app with a sample book and save a picture of its main screens.
# Usage: macos-screens.sh HANNI_APP OUTPUT_DIR
set -euo pipefail

app=$1
out=$2
work=$(mktemp -d)
mkdir -p "$out"

finish() {
  status=$?
  if [ "$status" != 0 ]; then
    screencapture -x "$out/failure.png" || true
    names >"$out/failure.txt" 2>&1 || true
    cp "$HOME"/Library/Logs/DiagnosticReports/hanni-desktop* "$out" 2>/dev/null || true
  fi
  pkill -x hanni-desktop || true
  rm -rf "$work"
  exit "$status"
}
trap finish EXIT

names() {
  "$work/names-tool" "$(pgrep -nx hanni-desktop)"
}
# Wait until the window shows a control or text with this exact name.
wait_for() {
  for _ in $(seq 20); do
    pgrep -x hanni-desktop >/dev/null || { echo "Hanni closed unexpectedly" >&2; return 1; }
    names >"$work/names" 2>&1 || true
    if grep -qxF -- "$1" "$work/names"; then
      return
    fi
    sleep 1
  done
  echo "\"$1\" did not appear" >&2
  return 1
}
press() {
  osascript -e "tell application \"System Events\" to $1"
}
shot() {
  sleep 1
  screencapture -x "$out/$1.png"
}

swiftc -o "$work/names-tool" "$(dirname "$0")/macos-names.swift"
# Keep the reader sample first in title order and give it a second row for AXIndex.
echo "Another book for keyboard navigation." > "$work/Zebra.txt"
"$app/Contents/MacOS/hanni-convert" --library "$work/library" import "$work/Zebra.txt"
cat > "$work/sample.html" <<'H'
<!doctype html><html lang="en"><head><title>Sample book</title></head>
<body><h1>Chapter one</h1><p>A short text that opens in the reader.</p></body></html>
H
"$app/Contents/MacOS/hanni-convert" --library "$work/library" import "$work/sample.html"

# Wait for the worker to finish a second book without any pointer or key input.
echo "An independent book for import review." > "$work/review.txt"
open -n "$app" --args "$work/library" "$work/review.txt"
wait_for "Add to library"
shot 0-import-review
press 'key code 53'
wait_for "+ Add books"
shot 1-library

# With two books, Down and Up reach the last and first book in either view.
press 'key code 53'
press 'key code 125'
wait_for "Focused library row: 1, 2 of 2"
press 'key code 126'
wait_for "Focused library row: 0, 1 of 2"

# Edit directly from the focused book without relying on function keys.
press 'keystroke "i" using command down'
wait_for "Save changes, Command S"
press 'keystroke "a" using command down'
press 'key code 51'
press 'keystroke "s" using command down'
wait_for "Focused field: Title cannot be blank. Title"
press 'keystroke "Sample book edited"'
wait_for "Focused field: Title"
press 'keystroke "s" using command down'
wait_for "Focused field: Changes saved. Search books, authors, tags…"
press 'key code 36'
wait_for "Focused library row: 0, 1 of 2"
press 'keystroke "i" using command down'
wait_for "Save changes, Command S"
press 'key code 53'
wait_for "+ Add books"
press 'keystroke "f" using command down'
press 'key code 36'
wait_for "Focused library row: 0, 1 of 2"

press 'keystroke "g" using command down'
wait_for "Output format: EPUB"
shot 2-conversion

press 'key code 53'
wait_for "+ Add books"
press 'keystroke "r" using command down'
# The basic view, which opens if the layout fails, has no pages.
wait_for "Chapter one · Page 1 of 1"
wait_for "A short text that opens in the reader."
shot 3-reader

# Check the actual focus target after each asynchronous search.
press 'keystroke "f" using command down'
wait_for "Focused field: Find in book"
press 'keystroke "short"'
press 'key code 36'
wait_for "Focused match count: 1 match"
press 'keystroke "f" using command down'
wait_for "Focused field: Find in book"
press 'keystroke "a" using command down'
press 'keystroke "zzqnevermatch"'
press 'key code 36'
wait_for "Focused match count: 0 matches"
press 'key code 53'
wait_for "Page text"

press 'key code 98' # F7
wait_for "Focused text range: Chapter one"
wait_for "Focused text range: A short text that opens in the reader."
shot 4-page-text
press 'key code 53'
wait_for "Page text"
