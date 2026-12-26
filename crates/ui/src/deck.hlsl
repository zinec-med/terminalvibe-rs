// What deck.rs writes down, drawn by the graphics card. Compiled ahead of time into deck.vs and deck.ps: see scripts/shaders.sh.
cbuffer Window : register(b0) { float2 size; float2 unused; };
Texture2D<float> ink : register(t0);
Texture2D<float4> dye : register(t1);
Texture2D<float4> pic : register(t2);

struct Quad { int4 at : AT; float4 r : R; float4 p : P; uint c : C; uint k : K; uint n : SV_VertexID; };
struct Dot { float4 pos : SV_Position; nointerpolation float4 r : R; nointerpolation float4 p : P; nointerpolation float4 c : C; nointerpolation uint k : K; };

Dot corner_of(Quad q) {
    Dot d; float x = (q.n & 1) ? q.at.z : q.at.x; float y = (q.n & 2) ? q.at.w : q.at.y;
    d.pos = float4(x / size.x * 2 - 1, 1 - y / size.y * 2, 0, 1); d.r = q.r; d.p = q.p; d.k = q.k;
    d.c = float4((q.c >> 16) & 255, (q.c >> 8) & 255, q.c & 255, q.c >> 24) / 255.0; return d;
}
// How far inside the shape's edge a point is. The corners are superellipses, or round.
float inside(float2 at, float4 r, float rad, float power) {
    float edge = min(min(at.x - r.x, r.z - at.x), min(at.y - r.y, r.w - at.y));
    float2 d = max(r.xy + rad - at, at - r.zw + rad); float2 b = d * d; float far = power > 3 ? sqrt(sqrt(dot(b, b))) : sqrt(b.x + b.y);
    return (min(d.x, d.y) <= 0 || rad <= 0) ? edge : rad - far;
}
float4 paint(Dot i) : SV_Target {
    float2 at = i.pos.xy; int2 cell = int2(floor(at)); float4 c = i.c;
    if (i.k == 1) { float d = inside(at, i.r, i.p.x, i.p.y); if (i.p.z > 0) d = min(d, i.p.z - d); c.a *= saturate(d + 0.5); }
    else if (i.k == 2) { float t = saturate((inside(at, i.r, i.p.x, 4) + i.p.y) / (2 * i.p.y)); c.a *= t * t * (3 - 2 * t); }
    else if (i.k == 3) { int2 o = int2(i.r.xy); int2 u = int2(i.p.x > 0 ? o.x - cell.x : cell.x + o.x, cell.y + o.y); c.a *= ink.Load(int3(u, 0)); }
    else if (i.k == 4) { int2 o = int2(i.r.xy); int2 u = int2(i.p.x > 0 ? o.x - cell.x : cell.x + o.x, cell.y + o.y); float4 t = dye.Load(int3(u, 0)); c = float4(t.rgb, t.a * c.a); }
    else if (i.k == 5) { float4 t = pic.Load(int3(cell - int2(i.r.xy), 0)); c = float4(t.rgb, (i.p.z > 0 ? 1 : t.a) * c.a); if (i.p.x > 0) c.a *= saturate(inside(at, i.r, i.p.x, i.p.y) + 0.5); }
    else if (i.k == 6) {
        float2 u = clamp((at - i.r.xy) / i.p.x + i.r.xy - 0.5, 0, size - 2); int2 o = int2(u); float2 f = u - o;
        float3 a = lerp(pic.Load(int3(o, 0)).rgb, pic.Load(int3(o + int2(1, 0), 0)).rgb, f.x); float3 b = lerp(pic.Load(int3(o + int2(0, 1), 0)).rgb, pic.Load(int3(o + int2(1, 1), 0)).rgb, f.x); c = float4(lerp(a, b, f.y), c.a);
    }
    else if (i.k == 7) {
        uint2 n = uint2(int2(floor((cell - float2(i.p.z, i.r.y)) / i.p.y))); uint g = (n.x * 0x9e3779b1u) ^ (n.y * 0x85ebca77u); g ^= g >> 15; g *= 0x2c1b3c6du; g ^= g >> 13; float v = g % 100u;
        c.a *= saturate(inside(at, i.r, i.p.x, 2) + 0.5) * (v < 48 ? 0.13 : 0.13 + (v - 48) / 52 * 0.5);
    }
    else if (i.k == 8) { float2 d = i.r.zw - i.r.xy; float2 o = at - i.r.xy; float t = saturate(dot(o, d) / max(dot(d, d), 1e-6)); c.a *= saturate(i.p.x - length(o - t * d) + 0.5); }
    return c;
}
