//! Settings > Providers: the agents' programs, what each is started with, and adding one from the ACP Registry.
use crate::app::{App, Field};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::logos::Logo;
use crate::paint::{Canvas, Rect};
use crate::settings::{Hot, Settings};
use crate::sheet::{ask, Pen};
use crate::theme::{mix, Rgb};
use crate::view::{mono, wrap};
use crate::{tell, Ev};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use tv_core::{acp, agentcli, providers, shells, util};

#[derive(Clone, Debug)] pub struct Agent { pub id: String, pub name: String, pub bin: String, pub color: Option<Rgb>, pub source: String, pub agent: String }
/// Id, name, program, and its colour (0: that of the text).
const OWN: [(&str, &str, &str, Rgb); 10] = [("claude", "Claude Code", "claude", 0xd97757), ("codex", "Codex", "codex", 0), ("antigravity", "Antigravity CLI", "agy", 0), ("opencode", "OpenCode", "opencode", 0), ("cursor-agent", "Cursor Agent", "cursor-agent", 0),
    ("copilot", "Copilot CLI", "copilot", 0), ("amp", "Amp", "amp", 0), ("qwen", "Qwen Code", "qwen", 0x6950ef), ("aider", "Aider", "aider", 0), ("zcode", "ZCode", "zcode", 0)];
/// These are in the registry too, and offered from there.
const LISTED: [&str; 8] = ["claude", "codex", "antigravity", "opencode", "cursor-agent", "copilot", "amp", "qwen"];
const LOGIN: [(&str, &[&str]); 5] = [("claude", &["auth", "login"]), ("codex", &["login"]), ("antigravity", &[]), ("opencode", &["auth", "login"]), ("cursor-agent", &["login"])];
const FOLDER: [(&str, &str, &str); 2] = [("claude", "CLAUDE_CONFIG_DIR", "~/.claude"), ("codex", "CODEX_HOME", "~/.codex")];

