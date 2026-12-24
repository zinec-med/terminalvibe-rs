//! tvmodel://vosk/<name>.zip: the speech models on disk, for the dictation worker of the UI.
use crate::util::*;
use cef::{rc::*, *};
use std::fs::File;
use std::io::Read;
use std::sync::{Arc, Mutex};

const SCHEME: &str = "tvmodel";
/// Every process of the app has to know the scheme.
pub fn announce(r: Option<&mut SchemeRegistrar>) {
    use sys::cef_scheme_options_t::*;
    if let Some(r) = r { r.add_custom_scheme(Some(&s(SCHEME)), CEF_SCHEME_OPTION_STANDARD as i32 | CEF_SCHEME_OPTION_SECURE as i32 | CEF_SCHEME_OPTION_CORS_ENABLED as i32 | CEF_SCHEME_OPTION_FETCH_ENABLED as i32); }
}
pub fn serve() { register_scheme_handler_factory(Some(&s(SCHEME)), None, Some(&mut Models::new())); }
wrap_scheme_handler_factory! { struct Models; impl SchemeHandlerFactory {
    fn create(&self, b: Option<&mut Browser>, _f: Option<&mut Frame>, _scheme: Option<&CefString>, r: Option<&mut Request>) -> Option<ResourceHandler> {
        // The page of a browser tab has no business with them.
        let guest = b.is_none_or(|b| b.identifier() != crate::window::ID.load(std::sync::atomic::Ordering::SeqCst));
        let u = url::Url::parse(&text(r?.url())).ok()?;
        let f = u.path().trim_start_matches('/').strip_suffix(".zip").filter(|_| !guest).and_then(tv_core::stt::file).and_then(|p| File::open(p).ok());
        Some(Model::new(Arc::new(Mutex::new(f))))
    }
} }
wrap_resource_handler! { struct Model { file: Arc<Mutex<Option<File>>> } impl ResourceHandler {
    fn open(&self, _r: Option<&mut Request>, handled: Option<&mut i32>, _c: Option<&mut Callback>) -> i32 { if let Some(h) = handled { *h = 1; } 1 }
    fn response_headers(&self, r: Option<&mut Response>, len: Option<&mut i64>, _to: Option<&mut CefString>) {
        let size = self.file.lock().unwrap().as_ref().and_then(|f| f.metadata().ok()).map(|m| m.len());
        if let Some(r) = r {
            r.set_status(if size.is_some() { 200 } else { 404 });
            r.set_mime_type(Some(&s(if size.is_some() { "application/zip" } else { "text/plain" })));
            r.set_header_by_name(Some(&s("Access-Control-Allow-Origin")), Some(&s("*")), 1);
        }
        if let Some(l) = len { *l = size.unwrap_or(0) as i64; }
    }
    fn read(&self, out: *mut u8, max: i32, n: Option<&mut i32>, _c: Option<&mut ResourceReadCallback>) -> i32 {
        let b = unsafe { std::slice::from_raw_parts_mut(out, max.max(0) as usize) };
        let got = self.file.lock().unwrap().as_mut().and_then(|f| f.read(b).ok()).unwrap_or(0);
        if let Some(n) = n { *n = got as i32; }
        (got > 0).into()
    }
} }
