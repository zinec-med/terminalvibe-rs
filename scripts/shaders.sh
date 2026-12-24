#!/usr/bin/env bash
# After a change of crates/ui/src/deck.hlsl: makes deck.vs and deck.ps again. Needs mingw, and Wine (or Windows).
# D3DCOMPILER: where Microsoft's d3dcompiler_47.dll is, for instance the one that comes with CEF.
set -e; here=$(cd "$(dirname "$0")/.." && pwd); t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
cp "${D3DCOMPILER:?the path of d3dcompiler_47.dll}" "$here/crates/ui/src/deck.hlsl" "$t"
x86_64-w64-mingw32-gcc -O1 -o "$t/shaders.exe" "$here/scripts/shaders.c"
cd "$t"; WINEDLLOVERRIDES=d3dcompiler_47=n ${WINE-wine} ./shaders.exe deck.hlsl; cp deck.vs deck.ps "$here/crates/ui/src/"
