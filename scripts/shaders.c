/* Compiles deck.hlsl with Microsoft's own d3dcompiler_47.dll (it lies beside this program), so that the app needs no compiler where it runs. */
#include <windows.h>
#include <d3dcommon.h>
#include <stdio.h>
typedef HRESULT (WINAPI *Compile)(LPCVOID, SIZE_T, LPCSTR, const D3D_SHADER_MACRO *, ID3DInclude *, LPCSTR, LPCSTR, UINT, UINT, ID3DBlob **, ID3DBlob **);
static int one(Compile f, const char *src, size_t n, const char *entry, const char *kind, const char *out) {
    ID3DBlob *code = 0, *err = 0; HRESULT r = f(src, n, "deck.hlsl", 0, 0, entry, kind, 1u << 15 /* optimize as far as it goes */, 0, &code, &err);
    if (err) fprintf(stderr, "%s\n", (char *)err->lpVtbl->GetBufferPointer(err)); if (FAILED(r)) { fprintf(stderr, "%s: %lx\n", entry, r); return 1; }
    FILE *o = fopen(out, "wb"); fwrite(code->lpVtbl->GetBufferPointer(code), 1, code->lpVtbl->GetBufferSize(code), o); fclose(o); printf("%s: %u bytes\n", out, (unsigned)code->lpVtbl->GetBufferSize(code)); return 0;
}
int main(int n, char **v) {
    static char src[65536]; FILE *i = fopen(v[1], "rb"); if (!i) return 2; size_t len = fread(src, 1, sizeof src, i); fclose(i);
    Compile f = (Compile)GetProcAddress(LoadLibraryA("d3dcompiler_47.dll"), "D3DCompile"); if (!f) return 3;
    return one(f, src, len, "corner_of", "vs_4_0", "deck.vs") | one(f, src, len, "paint", "ps_4_0", "deck.ps");
}
