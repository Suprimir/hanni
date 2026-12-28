#!/usr/bin/env bash
# Install Hanni from its disk image in a folder and use it on each processor it supports.
# Usage: macos.sh DMG NEW_FOLDER
set -euo pipefail
dmg=${1:?Missing disk image}
out=${2:?Missing folder}
mkdir "$out"
tmp=$(mktemp -d)
trap 'hdiutil detach -quiet "$tmp/volume" 2>/dev/null || true; rm -rf "$tmp"' EXIT

hdiutil verify -quiet "$dmg"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$tmp/volume" "$dmg"
test "$(readlink "$tmp/volume/Applications")" = /Applications
test -s "$tmp/volume/How to open Hanni.txt"
ditto "$tmp/volume/Hanni.app" "$out/Hanni.app"
hdiutil detach -quiet "$tmp/volume"

app="$out/Hanni.app"
codesign --verify --deep --strict "$app"
for file in LICENSE THIRD_PARTY.md rust-notices.zip; do
    test -s "$app/Contents/Resources/licenses/$file"
done
least=$(plutil -extract LSMinimumSystemVersion raw "$app/Contents/Info.plist")
for file in "$app"/Contents/MacOS/*; do
    lipo "$file" -verify_arch arm64 x86_64
    for arch in arm64 x86_64; do
        # Nothing may need a newer system than the app says, or a library of the build machine.
        needs=$(vtool -arch "$arch" -show-build "$file" | awk '$1 == "minos" || $1 == "version" {print $2; exit}')
        test "$(printf '%s\n' "$needs" "$least" | sort -V | tail -1)" = "$least" ||
            { echo "$file ($arch) needs macOS $needs" >&2; exit 1; }
        if otool -arch "$arch" -L "$file" | tail -n +2 | grep -vE '^\s+(/usr/lib/|/System/)'; then
            echo "$file ($arch) needs a library that macOS does not have" >&2
            exit 1
        fi
    done
done

printf 'Hanni conversion test.\n%.0s' {1..30} > "$tmp/story.txt"
python3 - "$tmp/page.pdf" <<'P'
import sys
stream = "BT /F 20 Tf 40 320 Td (Hanni reads this page) Tj ET"
objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 300 400] >>",
    "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F 4 0 R >> >> /Contents 5 0 R >>",
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    f"<< /Length {len(stream)} >>\nstream\n{stream}\nendstream",
]
data, places = "%PDF-1.7\n", []
for number, body in enumerate(objects, 1):
    places.append(len(data))
    data += f"{number} 0 obj\n{body}\nendobj\n"
table = "".join(f"{place:010} 00000 n \n" for place in places)
data += (f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n{table}"
         f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{len(data)}\n%%EOF\n")
open(sys.argv[1], "w").write(data)
P
mkdir "$tmp/pages"
base64 -d > "$tmp/pages/1.png" <<< iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==
for arch in arm64 x86_64; do
    if ! arch "-$arch" /usr/bin/true 2>/dev/null; then
        echo "SKIP: this Mac cannot run $arch"
        continue
    fi
    arch "-$arch" "$app/Contents/MacOS/hanni-desktop" --version
    cli=(arch "-$arch" "$app/Contents/MacOS/hanni-convert" --library "$tmp/Library $arch")
    book=$("${cli[@]}" import "$tmp/story.txt")
    "${cli[@]}" convert "$book" --target epub
    "${cli[@]}" convert "$book" --target pdf
    test -s "$(find "$tmp/Library $arch/books" -name '*.epub' -print -quit)"
    # Read the new PDF back in another library, where it is not a duplicate.
    cp "$(find "$tmp/Library $arch/books" -name '*.pdf' -print -quit)" "$tmp/story-$arch.pdf"
    other=("${cli[@]:0:3}" --library "$tmp/PDF library $arch")
    "${other[@]}" convert "$("${other[@]}" import "$tmp/story-$arch.pdf")" --target txt
    grep -rq --include='*.txt' 'Hanni conversion test' "$tmp/PDF library $arch/books"
    "${cli[@]}" convert "$("${cli[@]}" import "$tmp/page.pdf")" --target txt
    grep -rq --include='*.txt' 'Hanni reads this page' "$tmp/Library $arch/books"
    "${cli[@]}" cbz "$tmp/pages" --out "$tmp/comic-$arch.cbz"
    "${cli[@]}" import "$tmp/comic-$arch.cbz"
    python3 "$(dirname "$0")/publisher.py" arch "-$arch" "$app/Contents/MacOS/hanni-layout"
    echo "PASS: $arch"
done