/// Every agent there is: ours, and those of the settings.
pub fn all(config: &Value) -> Vec<Agent> {
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_owned();
    OWN.iter().map(|o| Agent { id: o.0.into(), name: o.1.into(), bin: o.2.into(), color: Some(o.3).filter(|c| *c != 0), source: String::new(), agent: String::new() })
        .chain(config.as_object().into_iter().flatten().filter(|(id, c)| c["source"].is_string() && !OWN.iter().any(|o| o.0 == *id)).map(|(id, c)| { let agent = c["agentId"].as_str().unwrap_or(id).to_owned(); Agent { id: id.clone(), name: c["name"].as_str().unwrap_or(&agent).to_owned(), bin: id.clone(), color: None, source: s(c, "source"), agent } })).collect()
}
fn names() -> Vec<String> { OWN.iter().map(|o| o.2.into()).collect() }
/// Splits what follows a program's name; no quotes, as the original.
fn words(t: &str) -> Vec<String> { t.split_whitespace().map(str::to_owned).collect() }
fn slug(t: &str) -> String { t.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-") }

/// Every agent as the phone lists them. What a variable that is marked secret holds stays here.
pub fn told() -> Value {
    let v = providers::status(&names(), &util::env()); let config = if v["config"].is_object() { v["config"].clone() } else { json!({}) };
    all(&config).into_iter().map(|g| {
        let (f, c) = (&v["agents"][&g.bin], &config[&g.id]); let there = f["path"].is_string(); let hid = |k: &str| c["secret"].as_array().is_some_and(|s| s.iter().any(|s| s == k));
        let env: Vec<Value> = c["env"].as_object().into_iter().flatten().map(|(k, v)| json!({ "name": k, "secret": hid(k), "value": if hid(k) { Value::Null } else { v.clone() } })).collect();
        json!({ "id": g.id, "name": g.name, "bin": g.bin, "source": g.source, "agentId": g.agent, "color": g.color.map(|c| format!("#{c:06x}")), "installed": there, "path": f["path"], "version": f["version"], "state": f["state"], "enabled": c["enabled"].as_bool().unwrap_or(there), "customBin": c["bin"], "configDir": c["configDir"], "folder": FOLDER.iter().find(|x| x.0 == g.id).map(|x| x.2), "args": if c["args"].is_array() { c["args"].clone() } else { json!([]) }, "env": env, "login": LOGIN.iter().any(|l| l.0 == g.id) || !g.source.is_empty() })
    }).collect()
}
/// One agent's settings changed on the phone: what isn't mentioned stays. `remove`: one that was added.
pub fn change(id: &str, v: &Value) -> Result<Value, String> {
    let mut config = providers::load(); if !config.is_object() { config = json!({}); } let own = OWN.iter().any(|o| o.0 == id);
    if v["remove"] == true { if own { return Err("This agent comes with the app".into()); } config.as_object_mut().unwrap().remove(id); providers::save(&config)?; return Ok(told()); }
    if v["new"].is_object() { let mut n = v["new"].clone(); n["enabled"] = json!(true); config[id] = n; }
    if !own && !config[id].is_object() { return Err("No such agent".into()); } let mut c = config[id].clone(); if !c.is_object() { c = json!({}); }
    if v["enabled"].is_boolean() { c["enabled"] = v["enabled"].clone(); } for k in ["bin", "configDir"] { if let Some(t) = v[k].as_str() { c[k] = if t.trim().is_empty() { Value::Null } else { json!(t.trim()) }; } } if v["args"].is_array() { c["args"] = v["args"].clone(); }
    if let Some(l) = v["env"].as_array() { let was = c["env"].clone(); let (mut env, mut secret) = (json!({}), vec![]); for e in l { let Some(k) = e["name"].as_str().map(str::trim).filter(|k| !k.is_empty()) else { continue }; env[k] = if e["value"].is_string() { e["value"].clone() } else if was[k].is_string() { was[k].clone() } else { json!("") }; if e["secret"] == true { secret.push(k.to_owned()); } } c["env"] = env; c["secret"] = json!(secret); }
    config[id] = c; providers::save(&config)?; Ok(told())
}
/// How one signs in to an agent: the program and what follows its name.
pub fn login_of(id: &str) -> Result<Value, String> {
    let config = providers::load(); let g = all(&config).into_iter().find(|g| g.id == id).ok_or("No such agent")?; if !g.source.is_empty() { return Ok(acp::login(&config[id], &util::env())); }
    let args = LOGIN.iter().find(|l| l.0 == id).ok_or("This agent has no sign-in command")?.1; Ok(json!({ "file": config[id]["bin"].as_str().unwrap_or(&g.bin), "args": args }))
}
#[derive(Clone, PartialEq, Debug)] enum Row { Own(String), Listed(String), Local }
#[derive(Default)] pub struct Add { list: Option<Vec<Value>>, busy: bool, error: String, local: String, sel: Option<Row>, due: Option<Instant>, asked: String, top: i32, tall: i32, rows: Vec<Row>, moved: bool }
#[derive(Default)] pub struct Prov { agents: Value, pub config: Value, at: Option<Instant>, busy: bool, pub known: bool, sel: String, usage: Value, usage_busy: bool, seen: HashSet<String>, error: String, args: usize, pub vars: Vec<bool>, due: Option<(Instant, bool)>, preparing: String, stage: &'static str, login: bool, pub add: Option<Add> }
impl Drop for Prov { fn drop(&mut self) { if self.due.take().is_some() { let _ = providers::save(&self.config); } } }

impl Prov {
    /// Those that are installed and on; all of ours until that is known.
    pub fn on(&self) -> Vec<Agent> { all(&self.config).into_iter().filter(|g| self.agents.is_null() && g.id == "claude" || self.config[&g.id]["enabled"].as_bool().unwrap_or(true) && self.agents[&g.bin]["path"].is_string()).collect() }
}
impl Settings {
    pub fn prov_look(&mut self, fresh: bool) {
        if self.prov.busy { return; } self.prov.busy = true; self.prov.usage_busy = true;
        ask("prov", || providers::status(&names(), &util::env())); ask("prov-usage", move || agentcli::limits(fresh, &util::env()));
    }
    fn found(&self, g: &Agent) -> &Value { &self.prov.agents[&g.bin] }
    /// Unset: on when it is installed.
    fn is_on(&self, g: &Agent) -> bool { self.prov.config[&g.id]["enabled"].as_bool().unwrap_or(self.found(g)["path"].is_string()) }
    fn listed(&self) -> Vec<Agent> { let mut l = all(&self.prov.config); l.sort_by_key(|g| !self.found(g)["path"].is_string()); l }
    fn state(&self, g: &Agent, error: Rgb, dim: Rgb, green: Rgb) -> (&'static str, Rgb, String) {
        let a = self.found(g); let bad = |t: &str| ("warning-circle", error, t.to_owned()); let off = ("minus-circle", dim, "Disabled".to_owned());
        if !g.source.is_empty() { if let Some(s) = a["state"].as_str().filter(|s| *s != "ready") { return if !self.is_on(g) { off } else { bad(&match s { "unprepared" => "Not prepared".into(), "missing_runner" => format!("No {} found", a["runner"].as_str().unwrap_or("runner")), "unsupported" => "Unsupported on this platform".into(), "not_found" => "Not in the ACP Registry".into(), "unavailable" => "Registry unavailable".into(), "unknown" => "Not installed".into(), s => s.to_owned() }) }; } }
        if !a["path"].is_string() { return bad(if self.prov.config[&g.id]["bin"].is_string() { "Binary not found" } else { "Not installed" }); }
        if !self.is_on(g) { off } else { ("check-circle", green, "Ready".into()) }
    }
    fn set_form(&mut self, id: String, t: &str) { self.fields.insert(id, Field { text: t.into(), cur: t.len(), all: false, ..Default::default() }); }
    /// The chosen agent's settings into the fields.
    fn form(&mut self) {
        let c = self.prov.config[&self.prov.sel].clone(); self.fields.retain(|k, _| !k.starts_with("p:")); if self.on.starts_with("p:") { self.on = "find".into(); }
        self.set_form("p:bin".into(), c["bin"].as_str().unwrap_or("")); self.set_form("p:dir".into(), c["configDir"].as_str().unwrap_or(""));
        let args: Vec<&str> = c["args"].as_array().into_iter().flatten().filter_map(Value::as_str).collect(); self.prov.args = args.len(); for (i, a) in args.into_iter().enumerate() { self.set_form(format!("p:arg{i}"), a); }
        self.prov.vars.clear(); for (i, (k, v)) in c["env"].as_object().into_iter().flatten().enumerate() { self.set_form(format!("p:key{i}"), k); self.set_form(format!("p:val{i}"), v.as_str().unwrap_or("")); self.prov.vars.push(c["secret"].as_array().is_some_and(|s| s.iter().any(|s| s == k.as_str()))); }
    }
    /// And back. They are written a moment later.
    fn formed(&mut self, bin: bool) {
        if !self.prov.known { return; } let t = |s: &Self, k: String| s.field(&k).to_owned(); let id = self.prov.sel.clone(); let mut c = self.prov.config[&id].clone(); if !c.is_object() { c = json!({}); }
        let or = |t: String| if t.trim().is_empty() { Value::Null } else { json!(t.trim()) };
        c["bin"] = or(t(self, "p:bin".into())); if FOLDER.iter().any(|f| f.0 == id) { c["configDir"] = or(t(self, "p:dir".into())); }
        c["args"] = (0..self.prov.args).map(|i| t(self, format!("p:arg{i}"))).collect(); let (mut env, mut secret) = (json!({}), vec![]);
        for (i, s) in self.prov.vars.iter().enumerate() { let k = t(self, format!("p:key{i}")).trim().to_owned(); if k.is_empty() { continue; } env[&k] = json!(t(self, format!("p:val{i}"))); if *s { secret.push(k); } }
        c["env"] = env; c["secret"] = json!(secret); self.prov.config[&id] = c; let was = self.prov.due.is_some_and(|d| d.1); self.prov.due = Some((Instant::now() + Duration::from_millis(600), was || bin));
    }
    fn keep(&mut self, look: bool) { self.prov.due = None; if let Err(e) = providers::save(&self.prov.config) { self.prov.error = format!("Could not save: {e}"); return; } self.prov.error.clear(); if look { ask("prov", || providers::status(&names(), &util::env())); } }
    pub fn prov_typed(&mut self) { if self.on.starts_with("p:") { let bin = self.on == "p:bin"; self.formed(bin); } else if self.on == "acp" { if let Some(a) = &mut self.prov.add { a.due = Some(Instant::now() + Duration::from_millis(250)); } } else if self.on == "lcmd" { if let Some(a) = &mut self.prov.add { a.local.clear(); } } }
    pub fn prov_tick(&mut self, a: &mut App, now: Instant) -> Option<Instant> {
        if let Some((t, look)) = self.prov.due { if t <= now { self.keep(look); a.all = true; } else { return Some(t); } }
        let t = self.prov.add.as_ref()?.due?; if t > now { return Some(t); }
        let q = self.field("acp").to_owned(); self.look_for(q); a.all = true; None
    }
    fn look_for(&mut self, q: String) { let Some(a) = &mut self.prov.add else { return }; (a.due, a.busy, a.asked) = (None, true, q.clone()); a.error.clear(); ask("acp", move || match acp::search(&q) { Ok(l) => json!([q, l]), Err(e) => json!([q, null, e]) }); }
    pub fn prov_told(&mut self, what: &str, v: Value) {
        match what {
            "prov" => {
                let first = !std::mem::replace(&mut self.prov.known, true); if first { self.prov.config = v["config"].clone(); if !self.prov.config.is_object() { self.prov.config = json!({}); } }
                self.prov.agents = v["agents"].clone(); (self.prov.at, self.prov.busy) = (Some(Instant::now()), false);
                if !all(&self.prov.config).iter().any(|g| g.id == self.prov.sel) { self.prov.sel = self.listed()[0].id.clone(); self.form(); } else if first { self.form(); }
            }
            "prov-usage" => { self.prov.usage_busy = false; self.prov.usage = v; }
            "prov-login" => { self.prov.login = false; }
            "acp" => { let Some(a) = &mut self.prov.add else { return }; if v[0] != a.asked.as_str() { return; } a.busy = false; a.list = v[1].as_array().cloned(); if let Some(e) = v[2].as_str() { a.error = format!("Could not read the ACP Registry: {e}"); } (a.sel, a.top, a.moved) = (None, 0, true); }
            "acp-stage" => if v[0] == self.prov.preparing.as_str() { self.prov.stage = match v[1].as_str() { Some("downloading") => "Downloading…", Some("extracting") => "Extracting…", _ => "Installing…" }; },
            "acp-ready" => self.prepared(&v[0], &v[1]),
            _ => {}
        }
    }
    fn prepare(&mut self, id: &str) {
        let (c, id) = (self.prov.config[id].clone(), id.to_owned()); self.prov.preparing = id.clone(); self.prov.stage = "Preparing…";
        ask("acp-ready", move || { let r = acp::prepare(&c, &util::env(), &|s| tell(Ev::Sheet("acp-stage", json!([id, s])))); json!([id, r.unwrap_or_else(|e| json!({ "error": e }))]) });
    }
    /// An agent of the registry is ready to be used, or not.
    fn prepared(&mut self, id: &Value, r: &Value) {
        let id = id.as_str().unwrap_or("").to_owned(); self.prov.preparing.clear(); let name = self.prov.config[&id]["name"].as_str().unwrap_or(&id).to_owned(); let st = r["status"].as_str().unwrap_or(""); let new = self.prov.add.is_some();
        if new && matches!(st, "unsupported" | "not_found") { if let Some(c) = self.prov.config.as_object_mut() { c.remove(&id); } self.keep(false); self.prov.add.as_mut().unwrap().error = if st == "not_found" { format!("{name} is no longer in the ACP Registry.") } else { format!("{name} has no distribution for this platform.") }; return; }
        let error = r["error"].as_str().map(str::to_owned); if new { self.prov.sel = id; self.form(); if error.is_none() { self.shut(); } } self.keep(true);
        match error { Some(e) if new => self.prov.add.as_mut().unwrap().error = format!("{name}: {e}"), Some(e) => self.prov.error = e, None => if !new && !matches!(st, "" | "ready") { self.prov.error = format!("Prepare: {st}"); } }
    }
    fn shut(&mut self) { self.prov.add = None; for f in ["acp", "lcmd", "largs", "lname"] { self.fields.remove(f); } self.on = "find".into(); }

    // ── The page ──
    pub fn picture_of(cv: &mut Canvas, a: &mut App, p: &Pen, bin: &str, c: Option<Rgb>, x: i32, y: i32, n: i32, dim: f32) { Self::picture_in(cv, a, p, bin, c, x, y, n, dim, false); }
    /// `plain`: in the text's colour, whatever it is.
    fn picture_in(cv: &mut Canvas, a: &mut App, p: &Pen, bin: &str, c: Option<Rgb>, x: i32, y: i32, n: i32, dim: f32, plain: bool) {
        let ground = mix(p.t.bg, p.t.fg, 0.03); match a.logos.get(bin, n) { Some(l @ Logo::Shape(_)) => cv.logo(x, y, n, l, mix(c.unwrap_or(p.t.fg), ground, dim)), Some(Logo::Picture(m)) if plain => { let m = Logo::Shape(m.chunks(4).map(|p| p[3]).collect()); cv.logo(x, y, n, &m, p.t.fg) } Some(l) => cv.logo(x, y, n, l, p.t.fg), None => cv.icon((x * 2 + n) as f32 / 2.0, (y * 2 + n) as f32 / 2.0, icon("robot"), n as f32, p.t.muted, false) }
    }
    fn toggle(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, g: &Agent) {
        let r = Rect::new(x, y, p.z(32.0), p.z(18.0)); let on = self.is_on(g); cv.round(r, 9.0 * p.k, if on { p.t.accent } else { mix(mix(p.t.bg, p.t.fg, 0.03), p.t.fg, 0.14) }, 1.0, 4.0);
        cv.round(Rect::new(x + p.z(if on { 16.0 } else { 2.0 }), y + p.z(2.0), p.z(14.0), p.z(14.0)), 6.5 * p.k, 0xffffff, 1.0, 4.0); self.hot(a, cv, p, r.inset(-p.z(6.0)), Hot::Do("prov-on", g.id.clone()));
    }
    fn little(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, l: &str, glyph: &str, on: bool, h: Hot) -> i32 {
        let w = Self::little_width(cv, p, l, glyph); let r = Rect::new(x, y, w, p.z(30.0)); let hot = self.hot(a, cv, p, r, h); if hot || on { cv.round(r, 16.0 * p.k, p.t.hover, 1.0, 4.0); } cv.frame(r, 16.0 * p.k, p.k, p.t.border);
        let mut x = x + p.z(11.0); if !glyph.is_empty() { cv.icon(x as f32 + 7.0 * p.k, y as f32 + 15.0 * p.k, icon(glyph), 14.0 * p.k, p.t.muted, false); x += p.z(20.0); } cv.text(x, y + p.z(19.3), l, REGULAR, 12.0 * p.k, p.t.fg); w
    }
    fn little_width(cv: &mut Canvas, p: &Pen, l: &str, glyph: &str) -> i32 { cv.width(l, REGULAR, 12.0 * p.k) + p.z(if glyph.is_empty() { 22.0 } else { 42.0 }) }
    pub fn providers(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        if self.asked.insert("prov") { self.prov_look(false); } if self.prov.sel.is_empty() { if self.prov.config.is_null() { self.prov.config = providers::load(); } self.prov.sel = self.listed()[0].id.clone(); self.form(); }
        let (z, k, t) = (|v| p.z(v), p.k, &p.t); let l = if self.prov.busy { "Refreshing providers".into() } else { self.prov.at.map_or(String::new(), |at| match at.elapsed().as_secs() / 60 { 0 => "Checked just now".into(), m if m < 60 => format!("Checked {m}m ago"), m => format!("Checked {}h ago", m / 60) }) };
        let lw = cv.width(&l, REGULAR, 12.0 * k); let b = Rect::new(x + w - lw - z(36.0), y, lw + z(36.0), z(28.0)); let hot = self.hot(a, cv, p, b, Hot::Do("prov-look", String::new())); if hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } let c = if hot { t.fg } else { t.muted };
        cv.icon(b.x as f32 + 15.0 * k, b.y as f32 + 14.0 * k, icon("arrows-clockwise"), 14.0 * k, c, false); cv.text(b.x + z(28.0), b.y + z(18.2), &l, REGULAR, 12.0 * k, c);
        let top = y + z(40.0); let h = self.card(a, cv, p, x, top, w, |s, a, cv, p, y| {
            let (x, w) = (x + p.one(), w - 2 * p.one()); let wide = w >= p.z(640.0); let lw = if wide { p.z(240.0) } else { w }; let one = p.one();
            // The ones that are on, and the chosen one.
            let list: Vec<Agent> = s.listed().into_iter().filter(|g| s.is_on(g) || g.id == s.prov.sel).collect(); let mut at = y;
            for (n, g) in list.iter().enumerate() {
                let end = y + p.z(59.75 * (n + 1) as f32); let r = Rect::new(x, at, lw, end - at); at = end; let (sel, on) = (g.id == s.prov.sel, s.is_on(g)); let st = s.state(g, p.t.error, p.t.dim, crate::flow::success(&p.t)); let hot = s.hot(a, cv, p, r, Hot::Do("prov", g.id.clone())); if sel || hot { cv.shade(r, p.t.fg, if hot && !sel { 0.09 } else { 0.06 }); } cv.fill(Rect { y: r.y + r.h - one, h: one, ..r }, p.t.line);
                let v = s.found(g)["version"].as_str().unwrap_or("").to_owned(); let dim = if sel || hot || (on && s.found(g)["path"].is_string()) { 0.0 } else { 0.4 }; let ground = mix(p.t.bg, p.t.fg, 0.03); let f = |c| mix(c, ground, dim);
                Self::picture_of(cv, a, p, &g.bin, g.color, r.x + p.z(14.0), r.y + p.z(21.4), p.z(16.0), dim); let room = lw - p.z(100.0); let nw = cv.width(&g.name, MEDIUM, 13.0 * p.k).min(room); cv.fit(r.x + p.z(40.0), r.y + p.z(24.6), nw + 1, &g.name, MEDIUM, 13.0 * p.k, f(p.t.fg));
                mono(cv, r.x + p.z(46.0) + nw, r.y + p.z(24.6), (room - nw - p.z(6.0)).min(p.z(90.0)), &v, 11.0 * p.k, f(p.t.dim)); cv.icon(r.x as f32 + 45.7 * p.k, r.y as f32 + 40.2 * p.k, icon(st.0), 11.5 * p.k, f(st.1), false); cv.text(r.x + p.z(56.5), r.y + p.z(44.2), &st.2, REGULAR, 11.5 * p.k, f(p.t.muted));
                s.toggle(a, cv, p, r.x + lw - p.z(46.0), r.y + p.z(20.4), g);
            }
            let r = Rect::new(x + p.z(8.0), at + p.z(8.0), lw - p.z(17.0), p.z(32.0)); let hot = s.hot(a, cv, p, r, Hot::Do("prov-new", String::new())); if hot { cv.round(r, 10.0 * p.k, p.t.hover, 1.0, 4.0); } let c = if hot { p.t.fg } else { p.t.muted };
            cv.icon(r.x as f32 + 17.0 * p.k, r.y as f32 + 16.0 * p.k, icon("plus"), 14.0 * p.k, c, false); cv.text(r.x + p.z(32.0), r.y + p.z(20.6), "New provider", MEDIUM, 13.0 * p.k, c); at += p.z(48.0);
            if wide { let e = s.editor(a, cv, p, x + lw, y, w - lw) - y; let h = e.max(at - y).max(p.z(460.0)); cv.fill(Rect::new(x + lw - one, y, one, h), p.t.line); h } else { cv.fill(Rect::new(x, at, w, one), p.t.line); s.editor(a, cv, p, x, at + one, w) - y }
        });
        let mut end = top + h; if !self.prov.error.is_empty() { let e = self.prov.error.clone(); cv.fit(x, end + z(20.0), w, &e, REGULAR, 12.0 * k, t.error); end += z(26.0); } end - y
    }
    fn note(cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32, l: &str) -> i32 { let l = wrap(cv, l, w, 11.5 * p.k); let n = l.len() as i32; for (i, l) in l.into_iter().enumerate() { let l: String = l.into_iter().map(|w| w.0).collect(); cv.text(x, y + p.z(12.8 + 17.25 * i as f32), l.trim_end(), REGULAR, 11.5 * p.k, p.t.dim); } p.z(17.25 * n as f32) }
    fn line(cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) { cv.fill(Rect::new(x, y, w, p.one()), p.t.line); }
    fn editor(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen, x: i32, y: i32, w: i32) -> i32 {
        let Some(g) = all(&self.prov.config).into_iter().find(|g| g.id == self.prov.sel) else { return y }; let (z, k, t) = (|v| p.z(v), p.k, &p.t); let (x, w) = (x + z(20.0), w - z(40.0)); let v = self.found(&g).clone(); let c = self.prov.config[&g.id].clone(); let on = self.is_on(&g);
        Self::picture_of(cv, a, p, &g.bin, g.color, x, y + z(18.5), z(16.0), 0.0); cv.fit(x + z(24.0), y + z(31.6), w - z(70.0), &g.name, SEMIBOLD, 14.0 * k, t.fg); self.toggle(a, cv, p, x + w - z(32.0), y + z(17.5), &g); let mut y = y + z(49.0);
        let green = crate::flow::success(t); let st = self.state(&g, t.error, t.dim, green); let vx = x + z(108.0); let mut kv = |cv: &mut Canvas, l: &str, h: f32| { Self::line(cv, p, x, y, w); cv.text(x, y + z(h / 2.0 + 4.6), l, MEDIUM, 12.0 * k, t.muted); let at = y; y += z(h); at };
        let at = kv(cv, "Status", 36.0); cv.icon(vx as f32 + 6.5 * k, at as f32 + 18.5 * k, icon(st.0), 13.0 * k, st.1, false); cv.text(vx + z(19.0), at + z(23.0), &st.2, REGULAR, 13.0 * k, t.fg);
        for (l0, key) in [("Path", "path"), ("Version", "version")] { if let Some(s) = v[key].as_str() { let s = if key == "path" { crate::view::hidden(a, s) } else { s.to_owned() }; let most = (((w - z(108.0)) as f32 / (7.2 * k)) as usize).max(8);
            // A long one goes on under itself, broken at a slash or a dash.
            let mut l: Vec<String> = vec![]; let mut s: Vec<char> = s.chars().collect(); while s.len() > most { let n = s[..most].iter().rposition(|c| matches!(c, '/' | '\\' | '-' | ' ')).map_or(most, |n| n + 1); l.push(s.drain(..n).collect()); } l.push(s.into_iter().collect());
            let at = kv(cv, l0, if l.len() > 1 { 13.0 + 14.0 * l.len() as f32 } else { 36.0 }); for (i, s) in l.iter().enumerate() { mono(cv, vx, at + if l.len() > 1 { z(17.6 + 14.0 * i as f32) } else { z(22.6) }, w - z(108.0), s, 12.0 * k, t.muted); } } }
        let u = &self.prov.usage[&g.id]; let mail = u["email"].as_str().filter(|m| !m.is_empty()).map(str::to_owned); let known = mail.is_some() || u["signedIn"] == true || u["windows"].as_array().is_some_and(|w| !w.is_empty()); let plan = u["plan"].as_str().map(str::trim).filter(|p| known && !p.is_empty()).map(|p| p[..1].to_uppercase() + &p[1..]);
        let can = v["path"].is_string() && on && (LOGIN.iter().any(|l| l.0 == g.id) || !g.source.is_empty());
        if known {
            let at = kv(cv, "Account", 36.0); let mut e = vx;
            if let Some(m) = mail { let blur = a.set["hideEmails"] == true && !self.prov.seen.contains(&g.id); let mw = (m.chars().count() as f32 * 7.2 * k) as i32; let b = Rect::new(vx - z(6.0), at + z(7.0), mw + z(12.0), z(22.0)); if a.set["hideEmails"] == true && self.hot(a, cv, p, b, Hot::Do("prov-mail", g.id.clone())) { cv.round(b, 6.0 * k, t.hover, 1.0, 4.0); } if blur { crate::view::veil(cv, Rect::new(vx, at + z(11.0), mw, z(14.0)), t.muted, k); } else { mono(cv, vx, at + z(22.6), mw + 4, &m, 12.0 * k, t.muted); } e += mw + z(12.0); }
            else { cv.icon(vx as f32 + 6.5 * k, at as f32 + 18.5 * k, icon("check-circle"), 13.0 * k, green, false); e += z(19.0) + cv.text(vx + z(19.0), at + z(23.0), "Signed in", REGULAR, 13.0 * k, t.fg) + z(8.0); }
            if let Some(l) = plan { let lw = cv.width(&l, MEDIUM, 11.0 * k); cv.round(Rect::new(e, at + z(9.0), lw + z(12.0), z(18.0)), 6.0 * k, t.hover, 1.0, 4.0); cv.text(e + z(6.0), at + z(21.8), &l, MEDIUM, 11.0 * k, t.muted); }
        } else if self.prov.usage_busy && v["path"].is_string() && on && matches!(g.id.as_str(), "claude" | "codex" | "antigravity") { let at = kv(cv, "Account", 36.0); cv.icon(vx as f32 + 6.5 * k, at as f32 + 18.5 * k, icon("circle-notch"), 13.0 * k, t.dim, false); cv.text(vx + z(19.0), at + z(23.0), "Checking…", REGULAR, 13.0 * k, t.dim); }
        else if can { let at = kv(cv, "Account", 43.0); let busy = self.prov.login; self.little(a, cv, p, vx, at + z(7.0), if busy { "Checking…" } else { "Sign in" }, if busy { "circle-notch" } else { "sign-in" }, false, Hot::Do("prov-login", g.id.clone())); }
        // What it is started with.
        let title = |cv: &mut Canvas, y: &mut i32, l: &str| { *y += z(24.0); Self::line(cv, p, x, *y, w); cv.text(x, *y + z(31.0), l, SEMIBOLD, 13.0 * k, t.fg); *y += z(40.5); }; title(cv, &mut y, "Runtime"); let side = w > z(520.0); let mut first = true;
        if g.source == "acp-registry" {
            let busy = self.prov.preparing == g.id; let l = if busy { self.prov.stage } else { "Prepare" }; let bw = Self::little_width(cv, p, l, "download-simple"); let info = [v["version"].as_str().map(|v| format!("v{v}")), v["distribution"].as_str().map(str::to_owned), v["state"].as_str().map(str::to_owned)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            cv.text(x, y + z(28.0), "ACP Registry", MEDIUM, 13.0 * k, t.fg); let n = Self::note(cv, p, x, y + z(38.0), w - bw - z(24.0), if info.is_empty() { "Registry agent" } else { &info }); self.little(a, cv, p, x + w - bw, y + z(14.0), l, if busy { "circle-notch" } else { "download-simple" }, false, Hot::Do(if busy { "" } else { "prov-ready" }, g.id.clone())); y += z(52.0) + n; Self::line(cv, p, x, y, w);
            cv.text(x, y + z(28.0), "Distribution", MEDIUM, 13.0 * k, t.fg); let n = Self::note(cv, p, x, y + z(38.0), w, "How the agent is installed and run."); let mut bx = x; let by = y + z(44.0) + n; for (d, l) in [("auto", "Auto"), ("binary", "Binary"), ("npx", "Npx"), ("uvx", "Uvx")] { bx += self.little(a, cv, p, bx, by, l, "", c["distribution"].as_str().unwrap_or("auto") == d, Hot::Do("prov-dist", d.into())) + z(6.0); } y = by + z(44.0); first = false;
        }
        let folder = FOLDER.iter().find(|f| f.0 == g.id); let (l, n, hint) = match g.source.as_str() { "local" => ("Command", "The ACP command to run: a path or a name on PATH. The launch arguments below are passed literally, with no shell expansion.", ""), "" => ("Binary path", "A command name or full path. Empty: found on PATH.", g.bin.as_str()), _ => ("Executable override", "Leave empty to use the ACP Registry distribution.", g.agent.as_str()) };
        for (id, l, n, hint) in [Some(("p:bin", l.to_owned(), n, hint)), folder.map(|f| ("p:dir", format!("{} path", f.1), "Leave empty for the default. Agents you start in a terminal use it too.", f.2))].into_iter().flatten() {
            if !first { Self::line(cv, p, x, y, w); } first = false; let iw = if side { ((w - z(24.0)) / 2).clamp(z(200.0), z(280.0)) } else { w }; let tw = if side { w - iw - z(24.0) } else { w }; let dy = if side { z(7.0) } else { 0 };
            cv.text(x, y + dy + z(28.6), &l, MEDIUM, 13.0 * k, t.fg); let n = Self::note(cv, p, x, y + dy + z(37.5), tw, n); let iy = if side { y + z(14.0) } else { y + z(43.5) + n }; self.input_as(a, cv, p, Rect::new(x + w - iw, iy, iw, z(34.0)), id, hint, false, 1); y = (iy + z(34.0)).max(y + dy + z(37.5) + n) + z(14.0);
        }
        // Lists: arguments, and variables of its environment.
        let head = |s: &mut Self, a: &mut App, cv: &mut Canvas, y: &mut i32, l: &str, n: &str, add: &str, act: &'static str| { let bw = Self::little_width(cv, p, add, "plus"); cv.text(x, *y + z(32.6), l, MEDIUM, 13.0 * k, t.fg); let n = Self::note(cv, p, x, *y + z(41.5), w - bw - z(24.0), n); s.little(a, cv, p, x + w - bw, *y + z(14.0), add, "plus", false, Hot::Do(act, String::new())); *y += z(41.5) + n; };
        Self::line(cv, p, x, y, w); head(self, a, cv, &mut y, "Launch arguments", "One literal argument per row, in launch order.", "Add argument", "arg-add");
        if self.prov.args > 0 { let n = self.prov.args as i32; let b = Rect::new(x, y + z(12.0), w, z(20.0) + n * z(34.0) + (n - 1) * z(6.0)); cv.round(b, 16.0 * k, mix(t.bg, t.fg, 0.045), 1.0, 4.0); cv.frame(b, 16.0 * k, k, t.line); for i in 0..n { let iy = b.y + z(10.0) + i * z(40.0); self.input_as(a, cv, p, Rect::new(b.x + z(10.0), iy, w - z(54.0), z(34.0)), &format!("p:arg{i}"), "--flag", false, 1); self.small(a, cv, p, Rect::new(b.x + w - z(36.0), iy + z(3.0), z(28.0), z(28.0)), "x", true, Hot::Do("arg-del", i.to_string())); } y = b.y + b.h; } y += z(14.0);
        title(cv, &mut y, "Environment"); head(self, a, cv, &mut y, "Variables", "API keys, base URLs and other settings for this CLI.", "Add variable", "env-add"); if !self.prov.vars.is_empty() { y += z(4.0); }
        for (i, secret) in self.prov.vars.clone().into_iter().enumerate() {
            let key = format!("p:key{i}"); let name = self.field(&key).trim().to_owned(); let bad = !name.is_empty() && !tv_core::secrets::is_env_name(&name); let e = if bad { z(23.3) } else { 0 }; let b = Rect::new(x, y + z(8.0), w, z(96.0) + e); cv.round(b, 16.0 * k, mix(t.bg, t.fg, 0.045), 1.0, 4.0); cv.frame(b, 16.0 * k, k, t.line); let n = w - z(54.0);
            self.input_as(a, cv, p, Rect::new(b.x + z(10.0), b.y + z(10.0), n, z(34.0)), &key, "VARIABLE_NAME", false, if bad { 3 } else { 1 }); self.small(a, cv, p, Rect::new(b.x + w - z(36.0), b.y + z(13.0), z(28.0), z(28.0)), "x", true, Hot::Do("env-del", i.to_string())); if bad { cv.text(b.x + z(10.0), b.y + z(62.0), "Use letters, digits and _, not starting with a digit", REGULAR, 11.5 * k, t.error); }
            self.input_as(a, cv, p, Rect::new(b.x + z(10.0), b.y + z(52.0) + e, n, z(34.0)), &format!("p:val{i}"), "value", false, if secret { 2 } else { 1 }); self.small(a, cv, p, Rect::new(b.x + w - z(36.0), b.y + z(55.0) + e, z(28.0), z(28.0)), if secret { "lock-simple" } else { "lock-simple-open" }, false, Hot::Do("env-lock", i.to_string())); y = b.y + b.h;
        }
        y += z(8.0); y += Self::note(cv, p, x, y, w, "Sensitive values are hidden here. All values are saved as plain text in ~/.terminalvibe/providers.json.") + z(14.0); Self::line(cv, p, x, y, w); y += z(13.0); y += Self::note(cv, p, x, y, w, "Changes apply to chats started after you save."); y + z(20.0)
    }

    // ── A new one ──
    fn rows_of(&self) -> Vec<Row> {
        let q = self.field("acp").trim().to_lowercase(); let has = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        self.listed().iter().filter(|g| !self.is_on(g) && g.source.is_empty() && !LISTED.contains(&g.id.as_str()) && (has(&g.name) || has(&g.id))).map(|g| Row::Own(g.id.clone())).chain(self.prov.add.iter().flat_map(|a| a.list.iter().flatten()).filter_map(|v| Some(Row::Listed(v["id"].as_str()?.into())))).chain([Row::Local]).collect()
    }
    fn entry(&self, id: &str) -> Value { self.prov.add.iter().flat_map(|a| a.list.iter().flatten()).find(|v| v["id"] == id).cloned().unwrap_or_default() }
    pub fn add_paint(&mut self, a: &mut App, cv: &mut Canvas, p: &Pen) {
        let rows = self.rows_of(); let known: HashSet<String> = all(&self.prov.config).into_iter().map(|g| g.id).collect(); let Some(mut d) = self.prov.add.take() else { return };
        if !d.sel.as_ref().is_some_and(|s| rows.contains(s)) { d.sel = rows.iter().find(|r| matches!(r, Row::Listed(i) if !known.contains(i))).or(rows.iter().find(|r| **r != Row::Local)).or(if d.busy { None } else { rows.first() }).cloned(); }
        let (z, k, t) = (|v| p.z(v), p.k, p.t.clone()); let (sw, sh) = a.size; cv.shade(Rect::new(0, 0, sw, sh), 0, 0.5); let w = z(720.0).min(sw - z(32.0)); let h = z(if d.sel == Some(Row::Local) { 580.0 } else { 480.0 }).max(z(640.0).min(sh - z(96.0)).min(z(214.0) + z(34.0) * rows.len() as i32)).min(sh - z(32.0));
        let r = Rect::new((sw - w) / 2, (sh - h) / 2, w, h); self.hot(a, cv, p, Rect::new(0, 0, sw, sh), Hot::Do("add-shut", String::new())); self.hot(a, cv, p, r, Hot::Do("", String::new()));  cv.round(r, 19.0 * k, t.bg, 1.0, 4.0);
        cv.text(r.x + z(17.0), r.y + z(34.4), "New provider", SEMIBOLD, 15.0 * k, t.fg); self.small(a, cv, p, Rect::new(r.x + w - z(41.0), r.y + z(15.0), z(28.0), z(28.0)), "x", false, Hot::Do("add-shut", String::new()));
        let bar = Rect::new(r.x + 1, r.y + z(49.0), w - 2, z(44.0)); cv.icon(r.x as f32 + 25.0 * k, bar.y as f32 + 21.5 * k, crate::app::SEARCH, 16.0 * k, t.dim, false); self.bare(a, cv, p, Rect::new(r.x + z(43.0), bar.y, w - z(60.0), z(43.0)), "acp", "Search providers and the ACP Registry"); Self::line(cv, p, bar.x, bar.y + bar.h - p.one(), bar.w);
        let mut y = bar.y + bar.h; let foot = r.y + h - z(42.0); let l = if d.error.is_empty() { if d.busy { "Searching the ACP Registry…" } else { "" } } else { &d.error }; if !l.is_empty() { y += z(8.0); for l in wrap(cv, l, w - z(34.0), 12.0 * k) { let l: String = l.into_iter().map(|w| w.0).collect(); cv.text(r.x + z(17.0), y + z(12.4), l.trim_end(), REGULAR, 12.0 * k, if d.error.is_empty() { t.muted } else { t.error }); y += z(16.0); } }
        let full = cv.clip; let side = if w < z(560.0) { w / 2 } else { z(300.0) }; let v = Rect::new(r.x + 1, y, w - side - 1, foot - y); cv.clip = v.cut(&full); let mut at = y + z(6.0) - d.top; let head = |cv: &mut Canvas, at: &mut i32, l: &str, first: bool| { *at += z(if first { 2.0 } else { 8.0 }); cv.text(r.x + z(17.0), *at + z(12.4), l, REGULAR, 12.0 * k, t.dim); *at += z(20.0); };
        let mut section = 0; if matches!(rows[0], Row::Own(_)) { head(cv, &mut at, "TerminalVibe providers", true); section = 1; }
        for i in &rows {
            if !matches!(i, Row::Own(_)) && section < 2 { head(cv, &mut at, "ACP Registry", section == 0); section = 2; if d.list.is_some() && !d.busy && !rows.iter().any(|r| matches!(r, Row::Listed(_))) { cv.text(r.x + z(17.0), at + z(20.4), "No agents match your search.", REGULAR, 12.0 * k, t.muted); at += z(34.0); } }
            let b = Rect::new(r.x + z(7.0), at, v.w - z(12.0), z(32.0)); at += z(34.0); let sel = d.sel.as_ref() == Some(i); if sel && std::mem::take(&mut d.moved) { let (up, down) = (v.y + z(6.0) - b.y, b.y + b.h + z(6.0) - v.y - v.h); if up > 0 { d.top = (d.top - up).max(0); a.again = true; } else if down > 0 { d.top += down; a.again = true; } } if b.y > v.y + v.h || b.y + b.h < v.y { continue; }
            let hot = self.hot(a, cv, p, b, Hot::Do("add-row", match i { Row::Own(i) | Row::Listed(i) => i.clone(), Row::Local => String::new() })); if sel || hot { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } let (name, id, bin) = self.look_of(i);
            if *i == Row::Local { cv.icon(b.x as f32 + 18.0 * k, b.y as f32 + 16.0 * k, icon("terminal-window"), 16.0 * k, t.muted, false); } else { Self::picture_in(cv, a, p, &bin, None, b.x + z(10.0), b.y + z(8.0), z(16.0), 0.0, true); if matches!(i, Row::Listed(_)) { self.icon_of(a, &bin); } }
            let id = if !self.prov.preparing.is_empty() && self.prov.preparing == id { "Preparing…".into() } else { id }; let iw = (id.chars().count() as f32 * 6.9 * k) as i32; mono(cv, b.x + b.w - z(10.0) - iw, b.y + z(20.2), iw + 4, &id, 11.5 * k, t.dim); cv.fit(b.x + z(36.0), b.y + z(20.6), b.w - iw - z(56.0), &name, MEDIUM, 13.0 * k, t.fg);
        }
        d.tall = (at + z(6.0) + d.top - v.y - v.h).max(0); if d.top > d.tall { d.top = d.tall; a.again = true; } cv.clip = full; cv.reel(v, d.top, 0, 0); p.bar(cv, v, d.top, d.tall);
        // What the chosen one is.
        let c = Rect::new(r.x + w - side, y, side - 1, foot - y); cv.fill(Rect { w: p.one(), ..c }, t.line); let (x, cw) = (c.x + z(17.0), c.w - z(33.0)); let mut at = y + z(16.0); cv.clip = c.cut(&full); let mut button = ("Add".to_owned(), false);
        if let Some(s) = d.sel.clone() {
            let (name, id, bin) = self.look_of(&s); if s == Row::Local { cv.icon(x as f32 + 16.0 * k, at as f32 + 16.0 * k, icon("terminal-window"), 24.0 * k, t.muted, false); } else { let n = if matches!(s, Row::Own(_)) { 24.0 } else { 32.0 }; Self::picture_in(cv, a, p, &bin, None, x + z((32.0 - n) / 2.0), at + z((32.0 - n) / 2.0), z(n), 0.0, true); }
            at += z(42.0); cv.fit(x, at + z(15.4), cw, &name, SEMIBOLD, 15.0 * k, t.fg); at += z(30.0); let para = |cv: &mut Canvas, x: i32, w: i32, at: &mut i32, l: &str, c: Rgb| { for l in wrap(cv, l, w, 12.0 * k) { let l: String = l.into_iter().map(|w| w.0).collect(); cv.text(x, *at + z(13.2), l.trim_end(), REGULAR, 12.0 * k, c); *at += z(18.0); } *at += z(10.0); };
            let meta = |cv: &mut Canvas, at: &mut i32, l: &str, v: &str| { if v.is_empty() { return; } cv.text(x, *at + z(19.0), l, REGULAR, 11.5 * k, t.dim); let most = ((cw - z(90.0)) as f32 / (7.2 * k)) as usize; let v: String = v.chars().take(most.max(4)).collect(); let vw = (v.chars().count() as f32 * 7.2 * k) as i32; mono(cv, x + cw - vw, *at + z(19.2), vw + 4, &v, 12.0 * k, t.fg); *at += z(31.0); Self::line(cv, p, x, *at - p.one(), cw); *at += z(10.0); };
            match &s {
                Row::Own(i) => { let g = all(&self.prov.config).into_iter().find(|g| g.id == *i).unwrap(); let green = crate::flow::success(&t); let st = self.state(&g, t.error, t.dim, green); cv.icon(x as f32 + 6.5 * k, at as f32 + 7.5 * k, icon(st.0), 13.0 * k, st.1, false); para(cv, x + z(19.0), cw - z(19.0), &mut at, &format!("{} — a TerminalVibe built-in provider.", st.2), t.muted); meta(cv, &mut at, "ID", &id); meta(cv, &mut at, "Binary", &g.bin); meta(cv, &mut at, "Source", "TerminalVibe built-in"); button = (format!("Activate {name}"), true); }
                Row::Listed(i) => {
                    let v = self.entry(i); let dist: Vec<&str> = v["distributions"].as_array().into_iter().flatten().filter_map(Value::as_str).collect(); let old = known.contains(i); let own = OWN.iter().any(|o| o.0 == *i); para(cv, x, cw, &mut at, v["description"].as_str().unwrap_or(i), t.muted); meta(cv, &mut at, "ID", i); meta(cv, &mut at, "Version", &v["version"].as_str().map_or(String::new(), |v| format!("v{v}"))); meta(cv, &mut at, "Distributions", &dist.join(" · ")); meta(cv, &mut at, "Source", "ACP Registry");
                    para(cv, x, cw, &mut at, if own { "Already a TerminalVibe provider — manage it in Settings › Providers." } else if old { "Already added — manage it in Settings › Providers." } else if dist.contains(&"binary") { "Downloads the binary for this platform and prepares it before the first chat." } else { "Runs through its package runner, which downloads it on the first chat." }, t.dim);
                    let busy = self.prov.preparing == *i; button = if busy { ("Adding…".into(), false) } else if old { (if own { "Built-in" } else { "Added" }.into(), false) } else { (format!("Add {name}"), self.prov.preparing.is_empty()) };
                }
                Row::Local => { para(cv, x, cw, &mut at, "Any ACP-compatible command that isn't in the registry. Arguments are passed literally, with no shell expansion.", t.muted); for (f, l, hint) in [("lcmd", "Command", "Path or name on PATH"), ("largs", "Arguments", "Space-separated"), ("lname", "Display name", "Optional")] { cv.text(x, at + z(12.4), l, REGULAR, 12.0 * k, t.muted); self.input_as(a, cv, p, Rect::new(x, at + z(22.0), cw, z(34.0)), f, hint, false, if f == "lname" { 0 } else { 1 }); at += z(66.0); } if !d.local.is_empty() { cv.text(x, at + z(12.0), &d.local, REGULAR, 12.0 * k, t.error); } button = ("Add local provider".into(), true); }
            }
        }
        cv.clip = full; let b = Rect::new(x, foot - z(44.0), cw, z(28.0)); if button.1 { let hot = self.hot(a, cv, p, b, Hot::Do("add", String::new())); cv.round(b, 14.0 * k, if hot { mix(t.accent, 0xffffff, 0.15) } else { t.accent }, 1.0, 4.0); } else { cv.round(b, 14.0 * k, mix(t.bg, t.accent, 0.5), 1.0, 4.0); } let lw = cv.width(&button.0, MEDIUM, 13.0 * k).min(cw - z(10.0)); cv.fit(b.x + (cw - lw) / 2, b.y + z(18.6), lw + 1, &button.0, MEDIUM, 13.0 * k, 0x0d1017);
        cv.clip = Rect::new(r.x, foot, w, r.y + h - foot).cut(&full); cv.round(r, 19.0 * k, mix(t.bg, t.fg, 0.045), 1.0, 4.0); cv.clip = full; Self::line(cv, p, r.x, foot, w); let base = foot + z(25.6);
        let mut right = r.x + w - z(17.0); for (key, l, act) in [("Esc", "Close", "add-shut"), ("↵", "Add", "add")] { let (lw, kw) = (cv.width(l, REGULAR, 12.0 * k), if key == "Esc" { z(31.8) } else { z(20.0) }); let q = Rect::new(right - lw - z(6.0) - kw, foot + z(11.0), kw, z(20.0)); if act != "add" || button.1 { self.hot(a, cv, p, Rect::new(q.x - z(4.0), foot + z(9.0), right - q.x + z(8.0), z(24.0)), Hot::Do(act, String::new())); } cv.text(right - lw, base, l, REGULAR, 12.0 * k, t.dim); cv.round(q, 6.0 * k, t.hover, 1.0, 4.0); cv.frame(q, 6.0 * k, k, t.border); if key == "Esc" { mono(cv, q.x + z(6.0), base - z(0.6), kw, key, 11.0 * k, t.muted); } else { mono(cv, q.x + z(6.6), base - z(0.6), kw, "↵", 11.0 * k, t.muted); } right = q.x - z(12.0); }
        cv.fit(r.x + z(17.0), base, right - r.x - z(24.0), "Registry agents are third-party code — review before adding.", REGULAR, 12.0 * k, t.dim); cv.frame(r, 19.0 * k, k, mix(t.bg, t.fg, 0.14)); d.rows = rows; if self.prov.add.is_none() { self.prov.add = Some(d); }
    }
    /// Name, id, and what its logo goes by.
    fn look_of(&self, r: &Row) -> (String, String, String) { match r { Row::Own(i) => { let o = OWN.iter().find(|o| o.0 == *i).unwrap(); (o.1.into(), i.clone(), o.2.into()) } Row::Listed(i) => { let v = self.entry(i); (v["name"].as_str().unwrap_or(i).into(), i.clone(), i.clone()) } Row::Local => ("Local ACP command".into(), "local".into(), String::new()) } }
    /// A logo newer than the ones we have comes from the registry.
    fn icon_of(&self, a: &mut App, id: &str) { if a.logos.has(id) { return; } let Some(u) = self.entry(id)["icon"].as_str().map(str::to_owned) else { return }; a.logos.learn(id, ""); let id = id.to_owned(); ask("acp-icon", move || json!([id, acp::icon(&u)])); }
    fn local(&mut self) {
        let t = |k: &str| self.field(k).trim().to_owned(); let (cmd, args) = (t("lcmd"), words(&t("largs"))); if cmd.is_empty() { self.prov.add.as_mut().unwrap().local = "Enter the command path or name.".into(); self.on = "lcmd".into(); return; }
        let base = cmd.rsplit(['/', '\\']).next().unwrap_or("").to_owned(); let base = [".exe", ".cmd", ".bat"].iter().find_map(|e| base.to_lowercase().ends_with(e).then(|| base[..base.len() - 4].to_owned())).unwrap_or(base); let name = Some(t("lname")).filter(|n| !n.is_empty()).unwrap_or(base.clone()); let free = [slug(&name), slug(&base), "local-acp".into()].into_iter().find(|s| !s.is_empty()).unwrap();
        let l = all(&self.prov.config); let id = (1..).map(|n| if n == 1 { free.clone() } else { format!("{free}-{n}") }).find(|i| !l.iter().any(|g| g.id == *i) && self.prov.config[i].is_null()).unwrap(); self.prov.config[&id] = json!({ "enabled": true, "source": "local", "name": name, "bin": cmd, "args": args }); self.shut(); self.prov.sel = id; self.form(); self.keep(true);
    }
    fn add_it(&mut self) {
        match self.prov.add.as_ref().and_then(|d| d.sel.clone()) {
            Some(Row::Own(i)) => { self.switch_on(&i, true); self.prov.sel = i; self.form(); if let Some(d) = &mut self.prov.add { d.sel = None; } } Some(Row::Local) => self.local(),
            Some(Row::Listed(i)) => { if self.prov.known && self.prov.preparing.is_empty() && !all(&self.prov.config).iter().any(|g| g.id == i) { let v = self.entry(&i); self.prov.config[&i] = json!({ "enabled": true, "source": "acp-registry", "agentId": i, "name": v["name"], "distribution": "auto" }); self.keep(false); self.prov.add.as_mut().unwrap().error.clear(); self.prepare(&i); } } None => {}
        }
    }
    fn switch_on(&mut self, id: &str, on: bool) { if !self.prov.known { return; } if !self.prov.config[id].is_object() { self.prov.config[id] = json!({}); } self.prov.config[id]["enabled"] = json!(on); self.keep(false); }
    pub fn prov_act(&mut self, a: &mut App, what: &str, v: String) -> bool {
        match what {
            "prov" => { if self.prov.due.is_some() { self.keep(false); } self.prov.sel = v; self.form(); } "prov-look" => self.prov_look(true), "prov-mail" => { if !self.prov.seen.remove(&v) { self.prov.seen.insert(v); } }
            "prov-on" => if let Some(g) = all(&self.prov.config).into_iter().find(|g| g.id == v) { let on = !self.is_on(&g); self.switch_on(&v, on); },
            "prov-new" => { self.shut(); self.prov.add = Some(Add { moved: true, ..Default::default() }); self.on = "acp".into(); self.look_for(String::new()); } "add-shut" => self.shut(), "add" => self.add_it(),
            "add-row" => { let r = if v.is_empty() { Row::Local } else if OWN.iter().any(|o| o.0 == v && !LISTED.contains(&o.0)) { Row::Own(v) } else { Row::Listed(v) }; self.on = if r == Row::Local { "lcmd" } else { "acp" }.into(); if let Some(d) = &mut self.prov.add { d.sel = Some(r); } }
            "prov-ready" => self.prepare(&v), "prov-dist" => { let id = self.prov.sel.clone(); self.prov.config[&id]["distribution"] = json!(v); self.keep(true); }
            "arg-add" => { let i = self.prov.args; self.prov.args += 1; self.set_form(format!("p:arg{i}"), ""); self.on = format!("p:arg{i}"); } "env-add" => { let i = self.prov.vars.len(); self.prov.vars.push(false); self.set_form(format!("p:key{i}"), ""); self.set_form(format!("p:val{i}"), ""); self.on = format!("p:key{i}"); }
            "arg-del" => { let i: usize = v.parse().unwrap_or(0); for j in i + 1..self.prov.args { let t = self.field(&format!("p:arg{j}")).to_owned(); self.set_form(format!("p:arg{}", j - 1), &t); } self.prov.args = self.prov.args.saturating_sub(1); self.on = "find".into(); self.formed(false); }
            "env-del" => { let i: usize = v.parse().unwrap_or(0); for j in i + 1..self.prov.vars.len() { for f in ["key", "val"] { let t = self.field(&format!("p:{f}{j}")).to_owned(); self.set_form(format!("p:{f}{}", j - 1), &t); } } if i < self.prov.vars.len() { self.prov.vars.remove(i); } self.on = "find".into(); self.formed(false); }
            "env-lock" => { if let Some(s) = v.parse::<usize>().ok().and_then(|i| self.prov.vars.get_mut(i)) { *s = !*s; } self.formed(false); }
            "prov-login" => return self.login(a, &v),
            _ => {}
        }
        true
    }
    /// The agent's own way to sign in, in a terminal of its own. Returns whether the settings stay open.
    fn login(&mut self, a: &mut App, id: &str) -> bool {
        let Some(g) = all(&self.prov.config).into_iter().find(|g| g.id == id) else { return true };
        if let Some(l) = LOGIN.iter().find(|l| l.0 == id) { let bin = self.found(&g)["path"].as_str().unwrap_or(&g.bin).to_owned(); a.sign_in(&g.name, &bin, &l.1.iter().map(|s| s.to_string()).collect::<Vec<_>>()); return false; }
        if self.prov.login { return true; } self.prov.login = true; let (mut c, name) = (self.prov.config[id].clone(), g.name); c["agentId"] = json!(g.agent); ask("prov-login", move || json!([name, acp::login(&c, &util::env())])); true
    }
    /// Keys of the window for a new one. False: it isn't there.
    pub fn add_key(&mut self, up: bool, enter: bool) -> bool {
        if self.prov.add.is_none() { return false; } if enter { self.add_it(); return true; } if self.on != "acp" { return true; }
        let d = self.prov.add.as_mut().unwrap(); let n = d.rows.len(); if n == 0 { return true; } let i = d.rows.iter().position(|r| Some(r) == d.sel.as_ref()).map_or(if up { n - 1 } else { 0 }, |i| (i + if up { n - 1 } else { 1 }) % n); d.sel = Some(d.rows[i].clone()); d.moved = true; true
    }
    pub fn add_shut(&mut self) -> bool { let was = self.prov.add.is_some(); if was { self.shut(); } was }
    pub fn add_wheel(&mut self, by: i32) -> bool { let Some(d) = &mut self.prov.add else { return false }; d.top = (d.top - by).clamp(0, d.tall); true }
    pub fn arg_enter(&mut self) -> bool { let is = self.on.starts_with("p:arg"); if is { let i = self.prov.args; self.prov.args += 1; self.set_form(format!("p:arg{i}"), ""); self.on = format!("p:arg{i}"); } is }
}
impl App {
    /// A new terminal that starts by running something.
    pub fn run_in_tab(&mut self, label: &str, cmd: String, enter: bool) { self.add_tab_as(None, Some(label), Some(if enter { cmd + "\r" } else { cmd })); }
    pub fn sign_in(&mut self, name: &str, bin: &str, args: &[String]) {
        let shell = self.set["defaultShell"].as_str().unwrap_or("").to_owned(); let q = crate::app::quoted(bin, &shell, false); let power = cfg!(windows) && q != bin && !shell.starts_with("wsl:") && !matches!(shell.as_str(), "cmd" | "git-bash") && !shells::standard().to_string_lossy().to_lowercase().ends_with("cmd.exe");
        let l: Vec<String> = [if power { format!("& {q}") } else { q }].into_iter().chain(args.iter().map(|a| crate::app::quoted(a, &shell, false))).collect(); self.run_in_tab(&format!("{name} sign-in"), l.join(" "), true);
    }
}
