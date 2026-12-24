//! Workspaces, tabs and splits, read from and written to the file the whole app uses. What this window doesn't know
//! (chats, browser tabs, settings) stays in there as it was.
use serde_json::{json, Map, Value};
use tv_core::util::{hex, random_bytes};

pub fn uuid() -> String { let mut b = random_bytes::<16>(); b[6] = b[6] & 15 | 64; b[8] = b[8] & 63 | 128; let h = hex(&b); format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]) }
fn text(v: &Value) -> String { v.as_str().unwrap_or("").into() }
#[derive(Clone)] pub struct Tab { pub id: String, pub raw: Map<String, Value> }
#[derive(Clone)] pub struct Group { pub id: String, pub active: String, pub tabs: Vec<Tab>, pub raw: Map<String, Value> }
#[derive(Clone)] pub struct Split { pub id: String, pub row: bool, pub sizes: Vec<f64>, pub kids: Vec<Node>, pub raw: Map<String, Value> }
#[derive(Clone)] pub enum Node { Split(Split), Group(Group) }
#[derive(Clone)] pub struct Ws { pub id: String, pub active: String, pub layout: Option<Node>, pub raw: Map<String, Value>, pub max: Option<String> }
#[derive(Default)] pub struct Model { pub ws: Vec<Ws>, pub active: String, pub folders: Vec<Value>, pub order: Vec<(bool, String)> } // (is a folder, id)

