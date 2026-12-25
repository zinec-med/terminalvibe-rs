//! The window's own things on a phone: its workspaces and tabs, their menus, the questions it asks, its settings, snippets,
//! history and web pages. The phone draws them; what they do, they do here, by the same code as a click does.
use crate::app::{Act, App, Hit, On, KEEPS};
use crate::ask::{Dialog, Kind};
use crate::menu::Item;
use crate::model::{Node, Tab};
use crate::phone::Then;
use crate::{glass, keys, palette, settings, web};
use serde_json::{json, Value};
use tv_core::util::Res;

/// What there is, for a phone that asks before it offers it.
const CAN: &[&str] = &["look", "hand", "chosen", "clip", "state", "answer", "tree", "go", "menu", "pick", "commands", "run", "bind", "settings", "set", "themes", "import", "snippets", "snippet", "history", "page", "new", "profile", "secrets", "secret", "providers", "provider", "login", "move", "picker", "star", "models", "quota", "undo"];
fn plain(t: &str) -> String { t.replace(['\u{1}', '\u{2}'], "") }
/// An item as the phone shows it. Its own menu comes with it.
fn item(i: &Item) -> Value { json!({ "label": i.label, "icon": tv_ui::icons::name_of(i.icon), "keys": i.keys, "bad": i.danger, "sep": i.sep, "on": i.on || i.picked, "off": i.off || i.on && i.sub.is_empty(), "check": i.check, "logo": i.logo.as_ref().map(|l| &l.0), "sub": i.sub.iter().map(item).collect::<Vec<_>>() }) }
fn asked(d: &Dialog) -> Value {
    json!({ "title": d.title.as_ref().map(|t| plain(t)), "label": plain(&d.label), "text": d.field.as_ref().map(|f| &f.text), "ok": if d.ok.is_empty() { "OK" } else { d.ok }, "danger": d.danger, "hold": d.hold, "hint": d.hint, "need": d.need, "color": d.color, "tail": plain(&d.tail),
        "icon": d.icon.as_ref().map(|i| json!({ "picture": i.0 == Kind::Picture, "value": i.1 })), "procs": d.procs.iter().map(|p| json!({ "name": p.name, "bin": p.bin, "meta": p.meta, "tip": p.tip })).collect::<Vec<_>>(), "again": d.again.as_ref().map(|a| a.1) })
}
impl App {
    /// What waits for an answer after something was done: a question, a menu, a file, or what was copied.
    fn state(&self) -> Value {
        let (wish, copied) = glass::asks(); let secrets = self.secrets.len();
        json!({ "dialog": self.dialog.as_ref().map(asked), "menu": self.far_menu.as_ref().map(|m| m.items.iter().map(item).collect::<Vec<_>>()), "wish": wish, "copied": copied, "secrets": secrets, "sheet": self.sheet.is_some(), "workspace": self.model.active, "tab": self.current() })
    }
    fn tab_told(&self, w: &crate::model::Ws, t: &Tab) -> Value {
        let kind = if t.web() { "web" } else if self.is_chat(&t.id) { "chat" } else { "term" }; let mut v = json!({ "id": t.id, "label": t.label(), "kind": kind, "color": t.str("color"), "locked": t.is("locked"), "floats": t.floats(), "lane": t.lane(), "cwd": t.str("cwd"), "shell": t.str("shell"), "on": w.active == t.id });
        if kind == "web" { let p = self.web.page(&t.id); v["url"] = json!(p.map(|p| &*p.url).or(t.str("url")).unwrap_or("")); if let Some(p) = p { v["title"] = json!(p.title); v["loading"] = json!(p.loading); v["back"] = json!(p.back); v["forward"] = json!(p.forward); v["zoom"] = json!(p.zoom); v["sound"] = json!(p.sound); v["mute"] = json!(p.mute); v["failed"] = json!(p.failed.is_some()); v["found"] = json!(p.found); } v["ask"] = self.pilot_told(&t.id); }
        if kind == "chat" { let id = t.id.clone(); v["thread"] = json!(self.thread_key(&id)); v["label"] = json!(self.thread_title(&id)); } v
    }
    fn tree(&self) -> Value {
        fn shape(n: &Node) -> Value { match n { Node::Group(g) => json!({ "group": g.id }), Node::Split(s) => json!({ "row": s.row, "sizes": s.sizes, "kids": s.kids.iter().map(shape).collect::<Vec<_>>() }) } }
        let ws = |w: &crate::model::Ws| {
            let raw = |k: &str| w.raw.get(k).cloned().unwrap_or(Value::Null); let groups: Vec<Value> = w.groups().into_iter().map(|g| json!({ "id": g.id, "active": g.active, "tabs": g.tabs.iter().filter(|t| g.host(t).is_none()).map(|t| self.tab_told(w, t)).collect::<Vec<_>>(), "lanes": g.lanes().iter().map(|l| json!({ "id": l["id"], "label": l["label"].as_str().or(l["title"].as_str()).or(l["name"].as_str()).unwrap_or(""), "color": l["color"], "collapsed": l["collapsed"] == true })).collect::<Vec<_>>() })).collect();
            json!({ "id": w.id, "label": w.label(), "color": raw("color"), "icon": raw("icon")["lucide"], "cwd": raw("cwd"), "pinned": raw("pinned") == true, "folder": w.folder(), "active": w.active, "on": w.id == self.model.active, "full": w.max, "groups": groups, "layout": w.layout.as_ref().map(shape) })
        };
        let (pins, rest) = self.model.tops(); let list = |l: &[(bool, String)]| -> Vec<Value> { l.iter().filter_map(|(f, id)| if *f { let f = self.model.folder(id)?; Some(json!({ "folder": { "id": id, "label": f["label"].as_str().unwrap_or("Folder"), "color": f["color"], "pinned": f["pinned"] == true, "collapsed": f["collapsed"] == true }, "workspaces": self.model.ws.iter().filter(|w| w.folder() == Some(id)).map(ws).collect::<Vec<_>>() })) } else { Some(json!({ "workspace": ws(self.model.ws.iter().find(|w| w.id == *id)?) })) }).collect() };
        json!({ "pinned": list(&pins), "list": list(&rest), "active": self.model.active })
    }
    /// The menu the right button opens there, without opening it here.
    fn far_menu(&mut self, kind: &str, id: &str, lane: &str) -> Res<()> {
        let hit = match kind { "workspace" => Hit::Ws(id.into()), "folder" => Hit::Folder(id.into()), "tab" => Hit::Tab(id.into()), "terminal" => Hit::Term(id.into()), "group" => Hit::Plus(id.into()), "more" => Hit::More(id.into()), "lane" => Hit::Lane(id.into(), lane.into()), _ => Hit::None };
        let open = self.menu.take(); let now = self.model.active.clone(); let at = match kind { "tab" | "terminal" => self.model.of_tab(id).map(|w| w.id.clone()), "group" | "more" | "lane" => self.model.ws.iter().find(|w| w.groups().iter().any(|g| g.id == id)).map(|w| w.id.clone()), _ => None };
        if let Some(w) = &at { self.model.active = w.clone(); }
        match kind {
            "thread" => { let t = self.thread_id(id).ok_or("Thread not found")?; self.shelf_menu(&crate::shelf::On::Card(t)); }
            "page" => { if self.web.page(id).is_none() { self.menu = open; return Err("This page isn't open".into()); } self.on_bar(id, On::More); }
            _ if hit == Hit::None => { self.menu = open; return Err("Nothing there".into()); } _ => self.open_menu(&hit),
        }
        self.model.active = now; self.far_menu = std::mem::replace(&mut self.menu, open); self.far_menu.is_some().then_some(()).ok_or("Nothing there".into())
    }
    /// The tab, seen and with the keyboard.
    fn far_go(&mut self, tab: &str) -> Res<()> { let w = self.model.of_tab(tab).map(|w| w.id.clone()).ok_or("Tab not found")?; self.go(&w); self.focus(tab); self.all = true; Ok(()) }
    fn far_page(&mut self, id: &str, what: &str, v: &Value) -> Res<Value> {
        self.far_go(id)?; self.layout(); let t = v.as_str().unwrap_or("").to_owned(); if self.web.page(id).is_none() && what != "go" { return Err("This page isn't open yet".into()); }
        match what {
            "go" => { let u = web::address(&t, &self.set).ok_or("Not an address")?; self.navigate(id, &u); } "back" => self.on_bar(id, On::Back), "forward" => self.on_bar(id, On::Forward), "reload" => self.on_bar(id, On::Reload), "mute" => { let l = self.sounding(id); self.web.hush(&l); }
            "zoom" => match v.as_i64().unwrap_or(0) { 0 => self.web.unzoom(id), n => self.web.zoom(id, n.signum() as i32) }, "find" => self.web.say(id, "find", if t.is_empty() { json!({}) } else { json!({ "text": t }) }), "next" | "previous" => self.web.say(id, "find", json!({ "text": t, "back": what == "previous", "next": true })),
            "ask" => { if !self.pilot_ask(id, &t) { return Err("The browser can't be asked here".into()); } } "pick" => self.on_bar(id, On::Pick), "tools" => self.act(Act::Inspect(id.into(), 0, 0), false), _ => return Err("Unknown action".into()),
        }
        self.all = true; Ok(self.state())
    }
    pub fn reach(&mut self, method: &str, a: Value) -> Res<Then> {
        let s = |i: usize| a[i].as_str().unwrap_or("").to_owned(); let ok = |v: Value| Ok(Then::Now(v)); let later = |f: Box<dyn FnOnce() -> Res<Value> + Send>| Ok(Then::Later(f));
        if !matches!(method, "can" | "state" | "tree" | "refresh" | "commands" | "settings" | "themes" | "snippets" | "history" | "secrets" | "providers" | "clip" | "picker" | "models" | "star") { glass::touch(); }
        match method {
            "can" => ok(json!({ "version": 1, "methods": CAN, "os": std::env::consts::OS })), "state" => ok(self.state()), "tree" => ok(self.tree()),
            // The window with the phone's hand in it.
            "hand" => { self.far_hand(&a[0]); ok(json!(true)) } "chosen" => { self.granted(a[0].as_array().map(|l| l.iter().filter_map(|p| p.as_str().map(Into::into)).collect())); ok(self.state()) }
            "clip" => { if let Some(t) = a[0].as_str() { crate::app::set_clip(t.into(), false); return ok(json!(true)); } let (tx, rx) = std::sync::mpsc::channel(); crate::app::clip(move |c| { let _ = tx.send(c.get_text().unwrap_or_default()); }); later(Box::new(move || Ok(json!(rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or_default())))) }
            "refresh" => { let w = s(0); if w.starts_with("providers") || w.starts_with("acp") || w.starts_with("agent-login") { self.look_agents(); } if w.starts_with("git") { self.pulls.clear(); } self.all = true; ok(json!(true)) }
            "go" => { /* What hangs over the window would hang over that, too. */ if self.sheet.is_some() { self.sheet = None; self.all = true; } if self.menu.is_some() { self.menu = None; self.all = true; } if !s(1).is_empty() { if self.model.of_tab(&s(1)).is_none() { let t = self.thread_id(&s(1)).ok_or("Tab not found")?; self.open_thread(&t); } else { self.far_go(&s(1))?; } } else if self.model.ws.iter().any(|w| w.id == s(0)) { self.go(&s(0)); } else { return Err("No such workspace".into()); } ok(self.state()) }
            // A thread whose quota is used up: when it is back, and whether the thread goes on by itself then.
            "quota" => {
                let Some(id) = self.chat_by_key(&s(0)).or_else(|| Some(s(0)).filter(|i| self.is_chat(i))) else { return ok(Value::Null) }; let chat = self.chat_of(&id); let Some((when, m, h)) = crate::trays::told(&chat) else { return ok(Value::Null) };
                let own = self.pick_of(&id).harness; let at = chat["quotaResume"]["sendAt"].as_i64().unwrap_or_else(|| crate::trays::resets(when, &m, self.limits.v.get(if h.is_empty() { &own } else { &h }).map_or(&Value::Null, |u| &u["windows"]))); let set = chat["quotaResume"].is_object();
                if a[1].is_boolean() && a[1] != set { self.edge_does(&id, &format!("quota:{at}")); } let v = self.chat_of(&id); ok(json!({ "at": at, "set": v["quotaResume"].is_object(), "now": tv_core::util::now_ms() }))
            }
            // The files as they were before the last turn: its snapshots, for `git:undo-turn`. With a range it is told that this was done.
            "undo" => {
                let id = self.thread_id(&s(0)).ok_or("Thread not found")?; let chat = self.thread_chat(&id).unwrap_or_default(); if self.working.contains_key(&id) { return ok(Value::Null); }
                let Some(l) = chat["snaps"].as_array().and_then(|l| l.last()).cloned() else { return ok(Value::Null) }; let from = l["from"].as_str().unwrap_or("").to_owned(); if from.is_empty() { return ok(Value::Null); }
                if let Some(to) = a[1].as_str() { let range = json!(format!("{from}..{to}")); self.thread_set(&id, |c| { if let Some(x) = c["snaps"].as_array_mut().and_then(|l| l.last_mut()) { if x["to"].is_null() { x["to"] = json!(to); } } let Some(o) = c.as_object_mut() else { return }; if let Some(u) = o.entry("undone").or_insert_with(|| json!([])).as_array_mut() { u.push(range); } }); self.redraw_chat(&id); return ok(json!(true)); }
                if let Some(to) = l["to"].as_str() { if chat["undone"].as_array().is_some_and(|u| u.iter().any(|x| *x == *format!("{from}..{to}"))) { return ok(Value::Null); } }
                let cwd = l["cwd"].as_str().unwrap_or("").to_owned(); let at = l["at"].as_i64().unwrap_or(0); let end = l["endAt"].as_i64().unwrap_or_else(|| tv_core::util::now_ms() as i64); let mixed = self.others_in(&id, &cwd).iter().any(|(a, b)| *a <= end && *b >= at);
                ok(json!({ "cwd": cwd, "from": from, "to": l["to"], "at": at, "mixed": mixed }))
            }
            // Menus and questions.
            "menu" => { self.far_menu(&s(0), &s(1), &s(2))?; ok(self.state()) }
            "pick" => {
                let Some(m) = self.far_menu.take() else { return Err("The menu is gone".into()) }; let n = a[0].as_u64().unwrap_or(u64::MAX) as usize; let i = m.items.get(n).ok_or("The menu is gone")?; let i = match a[1].as_u64() { Some(j) => i.sub.get(j as usize).ok_or("The menu is gone")?, None => i };
                if i.off || i.on || a[1].is_null() && !i.sub.is_empty() { return ok(self.state()); } let act = i.act.clone(); if let Some(t) = match &act { Act::Full(g) | Act::SplitRight(g) | Act::SplitDown(g) | Act::NewTab(g) | Act::NewChat(g) => { let g = g.split('|').next().unwrap_or("").to_owned(); self.model.ws.iter().find(|w| w.groups().iter().any(|x| x.id == g)).map(|w| w.id.clone()) } Act::Rename(t) | Act::Lock(t) | Act::Float(t) | Act::DockTab(t) | Act::Join(t, _) | Act::Part(t) | Act::CloseTab(t) | Act::Copy(t) | Act::Paste(t) | Act::All(t) | Act::Clear(t) | Act::Find(t) => self.model.of_tab(t).map(|w| w.id.clone()), Act::NewWeb(g, _) => self.model.ws.iter().find(|w| w.groups().iter().any(|x| x.id == *g)).map(|w| w.id.clone()), _ => None } { self.go(&t); }
                let check = i.check.is_some(); self.act(act, false); if check { let mut m = m; if let Some(i) = m.items.get_mut(n) { i.check = i.check.map(|c| !c); } self.far_menu = Some(m); } ok(self.state())
            }
            "answer" => {
                let Some(d) = &mut self.dialog else { return ok(self.state()) }; let v = &a[1];
                if a[0] != true { self.ask_shut(); return ok(self.state()); }
                if let (Some(f), Some(t)) = (&mut d.field, v["text"].as_str()) { *f = crate::app::Field { text: t.into(), cur: t.len(), ..Default::default() }; } if d.color.is_some() { if let Some(c) = v["color"].as_str() { d.color = Some(c.into()); } } if let (Some(a), Some(b)) = (&mut d.again, v["again"].as_bool()) { a.1 = b; }
                if let Some(i) = &mut d.icon { if let Some(n) = v["icon"].as_str() { if i.0 == Kind::Picture { i.1 = json!(n); } else { let c = tv_ui::icons::all().iter().find(|x| x.0 == n); i.1 = c.map_or(json!(""), |c| json!({ "lucide": c.0, "cp": c.1 })); } } }
                if !d.can() { return Err("Something is still missing".into()); } self.answer(); ok(self.state())
            }
            // The model picker: what is chosen, what is starred, and one agent's models with whose they are.
            "picker" => {
                self.know_agents(); let id = self.thread_id(&s(0)).ok_or("Thread not found")?; let p = self.pick_of(&id); let (fast, ultra) = self.agents.can(&p); let favs = tv_core::store::json(crate::picker::FAVS).unwrap_or(json!([]));
                ok(json!({ "pick": p.value(), "fast": fast, "ultra": ultra, "favs": favs, "agents": self.agents.offered().iter().map(|h| json!({ "id": h, "name": self.agents.name(h), "bin": self.agents.bin(h), "there": !self.agents.found.as_ref().is_some_and(|f| !f.get(self.agents.bin(h)).is_some_and(Option::is_some)) })).collect::<Vec<_>>() }))
            }
            "models" => {
                self.know_agents(); let h = s(1); if !self.agents.known(&h) { return Err("No such agent".into()); } let id = self.thread_id(&s(0)); let cwd = id.map(|i| self.thread_cwd(&i)).unwrap_or_default(); self.load_models(&h, &cwd, a[2] == true); let wait = self.agents.loading.contains(&h);
                let l: Vec<Value> = self.agents.models(&h).iter().map(|m| { let (name, whose) = crate::picker::parts(self, &h, m); json!({ "id": m.id, "name": name, "whose": whose, "efforts": m.efforts.iter().map(|e| json!({ "id": e, "name": if e == "none" { "Reasoning off".into() } else { crate::models::effort_name(e) } })).collect::<Vec<_>>(), "defaultEffort": m.effort, "fast": h == "claude" || m.fast.is_some() }) }).collect();
                let v = json!({ "models": l, "failed": self.agents.failed.get(&h) }); Ok(if wait { Then::Wait(v) } else { Then::Now(v) })
            }
            "star" => { let k = s(0); let mut l: Vec<String> = tv_core::store::json(crate::picker::FAVS).and_then(|v| Some(v.as_array()?.iter().filter_map(|x| x.as_str().map(Into::into)).collect())).unwrap_or_default(); l.retain(|f| *f != k); if a[1] == true && k.contains(':') { l.push(k); } tv_core::store::set_json(crate::picker::FAVS, &json!(l)); ok(json!(l)) }
            // Commands and their keys.
            "commands" => ok(crate::SHORTCUTS.iter().map(|x| { let b = self.bound(x.0); let std = keys::standard(x.0).unwrap_or_default(); json!({ "id": x.0, "name": x.2, "keys": keys::label(&b), "bound": b, "standard": keys::label(&std), "own": !keys::same(&b, &std) }) }).collect()),
            "run" => { let k = s(0); if k != "settings" && !crate::SHORTCUTS.iter().any(|x| x.0 == k) { return Err("No such command".into()); } self.shortcut(&k); self.all = true; ok(self.state()) }
            "bind" => { let id = crate::SHORTCUTS.iter().find(|x| x.0 == s(0)).ok_or("No such command")?.0; let v = if a[1].is_null() { keys::standard(id).unwrap_or_default() } else { let mut v = json!({ "ctrl": a[1]["ctrl"] == true, "shift": a[1]["shift"] == true, "alt": a[1]["alt"] == true, "meta": a[1]["meta"] == true, "key": if a[1]["key"].is_string() { a[1]["key"].clone() } else { Value::Null } }); v["label"] = json!(keys::label(&v)); v }; settings::bind(self, id, v); ok(json!(true)) }
            // Settings and looks.
            "settings" => ok(settings::told(self)), "cli" => ok(json!(settings::usage())),
            "set" => { let k = s(0); if !settings::known(&k) { return Err("No such setting".into()); } if k.starts_with("tint.") && a[1].as_str().is_none_or(|c| !c.is_empty() && crate::theme::hex(c).is_none()) { return Err("Colors are written like #7aa2f7".into()); } settings::put(self, &k, a[1].clone()); self.sheet(|s, a| { s.told(a, "phone-set", Value::Null); true }); ok(json!(true)) }
            "themes" => ok(settings::looks(self)),
            // A file of this computer becomes a theme, a font or a picture behind things. Nothing: the picture goes.
            "import" => {
                use crate::ask::File; let p = std::path::PathBuf::from(s(1)); let gone = s(1).is_empty(); let back = |f: File, me: &mut App| { if gone { me.unback(&f); } else { me.back_file(f, &p); } };
                match &*s(0) { "theme" => { let n = self.import_theme(&p)?; self.all = true; return ok(json!(n)); } "font" => self.import_font(&p)?, "back" => back(File::Back, self), "chat-back" => back(File::ChatBack, self), "tab-back" => back(File::TabBack(s(2)), self), "workspace-back" => back(File::WsBack(s(2)), self), _ => return Err("Unknown kind".into()) } self.all = true; ok(json!(true))
            }
            // Snippets and history.
            "snippets" => { if let Some(l) = a[0].as_array() { palette::keep(l.iter().filter(|v| v["name"].is_string() && v["cmd"].is_string()).map(|v| json!({ "name": v["name"], "cmd": v["cmd"] })).collect()); } ok(json!(palette::snippets())) }
            "snippet" => { let c = s(1); let t = if s(0).is_empty() { self.active_tv().map(|t| t.0).ok_or("No terminal is active")? } else { s(0) }; if crate::term::get(&t).is_none() { /* Its shell starts first, and takes it then. */ let line = if a[2] == true { format!("{c}\r") } else { c }; crate::app::RUNS.lock().unwrap().insert(t.clone(), line); return self.far_go(&t).inspect_err(|_| { crate::app::RUNS.lock().unwrap().remove(&t); }).map(|_| Then::Now(json!(true))); } self.pasted(&t, &c); if a[2] == true { self.send(&t, b"\r"); } ok(json!(true)) }
            "history" => { if a[0] == "clear" { web::save_history(vec![]); } else if let Some(u) = a[0]["remove"].as_str() { let mut l = web::history(); l.retain(|v| v["url"] != u); web::save_history(l); } ok(json!(web::history())) }
            // Web pages.
            "new" => {
                let g = Some(s(1)).filter(|g| !g.is_empty()); if let Some(w) = g.as_ref().and_then(|g| self.model.ws.iter().find(|w| w.groups().iter().any(|x| x.id == *g)).map(|w| w.id.clone())) { self.go(&w); }
                match &*s(0) { "web" => { let u = if s(2).is_empty() { String::new() } else { web::address(&s(2), &self.set).ok_or("Not an address")? }; self.new_web(g.as_deref(), &u, None); if u.is_empty() { self.bar = None; } } "terminal" => self.add_tab(g.as_deref()), "workspace" => self.act(Act::AskWs, false), "folder" => self.act(Act::AddFolder, false), "chat" => { self.new_chat(g.as_deref()); } _ => return Err("Unknown kind".into()) } self.all = true; ok(self.state())
            }
            "page" => { let v = self.far_page(&s(0), &s(1), &a[2])?; ok(v) }
            // A tab goes to another workspace, or a workspace to another place.
            "move" => { match &*s(0) { "tab" => { if self.model.of_tab(&s(1)).is_none() || !self.model.ws.iter().any(|w| w.id == s(2)) { return Err("Not found".into()); } if self.stays(&s(1)) { return Err(KEEPS.into()); } self.act(Act::Away(s(1), s(2)), true); } "workspace" | "folder" => { let (f, by) = (s(0) == "folder", a[3] == true); if self.model.put(f, &s(1), by, &s(2), a[4].as_i64().unwrap_or(1).clamp(-1, 1) as i8) { self.all = true; self.touch(); } } _ => return Err("Unknown kind".into()) } ok(self.state()) }
            // Profiles: the list itself is the backend's.
            "profile" => { if s(1) == "delete" { let was = tv_core::config::read_meta()["active"] == s(0).as_str(); let l = tv_core::config::profile_delete(&s(0)); if was { self.other_profile(None); } return ok(l); } self.act(Act::Profile(s(0)), false); ok(self.state()) }
            "secrets" => ok(self.secrets_told()), "secret" => { self.secret_given(&s(0), &s(2), s(3), a[1] == true)?; ok(json!(true)) }
            // Agents: what is installed, how it is started, and signing in.
            "providers" => later(Box::new(|| Ok(crate::agents::told()))), "provider" => { let (id, v) = (s(0), a[1].clone()); later(Box::new(move || { let r = crate::agents::change(&id, &v)?; crate::tell(crate::Ev::Phone("w:refresh".into(), json!(["providers"]), std::sync::mpsc::sync_channel(1).0)); Ok(r) })) }
            "login" => { let v = crate::agents::login_of(&s(0))?; if a[1] == true { let l: Vec<String> = v["args"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).collect(); self.sign_in(&s(0), v["file"].as_str().ok_or("No sign-in command found")?, &l); return ok(json!({ "tab": self.current() })); } ok(v) }
            _ => Err(format!("window.__tvMobile.w:{method} is not a function")),
        }
    }
}
