#!/bin/bash
# Linux: release/TerminalVibe-<version>-x86_64.AppImage, -linux-x64.tar.gz, terminalvibe_<version>_amd64.deb, and
# -linux-x64-light.tar.gz, the program alone: browser tabs then use a browser of the computer.
# Needs: squashfs-tools, dpkg. CEF_PATH: a folder with the CEF 152 files. Without it, cargo downloads them.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
gzip_cmd=gzip; command -v pigz >/dev/null 2>&1 && gzip_cmd=pigz
if [ "${1:-}" = --light ]; then
  [ "${2:-}" = --no-build ] || cargo build --release -p tv-native --bin terminalvibe-native
  work=target/pack-linux-light; rm -rf "$work"; mkdir -p release "$work"
  light=TerminalVibe-$version-linux-x64-light; mkdir "$work/$light"
  cp target/release/terminalvibe-native ui/icon.png "$work/$light/"
  chmod 755 "$work/$light/terminalvibe-native"
  tar -C "$work" --owner=0 --group=0 -I "$gzip_cmd" -cf "release/$light.tar.gz" "$light"
  rm -rf "$work"; ls -la "release/$light.tar.gz"
  exit 0
fi
[ "${1:-}" = --no-build ] || cargo build --release -p tv-native -p tv-web --bins
cef=${CEF_PATH:-$(dirname "$(find target/release/build -name libcef.so -print -quit)")}
[ -f "$cef/libcef.so" ] || { echo "libcef.so not found: set CEF_PATH" >&2; exit 1; }
work=target/pack-linux; rm -rf "$work"; mkdir -p release "$work"

# ── The program and its engine ──
name=TerminalVibe-$version-linux-x64; app=$work/$name; mkdir -p "$app/locales"
cp target/release/terminalvibe-native target/release/terminalvibe-web ui/icon.png "$app/"
for f in libcef.so libEGL.so libGLESv2.so libvk_swiftshader.so libvulkan.so.1 vk_swiftshader_icd.json icudtl.dat v8_context_snapshot.bin resources.pak chrome_100_percent.pak chrome_200_percent.pak chrome-sandbox; do cp -L "$cef/$f" "$app/"; done
strip --strip-unneeded "$app/libcef.so"
cp -L "$cef"/locales/*.pak "$app/locales/"; rm -f "$app"/locales/*_{FEMININE,MASCULINE,NEUTER}.pak
[ ! -f "$cef/LICENSE.txt" ] || cp "$cef/LICENSE.txt" "$app/LICENSE.chromium.txt"
chmod 755 "$app"/terminalvibe-* "$app/chrome-sandbox"
gzip_cmd=gzip; command -v pigz >/dev/null 2>&1 && gzip_cmd=pigz
tar -C "$work" --owner=0 --group=0 -I "$gzip_cmd" -cf "release/$name.tar.gz" "$name"

# ── The program alone ──
light=TerminalVibe-$version-linux-x64-light; mkdir "$work/$light"; cp "$app/terminalvibe-native" "$app/icon.png" "$work/$light/"
tar -C "$work" --owner=0 --group=0 -I "$gzip_cmd" -cf "release/$light.tar.gz" "$light"

# ── AppImage: a small starter by the AppImage project, and the files packed behind it ──
runtime=$work/runtime; curl -fsSL --retry 3 -o "$runtime" https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
echo "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  $runtime" | sha256sum -c --quiet
dir=$work/AppDir; mkdir -p "$dir/app"; cp -r "$app/." "$dir/app/"
cp assets/linux/terminalvibe.desktop "$dir/"; cp ui/icon.png "$dir/terminalvibe.png"; cp ui/icon.png "$dir/.DirIcon"; install -m 755 assets/linux/AppRun "$dir/AppRun"
mksquashfs "$dir" "$work/files" -root-owned -noappend -comp zstd -quiet -no-progress
out=release/TerminalVibe-$version-x86_64.AppImage; cat "$runtime" "$work/files" > "$out"; chmod 755 "$out"

# ── Debian and Ubuntu ──
deb=$work/deb; mkdir -p "$deb/DEBIAN" "$deb/usr/bin" "$deb/usr/share/applications" "$deb/usr/share/icons/hicolor/512x512/apps" "$deb/opt/TerminalVibe"
cp -r "$app/." "$deb/opt/TerminalVibe/"; chmod 4755 "$deb/opt/TerminalVibe/chrome-sandbox"
ln -s /opt/TerminalVibe/terminalvibe-native "$deb/usr/bin/terminalvibe"
cp ui/icon.png "$deb/usr/share/icons/hicolor/512x512/apps/terminalvibe.png"; cp assets/linux/terminalvibe.desktop "$deb/usr/share/applications/"
cat > "$deb/DEBIAN/control" <<C
Package: terminalvibe
Version: $version
Architecture: amd64
Maintainer: TerminalVibe
Installed-Size: $(du -sk "$deb" | cut -f1)
Section: utils
Priority: optional
Depends: libc6, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libasound2 | libasound2t64, libatk-bridge2.0-0 | libatk-bridge2.0-0t64, libcups2 | libcups2t64, libgbm1, libgtk-3-0 | libgtk-3-0t64, libnss3
Description: Terminals, agent chats and web pages in one fast window
C
dpkg-deb --root-owner-group -Zzstd --build "$deb" "release/terminalvibe_${version}_amd64.deb" >/dev/null
rm -rf "$work"; ls -la release | grep -i "$version"
