//! What agents may do with the window: list, open, arrange, read and type into its panes. What they do inside a web
//! page goes to `hands`; here is only where the page is, and that it is there.
use crate::app::App;
use crate::hands;
use crate::model::{Group, Node, Split, Tab, Ws};
use crate::panel::Kind;
use crate::{tell, term, web, Ev};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use tv_core::util::Res;
use tv_core::{control, terms};

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn no<T>(t: &str) -> Res<T> { Err(t.into()) }
const PAGE: [&str; 7] = ["act", "actAbort", "read", "evaluate", "run", "screenshot", "navigate"];
fn can() -> Value {
    let mut o = Map::new(); for k in ["launchAsTab", "launchIntoWorkspace", "launchBesidePane", "paneSizing", "panePlacement", "compactPanes", "browserRead", "browserLaunch", "browserNavigate", "browserAct", "browserBatch", "browserNativeInput", "browserScreenshot", "browserEvaluate", "browserRun", "browserCloseTab", "browserUpload", "secretRequest"] { o.insert(k.into(), json!(true)); }
    // (That one needs a port of the browser's own, which this window doesn't open.)
    o.insert("browserHarness".into(), json!(false)); Value::Object(o)
}
/// A size agents ask for: pixels, "min", or "auto" for none.
fn sized(v: &Value, was: Option<&Value>) -> Res<Option<Value>> {
    let Some(o) = v.as_object() else { return no("size must contain width and/or height") }; let mut r = was.and_then(Value::as_object).cloned().unwrap_or_default();
    for (k, n) in o { if !["width", "height"].contains(&&**k) || n != "min" && n != "auto" && !n.as_f64().is_some_and(|n| n.is_finite() && n > 0.0) { return no("Use positive pixel sizes, min, or auto"); } if n == "auto" { r.remove(k); } else { r.insert(k.clone(), n.clone()); } }
    Ok((!r.is_empty()).then_some(Value::Object(r)))
}
fn split(row: bool, sizes: Vec<f64>, kids: Vec<Node>) -> Node { Node::Split(Split { id: format!("split-{}", crate::model::uuid()), row, sizes, kids, raw: Map::new() }) }
fn halves(v: &Value) -> Vec<f64> { v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).filter(|a| a.len() == 2).unwrap_or(vec![50.0, 50.0]) }
/// Put something in the place of a group.
fn instead(n: Node, gid: &str, f: &mut dyn FnMut(Node) -> Node) -> Node { match n { Node::Group(ref g) if g.id == gid => f(n), Node::Split(mut s) => { s.kids = s.kids.into_iter().map(|k| instead(k, gid, f)).collect(); Node::Split(s) } n => n } }
/// All a terminal kept, its last lines.
fn said(v: &term::Tv, lines: usize) -> String {
    let s = v.screen.lock(); let g = s.term.grid(); let (a, b) = (s.term.topmost_line().0, s.term.bottommost_line().0); let from = a.max(b + 1 - lines as i32);
    (from..=b).map(|l| { let mut t = String::new(); for c in 0..g.columns() { let x = &g[Line(l)][Column(c)]; if !x.flags.contains(Flags::WIDE_CHAR_SPACER) { t.push(x.c); if let Some(z) = x.zerowidth() { t.extend(z); } } } t.truncate(t.trim_end().len()); t }).collect::<Vec<_>>().join("\n")
}

