#!/bin/bash
# The Windows programs, built on Linux with MinGW: release/TerminalVibe-<version>-windows-x64/ and .zip.
# Needs: rustup target add x86_64-pc-windows-gnu; apt install mingw-w64 mingw-w64-tools zip unzip curl.
# CEF_WIN: a folder with Chromium's Windows files. Without it they are fetched from NuGet (chromiumembeddedframework.runtime.win-x64).
set -euo pipefail
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu cefversion=152.0.6 tmp=$PWD/target/cef-windows
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p "$tmp"
if [ -z "${CEF_WIN:-}" ]; then
  CEF_WIN=$tmp/files
  if [ ! -f "$CEF_WIN/libcef.dll" ]; then
    id=chromiumembeddedframework.runtime.win-x64
    curl -fL --retry 3 -o "$tmp/cef.zip" "https://api.nuget.org/v3-flatcontainer/$id/$cefversion/$id.$cefversion.nupkg"
    mkdir -p "$tmp/x"; unzip -q -o "$tmp/cef.zip" -d "$tmp/x"
    rm -rf "$CEF_WIN"; mkdir -p "$CEF_WIN"; cp -r "$tmp"/x/runtimes/win-x64/native/. "$tmp/x/LICENSE.txt" "$CEF_WIN/"
    [ -d "$CEF_WIN/locales" ] || { mkdir "$CEF_WIN/locales"; find "$tmp/x" -path '*locales*' -name '*.pak' -exec cp {} "$CEF_WIN/locales/" \;; }
  fi
fi
CEF_WIN=$(realpath "$CEF_WIN")
if [ ! -f "$tmp/lib/liblibcef.a" ]; then # what the linker needs to know about libcef.dll
  mkdir -p "$tmp/lib"; (cd "$tmp/lib"; gendef "$CEF_WIN/libcef.dll" >/dev/null 2>&1; x86_64-w64-mingw32-dlltool -d libcef.def -D libcef.dll -l liblibcef.a)
fi
cat > "$tmp/link.toml" <<L
[target.$target.cef_dll_wrapper]
rustc-link-search = ["native=$tmp/lib"]
rustc-link-lib = ["dylib=libcef"]
CEF_DIR = "$CEF_WIN"
L
[ "${1:-}" = --no-build ] || cargo --config "$tmp/link.toml" build --release --target $target -p tv-app -p tv-native -p tv-web -p tv-core --bins
name=TerminalVibe-$version-windows-x64 out=release/TerminalVibe-$version-windows-x64
rm -rf "$out"; mkdir -p "$out/locales"
for p in terminalvibe terminalvibe-desktop terminalvibe-native terminalvibe-web terminalvibe-server; do cp "target/$target/release/$p.exe" "$out/"; done
for f in libcef.dll chrome_elf.dll libEGL.dll libGLESv2.dll d3dcompiler_47.dll dxcompiler.dll dxil.dll vk_swiftshader.dll vk_swiftshader_icd.json vulkan-1.dll icudtl.dat v8_context_snapshot.bin resources.pak chrome_100_percent.pak chrome_200_percent.pak; do cp "$CEF_WIN/$f" "$out/"; done
cp "$CEF_WIN"/locales/*.pak "$out/locales/"; rm -f "$out"/locales/*_{FEMININE,MASCULINE,NEUTER}.pak
[ ! -f "$CEF_WIN/LICENSE.txt" ] || cp "$CEF_WIN/LICENSE.txt" "$out/LICENSE.chromium.txt"
cp -r ui/dist "$out/ui"
sed 's/$/\r/' > "$out/START-HERE.txt" <<'T'
TerminalVibe

terminalvibe-native.exe     START THIS ONE. The fast, light app: about 20 MB of memory.
                            Chromium runs only while a browser tab is open.
                            Still missing here: agent chats and some smaller things.

terminalvibe-desktop.exe    The complete app with every feature. Chromium draws its whole
                            window, so it takes about 400 MB from the start.

The other files belong to these two: keep them together in one folder.
terminalvibe-web.exe        the browser tabs of the native app (it starts it by itself)
terminalvibe.exe            the command line
terminalvibe-server.exe     the app in any browser: http://localhost:6969

Windows may warn because the programs are not signed: "More info", then "Run anyway".
Browser tabs run without Chromium's sandbox: use another browser for sites you don't trust.
T
x86_64-w64-mingw32-objdump -p "$out"/terminalvibe*.exe | sed -n 's/.*DLL Name: \(lib\(gcc\|stdc++\|winpthread\).*\)/needs \1/p' | sort -u >&2 # must print nothing
rm -f "release/$name.zip"; (cd release; zip -q -r "$name.zip" "$name"); du -sh "$out" "release/$name.zip"
