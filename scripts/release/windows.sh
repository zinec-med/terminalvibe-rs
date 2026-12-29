#!/bin/bash
# Windows, built on Linux with MinGW: release/TerminalVibe-<version>-windows-setup.exe, -windows-x64.zip (the same without
# installing) and -windows-x64-light.zip, the program alone: browser tabs then use a browser of the computer.
# Needs: rustup target add x86_64-pc-windows-gnu; apt install mingw-w64 mingw-w64-tools nsis zip unzip curl.
# CEF_WIN: a folder with Chromium's Windows files. Without it they are fetched from NuGet (chromiumembeddedframework.runtime.win-x64).
set -euo pipefail
cd "$(dirname "$0")/../.."
target=x86_64-pc-windows-gnu cefversion=152.0.6 tmp=$PWD/target/cef-windows
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ "${1:-}" = --light ]; then
  bin=${TV_BIN:-target/$target/release}
  [ "${2:-}" = --no-build ] || cargo build --release --target $target -p tv-native --bin terminalvibe-native
  need=$(x86_64-w64-mingw32-objdump -p "$bin/terminalvibe-native.exe" | grep -E 'DLL Name: lib(gcc|stdc\+\+|winpthread)' || true); [ -z "$need" ] || { echo "$need" >&2; exit 1; }
  mkdir -p release; out=$PWD/release/TerminalVibe-$version-windows-x64-light.zip; rm -f "$out"
  zip -q -j "$out" "$bin/terminalvibe-native.exe"
  ls -la "$out"
  exit 0
fi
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
bin=${TV_BIN:-target/$target/release}
[ "${1:-}" = --no-build ] || cargo --config "$tmp/link.toml" build --release --target $target -p tv-native -p tv-web --bins
work=$PWD/target/pack-windows; rm -rf "$work"; mkdir -p release
name=TerminalVibe-$version-windows-x64 app=$work/TerminalVibe; mkdir -p "$app/locales"
for p in terminalvibe-native terminalvibe-web; do cp "$bin/$p.exe" "$app/"; done
for f in libcef.dll chrome_elf.dll libEGL.dll libGLESv2.dll d3dcompiler_47.dll dxcompiler.dll dxil.dll vk_swiftshader.dll vk_swiftshader_icd.json vulkan-1.dll icudtl.dat v8_context_snapshot.bin resources.pak chrome_100_percent.pak chrome_200_percent.pak; do cp "$CEF_WIN/$f" "$app/"; done
cp "$CEF_WIN"/locales/*.pak "$app/locales/"; rm -f "$app"/locales/*_{FEMININE,MASCULINE,NEUTER}.pak
[ ! -f "$CEF_WIN/LICENSE.txt" ] || cp "$CEF_WIN/LICENSE.txt" "$app/LICENSE.chromium.txt"
sed 's/$/\r/' > "$app/START-HERE.txt" <<'T'
TerminalVibe

terminalvibe-native.exe     Start this one. Chromium runs only while a browser tab is open.
terminalvibe-web.exe        The browser tabs. The app starts it by itself.

Keep the files together in one folder.
Windows may warn because the programs are not signed: "More info", then "Run anyway".
Browser tabs of the built-in engine run without Chromium's sandbox: use another browser for sites you
don't trust, or choose Chrome, Edge or Brave for the tabs (Settings, General, Browser engine).
T
# Libraries of the compiler that no Windows has: there must be none.
need=$(x86_64-w64-mingw32-objdump -p "$app"/terminalvibe*.exe | grep -E 'DLL Name: lib(gcc|stdc\+\+|winpthread)' || true); [ -z "$need" ] || { echo "$need" >&2; exit 1; }
rm -f release/TerminalVibe-"$version"-windows-*; out=$PWD/release; (cd "$work"; zip -q -r "$out/$name.zip" TerminalVibe; zip -q -j "$out/$name-light.zip" TerminalVibe/terminalvibe-native.exe)
makensis -V2 -DVERSION="$version" -DFROM="$app" -DOUT="$PWD/release/TerminalVibe-$version-windows-setup.exe" -DICON="$PWD/assets/windows/app.ico" assets/windows/setup.nsi
rm -rf "$work"; ls -la release | grep windows
