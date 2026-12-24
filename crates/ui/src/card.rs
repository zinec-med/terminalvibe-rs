//! What deck.rs writes down, drawn by the graphics card with Direct3D 11: one pair of shaders, one list of rectangles for each picture.
use crate::deck::{Deck, Id, Op, Quad, DYES, SHEET};
use crate::paint::Rect;
use std::collections::HashMap;
use windows::core::{s, Error, Result};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

struct Sheet { it: ID3D11Texture2D, view: ID3D11ShaderResourceView, size: (i32, i32) }
pub struct Board { dev: ID3D11Device, ctx: ID3D11DeviceContext, /** The window's picture, which stays from one frame to the next. */ pub it: ID3D11Texture2D, target: ID3D11RenderTargetView, aside: Option<ID3D11Texture2D>, size: (i32, i32), ink: Sheet, dye: Sheet, pics: HashMap<Id, Sheet>, list: Option<(ID3D11Buffer, usize)>, window: ID3D11Buffer }
fn some<T>(t: Option<T>) -> Result<T> { t.ok_or_else(|| Error::from_hresult(E_FAIL)) }
fn edge(x: i32, y: i32, w: i32, h: i32) -> D3D11_BOX { D3D11_BOX { left: x as u32, top: y as u32, front: 0, right: (x + w) as u32, bottom: (y + h) as u32, back: 1 } }
fn texture(dev: &ID3D11Device, size: (i32, i32), kind: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> Result<ID3D11Texture2D> {
    let d = D3D11_TEXTURE2D_DESC { Width: size.0.max(1) as u32, Height: size.1.max(1) as u32, MipLevels: 1, ArraySize: 1, Format: kind, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: bind.0 as u32, ..Default::default() };
    let mut t = None; unsafe { dev.CreateTexture2D(&d, None, Some(&mut t))?; } some(t)
}
fn sheet(dev: &ID3D11Device, size: (i32, i32), kind: DXGI_FORMAT) -> Result<Sheet> { let it = texture(dev, size, kind, D3D11_BIND_SHADER_RESOURCE)?; let mut v = None; unsafe { dev.CreateShaderResourceView(&it, None, Some(&mut v))?; } Ok(Sheet { it, view: some(v)?, size }) }
fn window(dev: &ID3D11Device, size: (i32, i32)) -> Result<(ID3D11Texture2D, ID3D11RenderTargetView)> { let t = texture(dev, size, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?; let mut v = None; unsafe { dev.CreateRenderTargetView(&t, None, Some(&mut v))?; } Ok((t, some(v)?)) }
impl Board {
    pub fn new(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, size: (i32, i32)) -> Result<Board> {
        unsafe {
            let (vs, ps) = (include_bytes!("deck.vs"), include_bytes!("deck.ps")); let (mut v, mut p, mut l) = (None, None, None);
            dev.CreateVertexShader(vs, None, Some(&mut v))?; dev.CreatePixelShader(ps, None, Some(&mut p))?;
            let of = |name, format, at| D3D11_INPUT_ELEMENT_DESC { SemanticName: name, SemanticIndex: 0, Format: format, InputSlot: 0, AlignedByteOffset: at, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1 };
            dev.CreateInputLayout(&[of(s!("AT"), DXGI_FORMAT_R16G16B16A16_SINT, 0), of(s!("R"), DXGI_FORMAT_R32G32B32A32_FLOAT, 8), of(s!("P"), DXGI_FORMAT_R32G32B32A32_FLOAT, 24), of(s!("C"), DXGI_FORMAT_R32_UINT, 40), of(s!("K"), DXGI_FORMAT_R32_UINT, 44)], vs, Some(&mut l))?;
            let mut b = D3D11_BLEND_DESC::default(); b.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC { BlendEnable: true.into(), SrcBlend: D3D11_BLEND_SRC_ALPHA, DestBlend: D3D11_BLEND_INV_SRC_ALPHA, BlendOp: D3D11_BLEND_OP_ADD, SrcBlendAlpha: D3D11_BLEND_ONE, DestBlendAlpha: D3D11_BLEND_ONE, BlendOpAlpha: D3D11_BLEND_OP_MAX, RenderTargetWriteMask: 7 };
            let mut blend = None; dev.CreateBlendState(&b, Some(&mut blend))?;
            let mut raster = None; dev.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ..Default::default() }, Some(&mut raster))?;
            let mut buf = None; dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut buf))?;
            ctx.IASetInputLayout(l.as_ref()); ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP); ctx.VSSetShader(v.as_ref(), None); ctx.PSSetShader(p.as_ref(), None); ctx.OMSetBlendState(blend.as_ref(), None, u32::MAX); ctx.RSSetState(raster.as_ref()); ctx.VSSetConstantBuffers(0, Some(std::slice::from_ref(&buf))); ctx.PSSetConstantBuffers(0, Some(std::slice::from_ref(&buf)));
            let (ink, dye) = (sheet(dev, (SHEET, SHEET), DXGI_FORMAT_R8_UNORM)?, sheet(dev, (DYES, DYES), DXGI_FORMAT_B8G8R8A8_UNORM)?); ctx.PSSetShaderResources(0, Some(&[Some(ink.view.clone()), Some(dye.view.clone())]));
            let (it, target) = window(dev, size)?; let b = Board { dev: dev.clone(), ctx: ctx.clone(), it, target, aside: None, size, ink, dye, pics: HashMap::new(), list: None, window: some(buf)? }; b.fits(); Ok(b)
        }
    }
    fn fits(&self) { let n = [self.size.0 as f32, self.size.1 as f32, 0.0, 0.0]; unsafe { self.ctx.UpdateSubresource(&self.window, 0, None, n.as_ptr().cast(), 0, 0); self.ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: n[0], Height: n[1], MinDepth: 0.0, MaxDepth: 1.0 }])); } }
    /// The window has another size: what was kept of it is of no use.
    pub fn resize(&mut self, size: (i32, i32)) -> Result<()> { if size != self.size { self.aside = None; self.pics.retain(|i, _| *i >> 63 == 1); // (the pages are sent again too)
        (self.it, self.target) = window(&self.dev, size)?; self.size = size; self.fits(); } Ok(()) }
    fn lay(&self, t: &ID3D11Texture2D, r: &Rect, data: *const core::ffi::c_void, pitch: i32) { unsafe { self.ctx.UpdateSubresource(t, 0, Some(&edge(r.x, r.y, r.w, r.h)), data, pitch as u32, 0); } }
    /// What goes from one place to another within a picture goes by a third.
    fn copy(&self, to: &ID3D11Texture2D, x: i32, y: i32, from: &ID3D11Texture2D, r: &Rect) { unsafe { self.ctx.CopySubresourceRegion(to, 0, x as u32, y as u32, 0, from, 0, Some(&edge(r.x, r.y, r.w, r.h))); } }
    fn kept(&mut self, id: Id, size: (i32, i32)) -> Result<()> { if self.pics.get(&id).is_none_or(|p| p.size != size) { self.pics.insert(id, sheet(&self.dev, size, DXGI_FORMAT_B8G8R8A8_UNORM)?); } Ok(()) }
    fn quads(&mut self, l: &[Quad]) -> Result<()> {
        if l.is_empty() { return Ok(()); }
        unsafe {
            if self.list.as_ref().is_none_or(|b| b.1 < l.len()) { let n = l.len().next_power_of_two().max(4096); let mut b = None; self.dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: (n * size_of::<Quad>()) as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() }, None, Some(&mut b))?; self.list = Some((some(b)?, n)); }
            let b = &self.list.as_ref().unwrap().0; let mut m = D3D11_MAPPED_SUBRESOURCE::default(); self.ctx.Map(b, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?; std::ptr::copy_nonoverlapping(l.as_ptr(), m.pData.cast(), l.len()); self.ctx.Unmap(b, 0);
            let (b, stride, at) = (Some(b.clone()), size_of::<Quad>() as u32, 0u32); self.ctx.IASetVertexBuffers(0, 1, Some(&b), Some(&stride), Some(&at));
        }
        Ok(())
    }
    pub fn run(&mut self, d: &mut Deck) -> Result<()> {
        self.quads(&d.quads)?; unsafe { self.ctx.OMSetRenderTargets(Some(&[Some(self.target.clone())]), None); } let mut bound = 0;
        for o in d.first.iter().chain(&d.ops) { match o {
            Op::Draw(from, n, pic) => unsafe { if *pic != 0 && *pic != bound { if let Some(p) = self.pics.get(pic) { self.ctx.PSSetShaderResources(2, Some(&[Some(p.view.clone())])); bound = *pic; } } self.ctx.DrawInstanced(4, *n, 0, *from); },
            Op::Ink(r, l) => self.lay(&self.ink.it, r, l.as_ptr().cast(), r.w), Op::Dye(r, l) => self.lay(&self.dye.it, r, l.as_ptr().cast(), r.w * 4), Op::Put(r, l) => self.lay(&self.it, r, l.as_ptr().cast(), r.w * 4),
            Op::Load(id, w, h, l) => { self.pics.insert(*id, sheet(&self.dev, (*w, *h), DXGI_FORMAT_B8G8R8A8_UNORM)?); if bound == *id { bound = 0; } self.lay(&self.pics[id].it, &Rect::new(0, 0, *w, *h), l.as_ptr().cast(), *w * 4); }
            Op::Drop(id) => { self.pics.remove(id); }
            Op::Flood(id, s, c) => { self.kept(*id, *s)?; bound = 0; let l = vec![*c; (s.0 * s.1) as usize]; self.lay(&self.pics[id].it, &Rect::new(0, 0, s.0, s.1), l.as_ptr().cast(), s.0 * 4); }
            Op::Keep(id, r, at, s) => { if self.pics.get(id).is_none_or(|p| p.size != *s) { bound = 0; } self.kept(*id, *s)?; self.copy(&self.pics[id].it, at.0, at.1, &self.it, r); }
            Op::Back(id, r, at) => if let Some(p) = self.pics.get(id) { self.copy(&self.it, r.x, r.y, &p.it, &Rect::new(at.0, at.1, r.w, r.h)); },
            Op::Pass(a, b, r) => { let Some(s) = self.pics.get(a).map(|p| p.size) else { continue }; if self.pics.get(b).is_none_or(|p| p.size != s) { bound = 0; } self.kept(*b, s)?; self.copy(&self.pics[b].it, r.x, r.y, &self.pics[a].it, r); }
            Op::Shift(r, by) => { let h = r.h - by.abs(); if h <= 0 || r.w <= 0 { continue; } let (from, to) = if *by > 0 { (r.y + by, r.y) } else { (r.y, r.y - by) }; if self.aside.is_none() { self.aside = Some(texture(&self.dev, self.size, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_SHADER_RESOURCE)?); } let a = self.aside.as_ref().unwrap(); self.copy(a, 0, 0, &self.it, &Rect { y: from, h, ..*r }); self.copy(&self.it, r.x, to, a, &Rect::new(0, 0, r.w, h)); }
        } }
        d.done(); Ok(())
    }
    /// The picture as it is, for a check: it takes its time.
    pub fn read(&self) -> Result<Vec<u32>> {
        unsafe {
            let d = D3D11_TEXTURE2D_DESC { Width: self.size.0 as u32, Height: self.size.1 as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() };
            let mut t = None; self.dev.CreateTexture2D(&d, None, Some(&mut t))?; let t = some(t)?; self.ctx.CopyResource(&t, &self.it); let mut m = D3D11_MAPPED_SUBRESOURCE::default(); self.ctx.Map(&t, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut out = Vec::with_capacity((self.size.0 * self.size.1) as usize); for y in 0..self.size.1 as usize { out.extend(std::slice::from_raw_parts(m.pData.cast::<u8>().add(y * m.RowPitch as usize).cast::<u32>(), self.size.0 as usize).iter().map(|p| p & 0xffffff)); } self.ctx.Unmap(&t, 0); Ok(out)
        }
    }
}