impl App {
    /// An agent asks for something. It gets its answer through `control::result`.
    pub fn agent_asked(&mut self, v: Value) {
        let id = v["id"].clone(); let r = self.remote(&v); if let Some(r) = r { control::result(&match r { Ok(r) => json!({ "id": id, "result": r }), Err(e) => json!({ "id": id, "error": e }) }); }
    }
    /// The pages beside a chat, as agents know them.
    pub fn pages_beside(&self, host: &str) -> Vec<(String, bool)> { self.beside.get(host).map_or(vec![], |b| b.pages.iter().enumerate().filter_map(|(i, p)| match &p.kind { Kind::Web(t) => Some((t.clone(), i == b.at)), _ => None }).collect()) }
    fn web_tabs(&self, host: &str) -> Vec<Value> {
        self.pages_beside(host).into_iter().map(|(t, on)| { let url = self.web.page(&t).map(|p| p.url.clone()).or_else(|| Some(self.tab(&t)?.str("url")?.to_owned())).unwrap_or_default(); let title = self.tab(&t).map_or(String::new(), |t| t.label().into()); let n = hands::tab_id(&t, &url); json!({ "tabId": n, "title": if title.is_empty() { url.clone() } else { title }, "url": url, "active": on, "webContentsId": hands::number(&t) }) }).collect()
    }
    fn describe(&self, w: &Ws) -> Value {
        let panes: Vec<Value> = w.groups().into_iter().flat_map(|g| g.tabs.iter().map(move |t| (g, t))).map(|(g, t)| {
            let r = self.panes.iter().find(|p| !p.sub && p.group == g.id).map(|p| p.rect); let k = self.scale as f64; let n = |v: i32| json!(v as f64 / k); let kind = if t.web() { "browser" } else { t.str("type").unwrap_or("terminal") };
            let mut o = json!({ "id": t.id, "name": t.label(), "cwd": t.str("cwd"), "dead": self.ended.contains(&t.id), "type": kind }); if t.web() { o["url"] = json!(self.web.page(&t.id).map(|p| &*p.url).or(t.str("url"))); }
            let tabs = self.web_tabs(&t.id); if let Some(a) = tabs.iter().find(|t| t["active"] == true).or(tabs.first()) { o["panelBrowser"] = json!({ "url": a["url"], "tabId": a["tabId"], "tabs": tabs }); }
            o["agentManaged"] = json!(t.is("agentManaged")); o["groupId"] = json!(g.id); if let Some(s) = g.raw.get("size") { o["size"] = s.clone(); } o["bounds"] = r.map_or(Value::Null, |r| json!({ "x": n(r.x), "y": n(r.y), "width": n(r.w), "height": n(r.h) })); o
        }).collect();
        json!({ "id": w.id, "name": w.label(), "layout": w.layout.as_ref().map_or(Value::Null, Node::write), "panes": panes })
    }
    fn describe_ws(&self, id: &str) -> Value { self.model.ws.iter().find(|w| w.id == id).map_or(Value::Null, |w| self.describe(w)) }
    /// None: it is answered later.
    fn remote(&mut self, v: &Value) -> Option<Res<Value>> {
        let (what, p) = (st(v, "method"), &v["params"]);
        Some(match what {
            "list" if p["capsOnly"] == true => Ok(json!({ "capabilities": can() })),
            "list" => Ok(json!({ "capabilities": can(), "minimumPaneSize": { "width": 200, "height": 200 }, "activeWorkspaceId": self.model.active, "activePaneId": self.owner(), "workspaces": self.model.ws.iter().map(|w| self.describe(w)).collect::<Vec<_>>() })),
            "launch" => match self.launch(v["id"].clone(), p) { Ok(()) => return None, Err(e) => Err(e) },
            "arrange" => self.arrange(p),
            _ => {
                let id = match &p["paneId"] { Value::String(s) if !s.is_empty() => s.clone(), _ => match self.owner().filter(|t| self.is_chat(t)) { Some(t) => t, None => return Some(no("Unknown paneId")) } };
                let Some(ws) = self.model.of_tab(&id).map(|w| w.id.clone()) else { return Some(no("Unknown paneId")) }; let t = self.tab(&id).unwrap().clone(); let (web, chat) = (t.web(), self.is_chat(&id));
                match what {
                    "resize" | "place" => self.place(what == "resize", &ws, &id, p),
                    "focus" => { self.go(&ws); self.focus(&id); self.all = true; Ok(json!({ "paneId": id })) }
                    "browserTarget" => no("This window has no port for browser-harness. Use the browser tools of the app instead."),
                    "closeTab" => self.close_beside(&id, web || !chat, p),
                    // A chat's words are not a terminal's: reading one means the page beside it.
                    _ if PAGE.contains(&what) && (web || chat) => { let mut p = p.clone(); p["paneId"] = json!(id); if chat && what == "read" && !self.pages_beside(&id).is_empty() { p["browser"] = json!(true); } self.lend(&ws, &id, web, st(&p, "tabId")); hands::ask(self.pane_now(&ws, &id, web), json!({ "id": v["id"], "method": what, "params": p })); return None; }
                    "read" => { let n = match &p["lines"] { Value::Null => 100, n => n.as_i64().unwrap_or(0) }; if !(1..=2000).contains(&n) { return Some(no("lines must be 1\u{2013}2000")); } Ok(json!({ "paneId": id, "dead": self.ended.contains(&t.id), "text": term::get(&id).map_or(String::new(), |v| said(&v, n as usize)) })) }
                    "send" if t.is("locked") || self.ended.contains(&t.id) => no("Pane is locked or exited"), "send" if web => no("Expected a terminal pane"),
                    "send" => { let (Some(x), true) = (p["text"].as_str(), p["enter"].is_null() || p["enter"].is_boolean()) else { return Some(no("text must be a string; enter must be boolean")) }; let x = format!("{x}{}", if p["enter"] == true { "\r" } else { "" }); std::thread::spawn({ let id = id.clone(); move || terms::write(&id, x.as_bytes()) }); Ok(json!({ "paneId": id, "sent": true })) }
                    _ => no("No browser page is open here. Use navigate with a url on a chat pane, or a browser pane."),
                }
            }
        })
    }

