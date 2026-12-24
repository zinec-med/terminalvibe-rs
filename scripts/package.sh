#!/bin/bash
# Release build and packages: release/TerminalVibe-<version>-linux-x64/, .tar.gz and .deb.
# CEF_PATH: a folder with the CEF 152 binary distribution. Without it, cargo downloads one.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ "${1:-}" = --no-build ] || cargo build --release -p tv-app -p tv-native -p tv-web -p tv-core --bins
cef=${CEF_PATH:-$(dirname "$(find target/release/build -name libcef.so -print -quit)")}
[ -f "$cef/libcef.so" ] || { echo "libcef.so not found: set CEF_PATH" >&2; exit 1; }
name=TerminalVibe-$version-linux-x64 out=release/TerminalVibe-$version-linux-x64
rm -rf "$out" release/deb; mkdir -p "$out/locales"
cp target/release/terminalvibe target/release/terminalvibe-desktop target/release/terminalvibe-native target/release/terminalvibe-web target/release/terminalvibe-server "$out/"
for f in libcef.so libEGL.so libGLESv2.so libvk_swiftshader.so libvulkan.so.1 vk_swiftshader_icd.json icudtl.dat v8_context_snapshot.bin resources.pak chrome_100_percent.pak chrome_200_percent.pak chrome-sandbox; do cp -L "$cef/$f" "$out/"; done
strip --strip-unneeded "$out/libcef.so" 2>/dev/null || true
cp -L "$cef"/locales/*.pak "$out/locales/"; rm -f "$out"/locales/*_{FEMININE,MASCULINE,NEUTER}.pak
cp "$cef/LICENSE.txt" "$out/LICENSE.chromium.txt"
cp -r ui/dist "$out/ui"
cp ui/icon.png "$out/icon.png"
tar -C release -czf "release/$name.tar.gz" "$name"

deb=release/deb; app=$deb/opt/TerminalVibe
mkdir -p "$deb/DEBIAN" "$deb/usr/bin" "$deb/usr/share/applications" "$deb/usr/share/icons/hicolor/512x512/apps" "$deb/opt"
cp -r "$out" "$app"; chmod 4755 "$app/chrome-sandbox"
ln -s /opt/TerminalVibe/terminalvibe "$deb/usr/bin/terminalvibe"
cp ui/icon.png "$deb/usr/share/icons/hicolor/512x512/apps/terminalvibe.png"
printf '[Desktop Entry]\nName=TerminalVibe\nComment=Terminal multiplexer with native browser tabs\nExec=/opt/TerminalVibe/terminalvibe-desktop %%U\nIcon=terminalvibe\nTerminal=false\nType=Application\nCategories=Utility;TerminalEmulator;\nStartupWMClass=terminalvibe-desktop\n' > "$deb/usr/share/applications/terminalvibe.desktop"
printf '[Desktop Entry]\nName=TerminalVibe Native\nComment=Workspaces, terminals and web pages: fast and small\nExec=/opt/TerminalVibe/terminalvibe-native %%U\nIcon=terminalvibe\nTerminal=false\nType=Application\nCategories=Utility;TerminalEmulator;\nStartupWMClass=terminalvibe-native\n' > "$deb/usr/share/applications/terminalvibe-native.desktop"
printf 'Package: terminalvibe\nVersion: %s\nArchitecture: amd64\nMaintainer: TerminalVibe\nInstalled-Size: %s\nSection: utils\nPriority: optional\nDepends: libasound2 | libasound2t64, libatk-bridge2.0-0 | libatk-bridge2.0-0t64, libcups2 | libcups2t64, libgbm1, libgtk-3-0 | libgtk-3-0t64, libnss3, libxkbcommon0, libxkbcommon-x11-0\nDescription: Terminal multiplexer with native browser tabs\n' "$version" "$(du -sk "$deb" | cut -f1)" > "$deb/DEBIAN/control"
dpkg-deb --root-owner-group -Zxz -z1 --build "$deb" "release/terminalvibe_${version}_amd64.deb" >/dev/null
rm -rf "$deb"; du -sh release/*
