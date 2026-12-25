#!/bin/bash
# macOS: release/TerminalVibe-<version>-mac.dmg, for Apple's and Intel's processors. To be run on a Mac with Xcode's tools.
# The app is signed for itself only (no developer account): macOS asks before its first start.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export MACOSX_DEPLOYMENT_TARGET=11.0
[ "${1:-}" = --no-build ] || for t in aarch64-apple-darwin x86_64-apple-darwin; do rustup target add $t; cargo build --release --target $t -p tv-native; done
work=target/pack-mac; rm -rf "$work"; app=$work/image/TerminalVibe.app; mkdir -p release "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/terminalvibe-native" target/{aarch64,x86_64}-apple-darwin/release/terminalvibe-native
sed "s/@VERSION@/$version/" assets/mac/Info.plist > "$app/Contents/Info.plist"; plutil -lint "$app/Contents/Info.plist"
set=$work/icon.iconset; mkdir "$set"
for s in 16 32 128 256 512; do sips -z $s $s ui/icon.png --out "$set/icon_${s}x$s.png" >/dev/null; sips -z $((s * 2)) $((s * 2)) ui/icon.png --out "$set/icon_${s}x$s@2x.png" >/dev/null; done
iconutil -c icns -o "$app/Contents/Resources/icon.icns" "$set"
codesign --force --sign - "$app"; codesign --verify --strict "$app"
ln -s /Applications "$work/image/Applications"
rm -f "release/TerminalVibe-$version-mac.dmg"; hdiutil create -volname TerminalVibe -srcfolder "$work/image" -fs HFS+ -format UDZO "release/TerminalVibe-$version-mac.dmg"
ls -la release