    // ── Pages lent to agents ──
    /// Is the user in this chat, or in what stands beside it?
    fn host_seen(&self, id: &str) -> bool { self.owner().as_deref() == Some(id) }
    /// The page an agent means is there and drawn, on the screen or not.
    fn lend(&mut self, ws: &str, id: &str, web: bool, tab: &str) {
        let key = if web { id.to_owned() } else { let l = self.pages_beside(id); let Some(k) = l.iter().find(|x| !tab.is_empty() && hands::tab_id(&x.0, "") == tab).or_else(|| if tab.is_empty() { l.iter().find(|x| x.1).or(l.first()) } else { None }) else { return }; k.0.clone() }; let _ = ws; self.hold_page(&key);
    }
    pub fn hold_page(&mut self, key: &str) {
        let url = self.web.page(key).map(|p| p.url.clone()).or_else(|| Some(self.tab(key)?.str("url")?.to_owned())).unwrap_or_default(); if web::is_blank(&url) { return; }
        let full = self.full_rect(); let r = self.page_rect(key).filter(|r| r.w > 1).unwrap_or(crate::paint::Rect { w: if self.extras.contains_key(key) { full.w / 2 } else { full.w }, h: full.h - self.z(80.0), ..full }); self.web_engine(); self.web.hold(key, &url, r.w, r.h, self.scale);
    }
    /// How things are in a pane with pages, for the script that acts on them.
    pub fn pane_now(&self, ws: &str, id: &str, web: bool) -> Value {
        let l = if web { vec![(id.to_owned(), true)] } else { self.pages_beside(id) };
        let pages: Vec<Value> = l.into_iter().map(|(t, on)| {
            let p = self.web.page(&t); let url = p.map(|p| p.url.clone()).or_else(|| Some(self.tab(&t)?.str("url")?.to_owned())).unwrap_or_default(); let n = hands::tab_id(&t, &url); let (w, h, live) = self.web.extent(&t); let o = self.over.get(&t);
            json!({ "key": t, "tabId": n, "wc": hands::number(&t), "url": if web::is_blank(&url) { String::new() } else { url }, "title": p.map_or("", |p| &p.title), "back": p.is_some_and(|p| p.back), "forward": p.is_some_and(|p| p.forward), "w": w, "h": h, "up": live && p.is_some_and(|p| !p.loading || p.pic.is_some()), "hidden": if web { self.page_rect(&t).is_none() } else { !on }, "takeover": o.is_some_and(|o| o.takeover), "left": o.is_some_and(|o| o.left) })
        }).collect();
        json!({ "id": id, "type": if web { "browser" } else { "chat" }, "wsId": ws, "seen": self.host_seen(id), "pages": pages })
    }
    /// What the script wants done with a page.
    pub fn hands(&mut self, key: &str, what: &str, v: Value) {
        match what {
            "cdp" => { self.page_over(key); if !self.web.extent(key).2 || self.web.page(key).is_some_and(|p| matches!(p.failed, Some(crate::web::Fault::Crash | crate::web::Fault::Engine(_) | crate::web::Fault::Absent))) { if let Some(n) = hands::number(key) { hands::unanswered(Some(n)); } } else { self.web.say(key, "cdp", v); } }
            "zoom" => self.web.zoom_to(key, v["level"].as_f64().unwrap_or(0.0)),
            "back" | "forward" | "reload" | "stop" => { if what == "reload" { if let Some(u) = self.web.page(key).filter(|p| p.failed.is_some()).map(|p| p.url.clone()) { self.web.go(key, &u); self.hold_page(key); return; } } self.web.say(key, what, json!({})); self.all = true; }
            "go" => { let u = st(&v, "url").to_owned(); if self.web.page(key).is_none() { if let Some(t) = self.tab_mut(key) { t.set("url", json!(u)); } } else { self.web.go(key, &u); } self.set_url(key, &u); self.hold_page(key); self.layout(); }
            "new" => {
                let h = st(&v, "pane").to_owned(); if self.tab(&h).is_none() { return hands::gone(key); } let inner = self.inner.clone(); let had = self.beside.get(&h).map(|b| b.at); let n = self.pages_beside(&h).len();
                self.web_page(&h, st(&v, "url"), Some(key), !self.host_seen(&h) && n > 0); let _ = had; self.inner = inner.filter(|i| i.0 == h && self.beside.get(&h).is_some_and(|b| b.terms.contains(&i.1))); self.hold_page(key); self.layout(); self.all = true;
            }
            "front" => if let Some(h) = self.host_of(key) { let typed = self.inner.as_ref().is_some_and(|i| i.0 == h && self.beside[&h].terms.contains(&i.1)); let had = self.inner.clone(); if self.pages_beside(&h).iter().any(|p| p.0 == key && !p.1) { self.focus_inside(key); self.inner = had.filter(|_| typed); self.layout(); self.all = true; } }
            _ => self.cursor_does(key, what, v),
        }
    }
    fn close_beside(&mut self, id: &str, other: bool, p: &Value) -> Res<Value> {
        if other { return no("closeTab needs a chat pane (its right-panel tabs close there)"); }
        if !p["tabId"].is_null() && !p["tabId"].as_str().is_some_and(|t| !t.trim().is_empty() && t.len() <= 64) { return no("closeTab tabId must be a tab id string from list panelBrowser.tabs (e.g. \"wt1\")"); }
        if !p["all"].is_null() && !p["all"].is_boolean() { return no("closeTab all must be boolean (true removes every tab in the right panel)"); }
        let l = self.pages_beside(id); let held = |a: &App, k: &str| a.over.get(k).is_some_and(|o| o.takeover); let name = |k: &str| hands::tab_id(k, ""); let want = st(p, "tabId").to_owned(); let one = if want.is_empty() { l.iter().find(|x| x.1).or(l.first()) } else { l.iter().find(|x| name(&x.0) == want) }.map(|x| x.0.clone());
        if if p["all"] == true { l.iter().any(|x| held(self, &x.0)) } else { one.as_ref().is_some_and(|k| held(self, k)) } { return no("User has taken control of this browser. Nothing was done. Ask them to press \"Hand back\" in the browser area before retrying."); }
        let mut closed = vec![]; let inner = self.inner.clone();
        if p["all"] == true { while let Some(b) = self.beside.get(id).filter(|b| !b.pages.is_empty()) { closed.push(match &b.pages[0].kind { Kind::Web(t) => name(t), Kind::Side(t) => t.clone(), _ => b.pages[0].key.clone() }); self.shut_page(id, 0); } }
        else if let Some(k) = one { closed.push(name(&k)); self.shut_inside(&k); }
        else if !want.is_empty() { let i = self.beside.get(id).and_then(|b| b.pages.iter().position(|x| matches!(&x.kind, Kind::Side(t) if *t == want))); match i { Some(i) => { closed.push(want); self.shut_page(id, i); } None => return Err(format!("No right-panel tab \"{want}\" on this chat pane (see list panelBrowser.tabs)")) } }
        else { return no("Chat pane has no open right-panel browser tab to close (see list panelBrowser.tabs)"); }
        if inner.as_ref().is_none_or(|i| i.0 != id) { self.inner = inner; } self.all = true;
        Ok(json!({ "paneId": id, "type": "chat", "via": "chat-panel", "closed": closed, "remainingTabs": self.web_tabs(id) }))
    }

