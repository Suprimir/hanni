# Hanni for Windows

## Install or update

On Windows 10 or later (x86-64), run the release's `-setup.exe` as your
normal user. The installer adds Hanni to the Start menu and optionally
creates a desktop shortcut. Close Hanni before installing a newer build.
The installer is unsigned. Compare its SHA-256 with the release checksums.

The app lives in `%LOCALAPPDATA%\Programs\Hanni`. Your default library
is separate, in `%USERPROFILE%\Hanni Library`. Back up the library before
opening it with a newer version. Removing Hanni from Windows Settings
leaves the library in place.

For portable use, extract the complete ZIP and run `hanni-desktop.exe`.
Both packages contain the same binaries, DLLs and Qt resources.

## Build the portable bundle

This is a developer build for x86-64. Keep the bundle together. A Rust-only
build is insufficient: the reader and conversion pipeline rely on sibling
executables, platform plugins, codecs and Qt WebEngine data.

### Assemble

1. In a Visual Studio developer terminal with stable Rust and a Windows SDK,
   build the workspace from the repository root. Use the MSVC Rust target.
   The static CRT avoids depending on a separately installed VC runtime.

   ```powershell
   $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-Ctarget-feature=+crt-static'
   cargo build --locked --release --workspace --bins --target x86_64-pc-windows-msvc
   New-Item -ItemType Directory -Path build\win
   Copy-Item target\x86_64-pc-windows-msvc\release\hanni-*.exe build\win
   ./apps/desktop/build-wpd.cmd build/win
   ```

2. In an MSYS2 UCRT64 shell, install the matching toolchain and libraries:

   ```sh
   pacman -S --needed mingw-w64-ucrt-x86_64-{gcc,binutils,python,qt6-base,qt6-imageformats,qt6-webengine,poppler-qt6,libarchive}
   python apps/desktop/windows.py "$(cygpath -w /ucrt64)" build/win
   ```

   Use one consistent prefix. The helpers communicate over binary pipes;
   the Rust and C++ runtimes never share objects. To stage already compiled
   helpers from another build host, add `--stage-only`. Use a fresh output
   directory to avoid carrying stale DLLs from an earlier Qt installation.

3. If using the offline dictionary, include `wordnet.zip` and its license
   as described in the [user guide](user-guide.md#reading-tools-unified-layout). OCR separately needs a local
   Tesseract executable and the chosen trained data. Open **Convert → Add-ons**
   for [OCR setup](user-guide.md#optional-ocr-add-on). Direct libmtp access to
   Kindle devices is Linux-specific.

## Build the installer

After staging, include `LICENSE`, the MSYS2 package list and license tree,
and `rust-notices.zip` as in the Windows CI job. Use Inno Setup 6.7.4 and
PowerShell from the repository root:

```powershell
$version = python -c "import tomllib; print(tomllib.load(open('Cargo.toml','rb'))['workspace']['package']['version'])"
ISCC.exe "/DAppVersion=$version" "/DPayload=$PWD\build\win" "/O$PWD\build" apps\desktop\hanni.iss
```

On a disposable Windows account, run the following to check installation,
shortcuts, reinstallation and removal against a temporary library:

```powershell
.\apps\desktop\tests\installer.ps1 -Installer "$PWD\build\hanni-$version-windows-x86_64-setup.exe" -Payload build/win
```

## Verify

With a compatible Kindle attached, check **Devices → Kindle · USB** at
startup and after reconnection. Open **Device library** and check the free space.
Send a disposable TXT with a unique name, retry to check deduplication,
then verify and remove only the test copy. Confirm the original inventory.
Unplugging the reader should hide the section without restarting Hanni.
See [Kindle transfers](user-guide.md#send-a-batch-or-manage-the-kindle-library-linux-and-windows).

For a passthrough test, reattach the USB device to the guest after a
physical reconnect. The host may see a brief first enumeration before
the stable device appears. Passing through only the stable device tests
Windows notifications but does not reproduce the physical USB timing.

In PowerShell, use a folder of distinct, unprotected test files (one per
format, no unrelated files). The script uses a fresh Unicode library path,
checks conversion provenance and rehashes inputs and managed copies. It
deletes only its own temporary library.

```powershell
.\apps\desktop\tests\routes.ps1 -Bin .\build\win -Samples .\samples -AllTargets
.\build\win\hanni-desktop.exe "$env:TEMP\Hanni QA" .\samples\test.epub
```

Confirm the import, close the app, reopen the same library, search by title,
read with Ctrl+R, turn a page, and return with Escape. Check Ctrl+O, then
repeat with a PDF and comic. Record rendering separately from CLI results.
For builds with precompiled Rust integration tests, put the test executables
in the bundle so they resolve the same helpers as the application.

See [platform validation](../reports/platform-validation.md) for the
environment actually tested.
