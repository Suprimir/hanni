# Hanni for macOS

The app is experimental. It runs on macOS 13 or later, on Apple silicon and Intel.

## Install or update

1. Download the `.dmg` from [Releases](https://github.com/Suprimir/hanni/releases) and
   compare its SHA-256 with `SHA256SUMS`:

   ```sh
   shasum -a 256 ~/Downloads/hanni-*-macos-universal.dmg
   ```

2. Open it and drag **Hanni** to **Applications**. To update, close Hanni first and
   choose **Replace**.
3. Open Hanni from Applications. macOS says that it could not verify the app, because
   it is not registered with Apple. Close the message with **Done**. The blue
   button, **Move to Trash**, removes Hanni.
4. Open **System Settings → Privacy & Security**, scroll down to **Security** and press
   **Open Anyway** beside the message about Hanni. Press **Open Anyway** again in the
   next message and type your password.

macOS only asks the first time, and again after each update.

Your default library is separate, in `~/Hanni Library`. Back it up before opening it
with a newer version. To remove Hanni, move it from Applications to the Trash. The
library stays in place.

## What is missing

- Converting to PDF. Reading PDFs and converting them to other formats works.
- Recognizing text (OCR), also in comics, and direct transfers to a Kindle that connects by MTP.

## Build it

With Rust, Xcode command line tools and Python 3.9 or later, from the repository root:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=13.0
cargo build --locked --release --workspace --bins \
  --target aarch64-apple-darwin --target x86_64-apple-darwin
mkdir -p build/licenses
cp LICENSE build/licenses/
python3 .github/scripts/notices.py aarch64-apple-darwin x86_64-apple-darwin build/licenses
python3 apps/desktop/macos.py target/{aarch64,x86_64}-apple-darwin/release \
  --notices build/licenses --dmg build/hanni-macos-universal.dmg
apps/desktop/tests/macos.sh build/hanni-macos-universal.dmg build/installed
```

The last command installs the app from the image in `build/installed`, checks both
versions and converts two books. It needs Rosetta to run the Intel one on Apple silicon.