    // ── Panes ──
    /// A page's agent and a terminal's: what the card beside the cursor shows.
    pub fn agent_of(&self, id: &str) -> String { if self.is_chat(id) { return self.pick_of(id).harness; } self.running.get(id).map_or(String::new(), |r| r.to_string()) }
    fn launch(&mut self, ask: Value, p: &Value) -> Res<()> {
        let current = self.model.active.clone(); let (wid, by) = (p.get("workspaceId").map(|w| if w == "current" { current } else { st(p, "workspaceId").into() }), p.get("anchorPaneId").map(|_| st(p, "anchorPaneId").to_owned()));
        let home = match &by { Some(b) => Some(self.model.of_tab(b).map(|w| w.id.clone()).ok_or("Unknown anchorPaneId")?), None => None }; let old = wid.is_some() || by.is_some(); let to = wid.or(home.clone());
        if old && !self.model.ws.iter().any(|w| Some(&w.id) == to.as_ref()) { return no("Unknown workspaceId; list workspaces before retrying"); } if home.is_some() && home != to { return no("anchorPaneId does not belong to the target workspace"); }
        let q = &p["placement"]; let as_tab = q["mode"] == "tab"; if as_tab && (!old || !p["layout"]["split"].is_null()) { return no("Tab placement requires an existing workspace, one leaf and no split sizing options"); }
        fn build(n: &Value, out: &mut Vec<(Tab, Value)>) -> Node {
            if let Some(s) = n["split"].as_str().filter(|s| !s.is_empty()) { return split(s == "row", halves(&n["sizes"]), n["children"].as_array().into_iter().flatten().map(|c| build(c, out)).collect()); }
            let mut t = Tab::new(n["cwd"].as_str().map(str::to_owned), Some(st(n, "name").into())); if n["type"] == "browser" || n.get("url").is_some() { t.set("type", json!("browser")); t.set("url", json!(url::Url::parse(st(n, "url")).map_or(st(n, "url").to_owned(), |u| u.to_string()))); }
            t.set("pinLabel", json!(true)); t.set("agentManaged", json!(true)); if n["returnToShell"] == false { t.set("keepOnExit", json!(true)); } out.push((t.clone(), n.clone())); Node::Group(Group::of(t))
        }
        let mut new = vec![]; let mut add = build(&p["layout"], &mut new); let gid = match (&by, &to) { (Some(b), _) => self.model.of_tab(b).and_then(|w| w.holder(b)).map(|g| g.id.clone()), (None, Some(w)) if as_tab => self.model.ws.iter().find(|x| x.id == *w).and_then(|w| w.focused()).map(|g| g.id.clone()), _ => None };
        if as_tab && gid.is_none() { return no("No target tab group; specify anchorPaneId"); }
        // A page that a program in a terminal opened: like one that the user opens.
        if as_tab && q["own"] == true { let u = st(&p["layout"], "url").to_owned(); if let Some(w) = &to { let w = w.clone(); self.go(&w); } self.new_web(gid.as_deref(), &u, None); self.all = true; std::thread::spawn(move || control::result(&json!({ "id": ask, "result": { "ok": true } }))); return Ok(()); }
        // Their screens are there before the window lays them out, so that no shell of its own starts in them.
        for (t, _) in new.iter().filter(|x| !x.0.web()) { term::open(&t.id, term::Size { cols: 80, rows: 24 }, &self.look); }
        let row = q["split"] != "column"; if old && !as_tab && q["compact"].as_bool().unwrap_or(q["sizes"].is_null()) { add.raw_mut().insert("size".into(), json!({ if row { "width" } else { "height" }: "min" })); }
        let first = new[0].0.id.clone(); let sizes = halves(&q["sizes"]); let before = q["before"] == true; let mut add = Some(add); let mut dock = |n: Node| { let a = add.take().unwrap(); split(row, sizes.clone(), if before { vec![a, n] } else { vec![n, a] }) };
        let id = if let Some(id) = to {
            let w = self.model.ws.iter_mut().find(|w| w.id == id).unwrap(); if as_tab { let g = w.group_mut(&|g| Some(&g.id) == gid.as_ref()).unwrap(); g.tabs.extend(new.iter().map(|x| x.0.clone())); }
            else { w.layout = Some(match (w.layout.take(), &gid) { (Some(l), Some(g)) => instead(l, g, &mut dock), (Some(l), None) => dock(l), (None, _) => add.take().unwrap() }); } if w.active.is_empty() { w.active = first; } w.max = None; id
        } else { let mut w = Ws::new(st(p, "name").into(), None); w.active = first; w.layout = add.take(); let id = w.id.clone(); self.model.order.push((false, id.clone())); self.model.ws.push(w); id };
        self.model.active = id.clone(); self.changed(); for (t, _) in new.iter().filter(|x| x.0.web()) { self.hold_page(&t.id); }
        // A tab in the background has no place yet: the open one beside it has the same.
        let like = gid.as_ref().and_then(|g| self.panes.iter().find(|p| p.group == *g)).map(|p| p.area).filter(|_| as_tab);
        let jobs: Vec<(Tab, Option<terms::Spec>)> = new.into_iter().map(|(t, n)| { if t.web() { return (t, None); } let v = term::get(&t.id); if let (Some(v), Some(a)) = (&v, like) { let s = self.grid(a, self.ty_of(&t.id)); v.screen.lock().resize(s); } let s = v.map_or((80, 24), |v| { let s = v.screen.lock().size; (s.cols, s.rows) });
            let mut l = n["argv"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)); let exe = l.next(); let s = terms::Spec { id: t.id.clone(), cols: Some(s.0 as u16), rows: Some(s.1 as u16), cwd: t.str("cwd").map(str::to_owned), executable: exe, argv: Some(l.collect()), return_to_shell: Some(json!(n["returnToShell"] != false)), secret_grant: n["secretGrant"].as_str().map(str::to_owned), ..Default::default() }; (t, Some(s)) }).collect();
        let now = self.describe_ws(&id); std::thread::spawn(move || {
            let l: Vec<Value> = jobs.into_iter().map(|(t, s)| match s { None => json!({ "id": t.id, "name": t.label(), "type": "browser", "url": t.str("url"), "started": true }), Some(s) => { let ok = terms::create(s); if !ok { term::data(&t.id, "\r\n[Could not launch agent. Check executable and cwd.]\r\n".into(), crate::news); tell(Ev::Dead(t.id.clone())); } json!({ "id": t.id, "name": t.label(), "started": ok }) } }).collect();
            control::result(&json!({ "id": ask, "result": { "workspace": now, "launches": l } }));
        }); Ok(())
    }
    fn arrange(&mut self, p: &Value) -> Res<Value> {
        let id = st(p, "workspaceId").to_owned(); let Some(w) = self.model.ws.iter().find(|w| w.id == id) else { return no("Unknown workspaceId") }; let mut all: HashMap<String, Tab> = w.tabs().into_iter().map(|t| (t.id.clone(), t.clone())).collect();
        fn build(n: &Value, depth: u32, all: &mut HashMap<String, Tab>) -> Res<Node> {
            if !n.is_object() || depth > 8 { return no("Invalid layout"); }
            let mut r = if !matches!(n["split"], Value::Null | Value::Bool(false)) && n["split"] != "" {
                let Some(c) = n["children"].as_array().filter(|c| c.len() == 2 && (n["split"] == "row" || n["split"] == "column")) else { return no("Invalid split") };
                if !n["sizes"].is_null() && { let s = halves(&n["sizes"]); n["sizes"].as_array().is_none_or(|a| a.len() != 2) || s.iter().any(|n| *n <= 0.0) || (s[0] + s[1] - 100.0).abs() > 0.01 } { return no("Invalid sizes"); }
                split(n["split"] == "row", halves(&n["sizes"]), c.iter().map(|c| build(c, depth + 1, all)).collect::<Res<_>>()?)
            } else { let Some(t) = all.remove(st(n, "paneId")) else { return no("Unknown or repeated paneId") }; Node::Group(Group::of(t)) };
            if !matches!(n["size"], Value::Null | Value::Bool(false)) { if let Some(s) = sized(&n["size"], None)? { r.raw_mut().insert("size".into(), s); } } Ok(r)
        }
        let l = build(&p["layout"], 0, &mut all)?; if !all.is_empty() { return no("Include every workspace pane exactly once"); }
        let w = self.model.ws.iter_mut().find(|w| w.id == id).unwrap(); (w.layout, w.max) = (Some(l), None); self.model.active = id.clone(); self.changed(); Ok(self.describe_ws(&id))
    }
    fn place(&mut self, resize: bool, ws: &str, id: &str, p: &Value) -> Res<Value> {
        let mut want = json!({}); for k in ["width", "height"] { if !p[k].is_null() { want[k] = p[k].clone(); } }
        if resize {
            if want.as_object().unwrap().is_empty() { return no("resize needs width and/or height"); } let g = self.model.of_tab(id).and_then(|w| w.holder(id)).unwrap(); match sized(&want, g.raw.get("size"))? { Some(s) => { g.raw.insert("size".into(), s); } None => { g.raw.remove("size"); } }
        } else {
            let side = st(p, "side"); if !["left", "right", "top", "bottom"].contains(&side) { return no("side must be left, right, top, or bottom"); } if !p["compact"].is_null() && !p["compact"].is_boolean() { return no("compact must be boolean"); }
            let by = st(p, "anchorPaneId").to_owned(); if by == id || !self.model.of_tab(&by).is_some_and(|w| w.id == ws) { return no("Use a different anchorPaneId in the same workspace"); } let row = side == "left" || side == "right"; let min = json!({ if row { "width" } else { "height" }: "min" }); let size = sized(&want, Some(&min).filter(|_| p["compact"] != false))?;
            let w = self.model.of_tab(id).unwrap(); let g = w.holder(id).unwrap(); let i = g.tabs.iter().position(|t| t.id == id).unwrap(); let t = g.tabs.remove(i); if g.active == id { g.active = g.tabs.first().map_or(String::new(), |t| t.id.clone()); }
            w.layout = w.layout.take().and_then(Node::tidy); let gid = w.holder(&by).unwrap().id.clone(); let mut n = Node::Group(Group::of(t)); if let Some(s) = size { n.raw_mut().insert("size".into(), s); } let mut n = Some(n); let first = side == "left" || side == "top";
            w.layout = w.layout.take().map(|l| instead(l, &gid, &mut |g| { let n = n.take().unwrap(); split(row, vec![50.0, 50.0], if first { vec![n, g] } else { vec![g, n] }) }));
        }
        if let Some(w) = self.model.of_tab(id) { w.max = None; } self.model.active = ws.into(); self.changed(); Ok(self.describe_ws(ws))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn sizes() {
        assert_eq!(sized(&json!({ "width": 300 }), None).unwrap(), Some(json!({ "width": 300 }))); assert_eq!(sized(&json!({ "width": "auto" }), Some(&json!({ "width": 3 }))).unwrap(), None); assert!(sized(&json!({ "width": -1 }), None).is_err() && sized(&json!({ "depth": 1 }), None).is_err() && sized(&json!(3), None).is_err());
        let mut g = Node::Group(Group::of(Tab::new(None, None))); assert_eq!(g.given(true, true, 1.0), None); g.raw_mut().insert("size".into(), json!({ "width": "min" })); assert_eq!((g.given(true, true, 1.5), g.given(true, false, 1.0)), (Some(300.0), None)); g.raw_mut().insert("size".into(), json!({ "width": 420 })); assert_eq!(g.given(false, true, 1.0), Some(420.0)); g.free(); assert_eq!(g.given(true, true, 1.0), None);
    }
}
