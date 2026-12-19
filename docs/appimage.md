# Linux AppImage test build

The experimental x86-64 image is built on Ubuntu 24.04. It uses the host
desktop, graphics drivers and fonts. The native helpers carry their own Qt
WebEngine, Poppler, image codecs, libarchive and libmtp dependencies. OCR
and the optional dictionary are separate.

## Run

Download the Linux AppImage artifact from a manual **CI and builds** run.
After checking the SHA-256 in the job log:

```sh
chmod +x hanni-linux-x86_64.AppImage
./hanni-linux-x86_64.AppImage "$HOME/Hanni Test Library"
```

If FUSE is unavailable, run with `--appimage-extract-and-run` before the
library argument. A separate test library prevents changes to your normal
catalog when trying a new build.

## Verify

Use the same file on each test machine. Record the OS, session type,
SHA-256 and whether mounting worked. Open the library, import a TXT,
convert to EPUB and PDF and check the original. Open a multi-page book
with Ctrl+R and check forward and back navigation. Also check a PDF and
a comic; a successful launch alone does not test the renderers.

From a repository checkout, the following checks the packaged conversion
tools without needing FUSE:

```sh
./hanni-linux-x86_64.AppImage --appimage-extract
bash apps/desktop/tests/appimage.sh squashfs-root
```
