//! How the picture gets to the screen on Windows. Copied into the window with GDI, the screen may be drawn when half of it is new:
//! that flickers when something scrolls. Here a whole picture takes the place of the one before, between two of the screen's own,
//! as Chromium does it. The device is Windows' own on the processor, for which no driver is loaded, or the graphics card if the settings say so.
use crate::paint::Rect;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, RECT, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::WaitForSingleObject;

const FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
/// `free`: the screen took the last picture, and the next one can be painted. `last`: what was new in the picture before; none: all of it.
pub struct Flip { /** Whether it is the graphics card's. */ pub card: bool, 
    /// The picture as the graphics card has it, and what draws it there.
    board: Option<crate::card::Board>, ctx: ID3D11DeviceContext, chain: IDXGISwapChain1, signal: Option<HANDLE>, flags: DXGI_SWAP_CHAIN_FLAG, size: (i32, i32), free: bool, last: Option<Vec<Rect>> }
impl Flip {
    pub fn new(window: isize, size: (i32, i32), ground: u32, card: bool) -> Result<Flip> {
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(None, if card { D3D_DRIVER_TYPE_HARDWARE } else { D3D_DRIVER_TYPE_WARP }, HMODULE::default(), D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.unwrap(), ctx.unwrap());
            let maker: IDXGIFactory2 = dev.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?; let window = HWND(window as _);
            let make = |flags: DXGI_SWAP_CHAIN_FLAG| { let d = DXGI_SWAP_CHAIN_DESC1 { Width: size.0 as u32, Height: size.1 as u32, Format: DXGI_FORMAT_B8G8R8A8_UNORM, Stereo: false.into(), SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, Scaling: DXGI_SCALING_NONE, SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, AlphaMode: DXGI_ALPHA_MODE_IGNORE, Flags: flags.0 as u32 }; maker.CreateSwapChainForHwnd(&dev, window, &d, None, None) };
            // Windows before 8.1 tells nothing of when it took a picture.
            let (chain, two) = match make(FLAGS).and_then(|c| c.cast::<IDXGISwapChain2>().map(|t| (c, t))) { Ok((c, t)) => (c, Some(t)), Err(_) => (make(DXGI_SWAP_CHAIN_FLAG(0))?, None) };
            let _ = maker.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
            // What a growing window shows before it is painted.
            let part = |n: u32| (ground >> n & 255) as f32 / 255.0; let _ = chain.SetBackgroundColor(&DXGI_RGBA { r: part(16), g: part(8), b: part(0), a: 1.0 });
            let signal = two.map(|t| { let _ = t.SetMaximumFrameLatency(1); t.GetFrameLatencyWaitableObject() }).filter(|h| !h.is_invalid());
            let board = if card { Some(crate::card::Board::new(&dev, &ctx, size)?) } else { None };
            Ok(Flip { card, board, ctx, chain, signal, flags: if signal.is_some() { FLAGS } else { DXGI_SWAP_CHAIN_FLAG(0) }, size, free: false, last: None })
        }
    }
    /// Until the screen took the last picture. False: it took too long, as when nothing of the window shows.
    pub fn turn(&mut self) -> bool { let Some(s) = self.signal else { return false }; if !self.free { self.free = unsafe { WaitForSingleObject(s, 40) } == WAIT_OBJECT_0; } self.free }
    /// `new`: what is not as it was; none: all of it.
    pub fn show(&mut self, px: &[u32], size: (i32, i32), new: &[Rect]) -> Result<()> {
        let all = Rect::new(0, 0, size.0, size.1); let some = !new.is_empty(); let mut new: Vec<Rect> = new.iter().map(|r| r.cut(&all)).filter(|r| r.w > 0 && r.h > 0).collect(); if some && new.is_empty() { new.push(Rect::new(0, 0, 1, 1)); }
        unsafe {
            if size != self.size { self.chain.ResizeBuffers(2, size.0 as u32, size.1 as u32, DXGI_FORMAT_UNKNOWN, self.flags)?; self.size = size; self.last = None; new.clear(); }
            let back: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            let put = |r: &Rect| { let from = D3D11_BOX { left: r.x as u32, top: r.y as u32, front: 0, right: (r.x + r.w) as u32, bottom: (r.y + r.h) as u32, back: 1 }; self.ctx.UpdateSubresource(&back, 0, Some(&from), px[(r.y * size.0 + r.x) as usize..].as_ptr().cast(), size.0 as u32 * 4, 0); };
            // This one of the two has not seen what was new the last time either.
            match &self.last { Some(l) if !new.is_empty() => { l.iter().chain(&new).for_each(put); } _ => put(&all) }
            let mut dirty: Vec<RECT> = new.iter().map(|r| RECT { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h }).collect();
            let what = DXGI_PRESENT_PARAMETERS { DirtyRectsCount: dirty.len() as u32, pDirtyRects: dirty.as_mut_ptr(), ..Default::default() };
            self.chain.Present1(1, DXGI_PRESENT(0), &what).ok()?;
            self.last = Some(if new.is_empty() { vec![all] } else { new }); self.free = false; Ok(())
        }
    }
    /// The same with a graphics card, as Chromium does it: it draws all of it, and the picture stays there.
    pub fn draw(&mut self, d: &mut crate::deck::Deck, new: &[Rect]) -> Result<()> {
        let (size, all) = (d.size, d.all()); let some = !new.is_empty(); let mut new: Vec<Rect> = new.iter().map(|r| r.cut(&all)).filter(|r| r.w > 0 && r.h > 0).collect(); if some && new.is_empty() { new.push(Rect::new(0, 0, 1, 1)); } let b = self.board.as_mut().ok_or_else(windows::core::Error::empty)?;
        unsafe {
            if size != self.size { self.chain.ResizeBuffers(2, size.0 as u32, size.1 as u32, DXGI_FORMAT_UNKNOWN, self.flags)?; b.resize(size)?; self.size = size; new.clear(); }
            b.run(d)?; let back: ID3D11Texture2D = self.chain.GetBuffer(0)?; self.ctx.CopyResource(&back, &b.it);
            let mut dirty: Vec<RECT> = new.iter().map(|r| RECT { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h }).collect();
            let what = DXGI_PRESENT_PARAMETERS { DirtyRectsCount: dirty.len() as u32, pDirtyRects: dirty.as_mut_ptr(), ..Default::default() };
            self.chain.Present1(1, DXGI_PRESENT(0), &what).ok()?; self.free = false; Ok(())
        }
    }
    /// What it shows, for a check.
    pub fn read(&self) -> Option<Vec<u32>> { self.board.as_ref()?.read().ok() }
}
impl Drop for Flip { fn drop(&mut self) { unsafe { self.ctx.ClearState(); self.ctx.Flush(); if let Some(s) = self.signal { let _ = CloseHandle(s); } } } }