impl Tab {
    pub fn new(cwd: Option<String>, label: Option<String>) -> Tab {
        let id = uuid();
        let l = label.or_else(|| cwd.as_deref().map(short)).filter(|l| !l.is_empty()).unwrap_or("Terminal".into());
        let mut raw = Map::new(); raw.insert("id".into(), json!(id)); raw.insert("label".into(), json!(l)); if let Some(c) = cwd { raw.insert("cwd".into(), json!(c)); }
        Tab { id, raw }
    }
    pub fn str(&self, k: &str) -> Option<&str> { self.raw.get(k)?.as_str().filter(|s| !s.is_empty()) }
    pub fn is(&self, k: &str) -> bool { self.raw.get(k).is_some_and(|v| !matches!(v, Value::Null | Value::Bool(false))) }
    pub fn label(&self) -> &str { self.str("label").unwrap_or("Terminal") }
    pub fn set(&mut self, k: &str, v: Value) { self.raw.insert(k.into(), v); }
    pub fn web(&self) -> bool { self.str("type") == Some("browser") }
    /// A terminal: neither a web page nor a chat.
    pub fn plain(&self) -> bool { !self.is("type") && !self.is("threadHistory") && !self.is("chat") }
}
/// Is this only the name of a shell, as Windows gives it to a shell's window?
pub fn shell_title(t: &str) -> bool {
    let low = t.trim().to_ascii_lowercase(); let low = ["administrator:", "administrateur :", "administrateur\u{a0}:", "administrateur:"].iter().find_map(|p| low.strip_prefix(p)).unwrap_or(&low).trim();
    let end = low.rsplit(['/', '\\']).next().unwrap_or(low); matches!(end, "powershell.exe" | "pwsh.exe" | "cmd.exe" | "powershell" | "pwsh" | "windows powershell" | "command prompt" | "invite de commandes") || end.starts_with("powershell 7")
}
#[test] fn shells() { for t in [r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe", "Windows PowerShell", "Administrator: Windows PowerShell", r"C:\Windows\system32\cmd.exe"] { assert!(shell_title(t), "{t}"); } for t in [r"C:\Users\me\site", "npm run dev", r"C:\Windows\system32\cmd.exe - npm run dev", ""] { assert!(!shell_title(t), "{t}"); } }
/// A tab's name from its folder, or from a title like "me@host: ~/src".
pub fn short(t: &str) -> String {
    // Windows names a shell's window after its file, and "cmd.exe - what runs in it".
    let low = t.to_ascii_lowercase(); if let Some(i) = low.find("cmd.exe - ") { let rest = t[i + 10..].trim(); if !rest.is_empty() { return rest.into(); } }
    if low.ends_with(".exe") { let n = low.rsplit(['/', '\\']).next().unwrap_or(&low); let n = &n[..n.len() - 4]; return match n { "powershell" | "pwsh" => "PowerShell".into(), "cmd" => "Command Prompt".into(), "wsl" => "WSL".into(), "" => t.into(), _ => t[t.len() - n.len() - 4..t.len() - 4].into() }; }
    let p = if t.contains('@') { t.split_once(':').map_or(t, |p| p.1).trim() } else { t };
    if p == "~" { return p.into(); }
    p.split(['/', '\\']).rfind(|s| !s.is_empty()).unwrap_or(p).into()
}
impl Group {
    pub fn of(t: Tab) -> Group { Group { id: format!("group-{}", uuid()), active: t.id.clone(), tabs: vec![t], raw: Map::new() } }
    pub fn tab(&self) -> Option<&Tab> { self.tabs.iter().find(|t| t.id == self.active).or(self.tabs.first()) }
}
impl Node {
    fn read(v: &Value) -> Option<Node> {
        let mut raw = v.as_object()?.clone();
        if v["type"] == "split" {
            let kids: Vec<Node> = v["children"].as_array()?.iter().filter_map(Node::read).collect();
            let mut sizes: Vec<f64> = v["sizes"].as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
            if sizes.len() != kids.len() || sizes.iter().any(|s| *s <= 0.0) { sizes = vec![100.0 / kids.len().max(1) as f64; kids.len()]; }
            for k in ["children", "sizes"] { raw.remove(k); }
            return match kids.len() { 0 => None, 1 => kids.into_iter().next(), _ => Some(Node::Split(Split { id: text(&v["id"]), row: v["direction"] != "column", sizes, kids, raw })) };
        }
        let tabs: Vec<Tab> = v["terminals"].as_array()?.iter().filter_map(|t| Some(Tab { id: t["id"].as_str()?.into(), raw: t.as_object()?.clone() })).collect();
        raw.remove("terminals");
        let active = text(&v["activeTermId"]);
        let active = if tabs.iter().any(|t| t.id == active) { active } else { tabs.first()?.id.clone() };
        // A tab is named after its folder, unless the user has named it.
        let tabs = tabs.into_iter().map(|mut t| { if t.plain() && !t.is("pinLabel") { if let Some(n) = t.str("cwd").map(short) { t.set("label", json!(n)); } } t }).collect();
        Some(Node::Group(Group { id: text(&v["id"]), active, tabs, raw }))
    }
    fn raw(&self) -> &Map<String, Value> { match self { Node::Split(s) => &s.raw, Node::Group(g) => &g.raw } }
    pub fn raw_mut(&mut self) -> &mut Map<String, Value> { match self { Node::Split(s) => &mut s.raw, Node::Group(g) => &mut g.raw } }
    /// The least it takes across (`wide`) or down: 200 pixels a group, or what was asked for.
    fn least(&self, wide: bool, k: f64) -> f64 {
        let own = self.raw().get("size").and_then(|s| s[if wide { "width" } else { "height" }].as_f64()).unwrap_or(0.0) * k;
        match self { Node::Group(_) => own.max(200.0 * k), Node::Split(s) => { let l = s.kids.iter().map(|c| c.least(wide, k)); own.max(if s.row == wide { l.sum::<f64>() + 4.0 * k * (s.kids.len() as f64 - 1.0) } else { l.fold(0.0, f64::max) }) } }
    }
    /// The size it was given in pixels, in a split that is a `row`: across (`wide`) or down.
    pub fn given(&self, row: bool, wide: bool, k: f64) -> Option<f64> {
        let s = self.raw().get("size")?; if s["width"] == "min" && s["height"] == "min" && row != wide { return None; }
        let v = &s[if wide { "width" } else { "height" }]; if v.is_null() { return None; } Some(self.least(wide, k).max(v.as_f64().unwrap_or(0.0) * k))
    }
    /// It gives way again: the user has taken a border.
    pub fn free(&mut self) { self.raw_mut().remove("size"); if let Node::Split(s) = self { for k in &mut s.kids { k.free(); } } }
    pub fn write(&self) -> Value {
        match self {
            Node::Split(s) => { let mut o = Map::new(); o.insert("type".into(), json!("split")); o.insert("id".into(), json!(s.id)); o.insert("direction".into(), json!(if s.row { "row" } else { "column" })); o.insert("sizes".into(), json!(s.sizes));
                for (k, v) in &s.raw { o.entry(k.clone()).or_insert(v.clone()); } o.insert("children".into(), s.kids.iter().map(Node::write).collect()); Value::Object(o) }
            Node::Group(g) => { let mut o = Map::new(); o.insert("type".into(), json!("group")); o.insert("id".into(), json!(g.id)); o.insert("activeTermId".into(), json!(g.active));
                for (k, v) in &g.raw { o.entry(k.clone()).or_insert(v.clone()); } o.entry("history").or_insert(json!([])); o.insert("terminals".into(), g.tabs.iter().map(|t| Value::Object(t.raw.clone())).collect()); Value::Object(o) }
        }
    }
    pub fn groups<'a>(&'a self, out: &mut Vec<&'a Group>) { match self { Node::Split(s) => for k in &s.kids { k.groups(out); }, Node::Group(g) => out.push(g) } }
    pub fn group(&mut self, f: &dyn Fn(&Group) -> bool) -> Option<&mut Group> { match self { Node::Group(g) => if f(g) { Some(g) } else { None }, Node::Split(s) => s.kids.iter_mut().find_map(|k| k.group(f)) } }
    pub fn split(&mut self, id: &str) -> Option<&mut Split> { match self { Node::Group(_) => None, Node::Split(s) => if s.id == id { Some(s) } else { s.kids.iter_mut().find_map(|k| k.split(id)) } } }
    /// Put a new group beside another one. The new one is right of it, or under it; `first`: left of it, or over it.
    pub fn divide(self, at: &str, new: Group, row: bool, first: bool) -> Node {
        match self {
            Node::Group(g) if g.id == at => Node::Split(Split { id: format!("split-{}", uuid()), row, sizes: vec![50.0, 50.0], kids: if first { vec![Node::Group(new), Node::Group(g)] } else { vec![Node::Group(g), Node::Group(new)] }, raw: Map::new() }),
            Node::Split(mut s) => {
                let here = s.kids.iter().position(|k| matches!(k, Node::Group(g) if g.id == at));
                if let (Some(i), true) = (here, s.row == row) { let h = s.sizes[i] / 2.0; s.sizes[i] = h; s.sizes.insert(i + 1, h); s.kids.insert(i + !first as usize, Node::Group(new)); }
                else { s.kids = s.kids.into_iter().map(|k| k.divide(at, new.clone(), row, first)).collect(); }
                Node::Split(s)
            }
            n => n,
        }
    }
    /// Without empty groups; the space of what is gone goes to its neighbours.
    pub fn tidy(self) -> Option<Node> {
        match self {
            Node::Group(g) => (!g.tabs.is_empty()).then_some(Node::Group(g)),
            Node::Split(mut s) => {
                let (mut kids, mut sizes) = (vec![], vec![]);
                for (k, z) in s.kids.into_iter().zip(s.sizes) { if let Some(k) = k.tidy() { kids.push(k); sizes.push(z); } }
                if kids.len() < 2 { return kids.pop(); }
                let sum: f64 = sizes.iter().sum();
                (s.kids, s.sizes) = (kids, sizes.into_iter().map(|z| z * 100.0 / sum).collect());
                Some(Node::Split(s))
            }
        }
    }
}
impl Ws {
    pub fn new(label: String, folder: Option<&str>) -> Ws { let mut raw = Map::new(); raw.insert("label".into(), json!(label)); if let Some(f) = folder { raw.insert("folderId".into(), json!(f)); } Ws { id: uuid(), active: String::new(), layout: None, raw, max: None } }
    pub fn label(&self) -> &str { self.raw.get("label").and_then(Value::as_str).unwrap_or("Workspace") }
    pub fn folder(&self) -> Option<&str> { self.raw.get("folderId")?.as_str() }
    pub fn groups(&self) -> Vec<&Group> { let mut v = vec![]; if let Some(l) = &self.layout { l.groups(&mut v); } v }
    /// Its terminals and chats, of which it keeps at least one. A side chat in a thread's panel isn't one: it goes with its thread.
    pub fn rooms(&self) -> Vec<&Tab> { self.groups().into_iter().flat_map(|g| g.tabs.iter().filter(move |t| !t.web() && g.host(t).is_none())).collect() }
    pub fn tabs(&self) -> Vec<&Tab> { self.groups().into_iter().flat_map(|g| &g.tabs).collect() }
    pub fn tab(&self, id: &str) -> Option<&Tab> { self.tabs().into_iter().find(|t| t.id == id) }
    pub fn focused(&self) -> Option<&Group> { let g = self.groups(); g.iter().find(|g| g.tabs.iter().any(|t| t.id == self.active)).or(g.first()).copied() }
    pub fn group_mut(&mut self, f: &dyn Fn(&Group) -> bool) -> Option<&mut Group> { self.layout.as_mut()?.group(f) }
    pub fn holder(&mut self, tab: &str) -> Option<&mut Group> { self.group_mut(&|g| g.tabs.iter().any(|t| t.id == tab)) }
}
impl Model {
    pub fn read(v: &Value) -> Model {
        let mut m = Model { active: text(&v["activeWsId"]), folders: v["folders"].as_array().cloned().unwrap_or_default(), ..Default::default() };
        for w in v["workspaces"].as_array().into_iter().flatten() {
            let (Some(id), Some(raw)) = (w["id"].as_str(), w.as_object()) else { continue };
            let mut raw = raw.clone(); for k in ["layout", "id", "activeTermId"] { raw.remove(k); }
            let mut x = Ws { id: id.into(), active: text(&w["activeTermId"]), layout: Node::read(&w["layout"]), raw, max: None };
            if x.tab(&x.active).is_none() { x.active = x.focused().map_or(String::new(), |g| g.active.clone()); }
            m.ws.push(x);
        }
        for e in v["sideOrder"].as_array().into_iter().flatten() { let (f, id) = (e["t"] == "folder", text(&e["id"])); if if f { m.folder(&id).is_some() } else { m.ws.iter().any(|w| w.id == id && w.folder().is_none()) } { m.order.push((f, id)); } }
        let missing: Vec<_> = m.ws.iter().filter(|w| w.folder().is_none_or(|f| m.folder(f).is_none())).map(|w| (false, w.id.clone())).chain(m.folders.iter().map(|f| (true, text(&f["id"])))).filter(|e| !m.order.contains(e)).collect();
        m.order.extend(missing);
        if !m.ws.iter().any(|w| w.id == m.active) { m.active = m.ws.first().map_or(String::new(), |w| w.id.clone()); }
        m
    }
    /// Into the saved state; all else in it stays.
    pub fn write(&self, v: &mut Value) {
        if !v.is_object() { *v = json!({}); }
        v["activeWsId"] = json!(self.active);
        v["folders"] = json!(self.folders);
        v["sideOrder"] = self.order.iter().map(|(f, id)| json!({ "t": if *f { "folder" } else { "ws" }, "id": id })).collect();
        v["workspaces"] = self.ws.iter().map(|w| { let mut o = Map::new(); o.insert("id".into(), json!(w.id)); o.insert("label".into(), json!(w.label())); o.insert("activeTermId".into(), json!(w.active)); o.insert("layout".into(), w.layout.as_ref().map_or(Value::Null, Node::write)); for (k, x) in &w.raw { o.insert(k.clone(), x.clone()); } Value::Object(o) }).collect();
    }
    pub fn folder(&self, id: &str) -> Option<&Value> { self.folders.iter().find(|f| f["id"] == id) }
    pub fn now(&self) -> Option<&Ws> { self.ws.iter().find(|w| w.id == self.active) }
    pub fn now_mut(&mut self) -> Option<&mut Ws> { let a = self.active.clone(); self.ws.iter_mut().find(|w| w.id == a) }
    pub fn of_tab(&mut self, id: &str) -> Option<&mut Ws> { self.ws.iter_mut().find(|w| w.tab(id).is_some()) }
    /// What stands at the top level: what is pinned, and the rest.
    pub fn tops(&self) -> (Vec<(bool, String)>, Vec<(bool, String)>) { self.order.iter().cloned().partition(|(f, id)| if *f { self.folder(id).is_some_and(|f| f["pinned"] == true) } else { self.ws.iter().any(|w| w.id == *id && w.raw.get("pinned").is_some_and(|p| p == true)) }) }
    /// Workspaces in the order the sidebar shows them.
    pub fn shown(&self) -> Vec<&Ws> { let (a, b) = self.tops(); a.iter().chain(&b).flat_map(|(f, id)| self.ws.iter().filter(move |w| if *f { w.folder() == Some(id) } else { w.id == *id })).collect() }
    /// Move a folder or a workspace before (-1), into (0) or after (1) another. False: there is nothing to do.
    pub fn put(&mut self, folder: bool, id: &str, by_folder: bool, by: &str, at: i8) -> bool {
        if id == by { return false; }
        let home = if by_folder { None } else { match self.ws.iter().find(|w| w.id == by) { Some(w) => w.folder().filter(|f| self.folder(f).is_some()).map(str::to_owned), None => return false } };
        let into = if at == 0 && by_folder { Some(by.to_owned()) } else { home };
        if folder && into.is_some() { return false; }
        self.order.retain(|o| o.0 != folder || o.1 != id);
        if !folder {
            let Some(i) = self.ws.iter().position(|w| w.id == id) else { return false }; let mut w = self.ws.remove(i);
            match &into { Some(f) => { w.raw.insert("folderId".into(), json!(f)); } None => { w.raw.remove("folderId"); } }
            let j = if by_folder { self.ws.len() } else { self.ws.iter().position(|w| w.id == by).map_or(self.ws.len(), |i| i + (at >= 0) as usize) };
            self.ws.insert(j, w);
        }
        if into.is_none() { let j = self.order.iter().position(|o| o.0 == by_folder && o.1 == by).map_or(self.order.len(), |i| i + (at > 0) as usize); self.order.insert(j, (folder, id.into())); }
        true
    }
    pub fn next_name(&self) -> String { (1..).map(|n| format!("Workspace {n}")).find(|n| !self.ws.iter().any(|w| w.label() == n)).unwrap() }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> Value { json!({ "theme": "nord", "activeWsId": "a", "folders": [{ "id": "f", "label": "F", "color": "#fff" }], "sideOrder": [{ "t": "ws", "id": "a" }, { "t": "folder", "id": "f" }], "workspaces": [
        { "id": "a", "label": "A", "activeTermId": "2", "layout": { "type": "split", "id": "s", "direction": "row", "sizes": [60.0, 40.0], "children": [
            { "type": "group", "id": "g", "activeTermId": "1", "history": ["1"], "terminals": [{ "id": "1", "label": "one", "cwd": "/x/one", "locked": true }] },
            { "type": "group", "id": "h", "activeTermId": "2", "history": [], "terminals": [{ "id": "2", "label": "web", "type": "browser", "url": "https://a.b" }] }] }, "color": "#123" },
        { "id": "b", "label": "B", "activeTermId": "3", "layout": { "type": "group", "id": "i", "activeTermId": "3", "history": [], "terminals": [{ "id": "3", "label": "chat", "chat": { "x": [1, 2] } }] }, "folderId": "f" }] }) }
    #[test] fn nothing_is_lost() { let s = state(); let mut o = s.clone(); Model::read(&s).write(&mut o); assert_eq!(s, o); }
    #[test] fn moves() {
        let mut m = Model::read(&state()); let ids = |m: &Model| m.shown().iter().map(|w| w.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&m), ["a", "b"]);
        assert!(m.put(false, "a", true, "f", 0)); assert_eq!((ids(&m), m.order.len()), (vec!["b".into(), "a".into()], 1));
        assert!(m.put(false, "a", false, "b", -1)); assert_eq!(ids(&m), ["a", "b"]);
        assert!(m.put(false, "b", true, "f", -1)); assert_eq!(m.order, [(false, "b".into()), (true, "f".into())]);
        assert!(m.put(true, "f", false, "b", -1)); assert_eq!(m.order[0].1, "f"); assert!(!m.put(true, "f", false, "a", 1) && !m.put(true, "f", true, "f", 1));
        m.ws.iter_mut().find(|w| w.id == "b").unwrap().raw.insert("pinned".into(), json!(true)); assert_eq!(ids(&m), ["b", "a"]);
        let mut v = state(); m.write(&mut v); let n = Model::read(&v); assert_eq!((ids(&n), n.order), (ids(&m), m.order));
    }
    #[test] fn splits() {
        let s = state(); let mut m = Model::read(&s); let w = m.now_mut().unwrap();
        w.layout = w.layout.take().map(|l| l.divide("g", Group::of(Tab::new(None, None)), true, false)); assert_eq!(w.groups().len(), 3);
        let Some(Node::Split(x)) = &w.layout else { panic!() }; assert_eq!(x.sizes, [30.0, 30.0, 40.0]);
        w.layout = w.layout.take().map(|l| l.divide("h", Group::of(Tab::new(None, None)), false, false)); assert_eq!(w.groups().len(), 4);
        for id in ["g", "h"] { w.group_mut(&|g| g.id == id).unwrap().tabs.clear(); }
        w.layout = w.layout.take().and_then(Node::tidy); assert_eq!(w.groups().len(), 2);
        let Some(Node::Split(x)) = &w.layout else { panic!() }; assert!((x.sizes.iter().sum::<f64>() - 100.0).abs() < 1e-9);
    }
    #[test] fn names() { assert_eq!(short("me@host: ~/src/app"), "app"); assert_eq!(short("me@host:~"), "~"); assert_eq!(short("/home/me"), "me");
        assert_eq!(short(r"C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe"), "PowerShell"); assert_eq!(short(r"Administrator: C:\Windows\system32\cmd.exe"), "Command Prompt"); assert_eq!(short(r"C:\Windows\system32\cmd.exe - npm run dev"), "npm run dev"); assert_eq!(short(r"C:\Program Files\Git\usr\bin\Bash.exe"), "Bash"); }
}
