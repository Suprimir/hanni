#!/usr/bin/env bash
# Run on Ubuntu 24.04 after staging the release binaries and their notices.
set -euo pipefail
: "${QT_ROOT:?Set QT_ROOT to the Qt GCC installation}"
here="$PWD/build"
dir="$here/Hanni.AppDir"
bin="$dir/usr/bin"
lib="$dir/usr/lib"
qt="$dir/usr/lib/qt6"
id=$(cat apps/desktop/app-id)
mkdir "$dir"
: > "$here/dependencies.txt"
mkdir -p "$bin" "$lib/hanni" "$qt"/{libexec,plugins,translations} "$dir/usr/share/doc/hanni"
cp build/hanni/hanni-{desktop,convert,document,kindle-book,gvfs} "$bin/"
cp build/hanni/{LICENSE,THIRD_PARTY.md,rust-notices.zip} "$dir/usr/share/doc/hanni/"
cp "apps/desktop/assets/$id.desktop" "$dir/"
cp apps/desktop/assets/hanni.svg "$dir/$id.svg"
ln -s "$id.svg" "$dir/.DirIcon"
cp apps/desktop/AppRun "$dir/"
chmod +x "$dir/AppRun"
mkdir "$lib/keyboard"
cp -L /usr/lib/x86_64-linux-gnu/{libxkbcommon.so.0,libxkbcommon-x11.so.0,libxcb-xkb.so.1} "$lib/keyboard/"
cp "$QT_ROOT/libexec/QtWebEngineProcess" "$qt/libexec/"
cp -r "$QT_ROOT/resources" "$qt/"
cp -r "$QT_ROOT/translations/qtwebengine_locales" "$qt/translations/"
# PNG is built in. Limit optional plugins to the formats that the helpers use.
mkdir "$qt/plugins/imageformats"
cp "$QT_ROOT/plugins/imageformats"/libq{jpeg,webp,gif,svg}.so "$qt/plugins/imageformats/"
mkdir "$qt/plugins/platforms"
cp "$QT_ROOT/plugins/platforms/libqoffscreen.so" "$qt/plugins/platforms/"
for helper in layout print pdf comic mtp; do
    cp "build/hanni/hanni-$helper" "$lib/hanni/"
    cp apps/desktop/appimage-helper.sh "$bin/hanni-$helper"
done
chmod +x "$bin"/*
# Only the native helpers see the bundled libraries. Keep the desktop's
# Vulkan drivers, portals and external tools on the host's system libraries.
export LD_LIBRARY_PATH="$QT_ROOT/lib"
for file in "$lib"/hanni/* "$qt"/libexec/* "$qt"/plugins/*/*.so; do
    ldd "$file" >> "$here/dependencies.txt"
done
unset LD_LIBRARY_PATH
if grep 'not found' "$here/dependencies.txt"; then exit 1; fi
awk '$2 == "=>" && $3 ~ /^\// {print $3}' "$here/dependencies.txt" | sort -u |
while read -r path; do
    case "${path##*/}" in
        libc.so.*|libm.so.*|libdl.so.*|librt.so.*|libpthread.so.*|libresolv.so.*|libutil.so.*|libnss_*.so.*) continue ;;
        libfontconfig.so.*|libGL*.so.*|libEGL*.so.*|libOpenGL*.so.*|libdrm*.so.*|libgbm.so.*|libwayland-*.so.*|libvulkan.so.*) continue ;;
    esac
    cp -L "$path" "$lib/"
done
bash apps/desktop/tests/appimage.sh "$dir"
cd "$here"
curl -fLsS --retry 3 -o appimagetool https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
curl -fLsS --retry 3 -o runtime https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
sha256sum -c <<'SUMS'
ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0  appimagetool
2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  runtime
SUMS
chmod +x appimagetool
image=hanni-linux-x86_64.AppImage
ARCH=x86_64 ./appimagetool --appimage-extract-and-run --runtime-file runtime "$dir" "$image"
"./$image" --appimage-extract-and-run --help
sha256sum "$image"
