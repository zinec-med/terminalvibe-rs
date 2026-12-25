//! Token use and what it would cost at API prices, from the agents' own transcripts (the Usage window).
use crate::sys::libc;
use crate::transcript::{f, mtime, num, text, time, truthy};
use crate::util::*;
use crate::{config, git, net, threads};
use memchr::memmem;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

// ── Prices, $ per million tokens ──
const PRICE_URL: &str = "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";
const DAY: f64 = 864e5;
const M: f64 = 1e6;
/// cw5, cw1: cache writes kept for 5 minutes and for an hour.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rate { input: f64, output: f64, read: f64, cw5: f64, cw1: f64 }
/// `long`: the rates of a call whose prompt is over that many tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Price { rate: Rate, long: Option<(f64, Rate)> }
const fn tier(input: f64, output: f64, read: f64) -> Rate { Rate { input, output, read, cw5: input * 1.25, cw1: input * 2.0 } }
/// Used when the live list can't be had. A model in neither is counted and left without a price, never guessed.
fn built_in(m: &str) -> Option<Price> {
    type Row = (&'static str, f64, f64, f64, Option<(f64, f64, f64, f64)>);
    const T: [Row; 14] = [
        (r"^claude-(fable|mythos)-5-2", 8.0, 40.0, 0.2, None), (r"^claude-(fable|mythos)-5", 10.0, 50.0, 1.0, None),
        (r"^claude-opus-5-5", 4.0, 20.0, 0.2, None), (r"^claude-opus-(5|4-[5-8])\b", 5.0, 25.0, 0.5, None), (r"^claude-opus-4", 15.0, 75.0, 1.5, None),
        (r"^claude-sonnet-5-5", 2.0, 10.0, 0.1, None), (r"^claude-sonnet-5\b", 2.0, 10.0, 0.2, None), (r"^claude-sonnet-4", 3.0, 15.0, 0.3, None),
        (r"^claude-haiku-5-5", 0.1, 0.5, 0.01, Some((100000.0, 0.5, 2.5, 0.05))), (r"^claude-haiku-4-5", 1.0, 5.0, 0.1, None),
        (r"^gpt-6(\.\d+)?-sol\b", 2.0, 10.0, 0.1, Some((272000.0, 4.0, 15.0, 0.2))), (r"^gpt-5\.6-luna\b", 0.2, 1.2, 0.02, Some((272000.0, 0.4, 1.8, 0.04))),
        (r"^gemini-4-neon\b", 3.0, 15.0, 0.15, None), (r"^gemini-3\.8-flash\b", 0.75, 3.75, 0.075, None),
    ];
    static R: LazyLock<Vec<(regex::Regex, Price)>> = LazyLock::new(|| T.iter().map(|t| (regex::Regex::new(t.0).unwrap(), Price { rate: tier(t.1, t.2, t.3), long: t.4.map(|l| (l.0, tier(l.1, l.2, l.3))) })).collect());
    R.iter().find(|r| r.0.is_match(m)).map(|r| r.1)
}
/// One entry of LiteLLM's list (dollars per token).
fn from_litellm(e: &Value) -> Option<Price> {
    let rates = |s: &str, base: Option<Rate>| {
        let g = |k: &str| e[format!("{k}{s}")].as_f64().filter(|v| *v >= 0.0).map(|v| format!("{:.11e}", v * M).parse::<f64>().unwrap());
        let input = g("input_cost_per_token")?;
        let output = g("output_cost_per_token").or(base.map(|b| b.output))?;
        Some(Rate { input, output, read: g("cache_read_input_token_cost").unwrap_or(base.map_or(input, |b| b.read)), cw5: g("cache_creation_input_token_cost").unwrap_or(input * 1.25), cw1: g("cache_creation_input_token_cost_above_1hr").unwrap_or(input * 2.0) })
    };
    let rate = rates("", None)?;
    let at = e.as_object()?.keys().filter_map(|k| k.strip_prefix("input_cost_per_token_above_")?.strip_suffix("k_tokens")?.parse::<u32>().ok()).min();
    Some(Price { rate, long: at.and_then(|at| Some((at as f64 * 1000.0, rates(&format!("_above_{at}k_tokens"), Some(rate))?))) })
}
fn rate_json(r: &Rate) -> Map<String, Value> { [("input", r.input), ("output", r.output), ("cacheRead", r.read), ("cw5", r.cw5), ("cw1", r.cw1)].into_iter().map(|(k, v)| (k.into(), num(v))).collect() }
fn price_json(p: &Price) -> Value { let mut o = rate_json(&p.rate); o.insert("long".into(), p.long.map_or(Value::Null, |(at, r)| { let mut l = rate_json(&r); l.insert("at".into(), num(at)); l.into() })); o.into() }
fn price_of_json(v: &Value) -> Option<Price> { let r = |v: &Value| Some(Rate { input: v["input"].as_f64()?, output: v["output"].as_f64()?, read: v["cacheRead"].as_f64()?, cw5: v["cw5"].as_f64()?, cw1: v["cw1"].as_f64()? }); Some(Price { rate: r(v)?, long: r(&v["long"]).map(|l| (f(&v["long"]["at"]), l)) }) }
#[derive(Default)]
struct Prices { live: Option<HashMap<String, Price>>, at: f64, tried: f64 }
impl Prices {
    /// The list under a day old as it is, else fetched; offline, the kept one however old. Only when the Usage window
    /// asks, and the request says nothing about the user.
    fn load(&mut self, file: &Path, now: f64, fetch: impl FnOnce() -> Option<Value>) {
        if self.live.is_none() {
            if let Some(c) = config::read_json(file) { if let Some(p) = c["prices"].as_object() { self.live = Some(p.iter().filter_map(|(k, v)| Some((k.clone(), price_of_json(v)?))).collect()); self.at = f(&c["fetchedAt"]); } }
        }
        if (self.live.is_some() && now - self.at < DAY) || now - self.tried < 36e5 { return; }
        self.tried = now;
        // Only the agents' model families are kept: a small file.
        let Some(Value::Object(l)) = fetch() else { return };
        let l: Vec<(String, Price)> = l.iter().filter(|(k, _)| re!(r"^(gemini/)?(claude|gpt|o\d|codex|gemini)").is_match(k)).filter_map(|(k, v)| Some((k.clone(), from_litellm(v)?))).collect();
        if !l.iter().any(|x| x.0.starts_with("claude-")) { return; }
        config::write_text(file, &json!({ "fetchedAt": num(now), "source": PRICE_URL, "prices": l.iter().map(|(k, p)| (k.clone(), price_json(p))).collect::<Map<_, _>>() }).to_string());
        self.live = Some(l.into_iter().collect());
        self.at = now;
    }
    fn of(&self, m: &str) -> Option<Price> {
        // Gemini's plain ids are Vertex's rates: Google AI Studio's first, as the CLI bills.
        let live = self.live.as_ref().and_then(|l| m.starts_with("gemini").then(|| l.get(&format!("gemini/{m}"))).flatten().or_else(|| l.get(m)));
        live.copied().or_else(|| built_in(m))
    }
}

// ── Records ──
#[derive(Clone, Debug, Default)]
struct Rec { key: u128, ts: f64, session: Arc<str>, model: Arc<str>, input: f64, read: f64, cw5: f64, cw1: f64, output: f64, cost: Option<f64>, provider: &'static str }
impl Rec {
    fn tokens(&self) -> f64 { self.input + self.read + self.cw5 + self.cw1 + self.output }
    /// [input, cache read, cache write, output, saved by the cache]. A cost the agent wrote down itself is the total;
    /// for a model without a price its split takes the usual 1 : 5 : 0.1.
    fn cost(&self, price: Option<Price>) -> Option<[f64; 5]> {
        let p = price.or(self.cost.map(|_| Price { rate: tier(1.0, 5.0, 0.1), long: None }))?;
        let t = p.long.filter(|l| self.input + self.read + self.cw5 + self.cw1 > l.0).map_or(p.rate, |l| l.1);
        let c = [self.input * t.input / M, self.read * t.read / M, (self.cw5 * t.cw5 + self.cw1 * t.cw1) / M, self.output * t.output / M, self.read * (t.input - t.read) / M];
        let Some(own) = self.cost else { return Some(c) };
        let sum = c[0] + c[1] + c[2] + c[3];
        Some(c.map(|v| v * (own / if sum == 0.0 { 1.0 } else { sum })))
    }
}
/// Two hashes of a record's name: a session resumed or forked has copies of the same lines in several files.
fn key(k: &str) -> u128 { use std::hash::{Hash, Hasher}; let h = |s: u8| { let mut h = std::hash::DefaultHasher::new(); (s, k).hash(&mut h); h.finish() as u128 }; h(0) << 64 | h(1) }
/// "claude-opus-5-5[1m]", "claude-sonnet-4-5-20250929", "gemini-4-neon-high" -> the id that has a price.
fn norm(m: &str) -> String {
    let m = if m.is_empty() { "unknown" } else { m };
    let m = m.strip_suffix(']').and_then(|b| Some(&b[..b.find('[')?])).unwrap_or(m);
    let m = m.rsplit_once('-').filter(|x| x.1.len() == 8 && x.1.bytes().all(|c| c.is_ascii_digit())).map_or(m, |x| x.0);
    m.rsplit_once('-').filter(|x| ["minimal", "low", "medium", "high", "xhigh", "max"].contains(&x.1)).map_or(m, |x| x.0).into()
}
#[derive(Default)]
struct Names(HashMap<String, Arc<str>>);
impl Names { fn get(&mut self, s: &str) -> Arc<str> { if let Some(x) = self.0.get(s) { return x.clone(); } let a: Arc<str> = s.into(); self.0.insert(s.into(), a.clone()); a } }
fn n(v: &Option<&RawValue>) -> f64 { v.and_then(|v| v.get().parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0) }
fn stem(p: &Path) -> String { p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() }
/// The lines with this word in them, without looking at each line on its own.
fn lines_with<'a>(b: &'a [u8], word: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
    let find = memmem::Finder::new(word);
    let mut at = 0;
    std::iter::from_fn(move || {
        let hit = at + find.find(b.get(at..)?)?;
        let start = memchr::memrchr(b'\n', &b[at..hit]).map_or(at, |i| at + i + 1);
        let end = memchr::memchr(b'\n', &b[hit..]).map_or(b.len(), |i| hit + i);
        at = end + 1;
        Some(&b[start..end])
    })
}
type Text<'a> = Option<Cow<'a, str>>;
fn parse_claude(b: &[u8], file: &Path) -> Vec<Rec> {
    #[derive(Deserialize)] struct Row<'a> { #[serde(borrow, rename = "type")] kind: Text<'a>, #[serde(borrow)] timestamp: Text<'a>, #[serde(borrow, rename = "sessionId")] session: Text<'a>, #[serde(borrow, rename = "requestId")] request: Text<'a>, #[serde(borrow)] message: Option<Msg<'a>> }
    #[derive(Deserialize)] struct Msg<'a> { #[serde(borrow)] id: Text<'a>, #[serde(borrow)] model: Text<'a>, #[serde(borrow)] usage: Option<Use<'a>> }
    #[derive(Deserialize)] struct Use<'a> { #[serde(borrow)] input_tokens: Option<&'a RawValue>, #[serde(borrow)] cache_read_input_tokens: Option<&'a RawValue>, #[serde(borrow)] cache_creation_input_tokens: Option<&'a RawValue>, #[serde(borrow)] output_tokens: Option<&'a RawValue>, #[serde(borrow)] cache_creation: Option<Kept<'a>> }
    #[derive(Deserialize)] struct Kept<'a> { #[serde(borrow)] ephemeral_1h_input_tokens: Option<&'a RawValue> }
    let (mut names, assistant, mut out) = (Names::default(), memmem::Finder::new("\"assistant\""), Vec::<Rec>::new());
    for l in lines_with(b, b"\"usage\"").filter(|l| assistant.find(l).is_some()) {
        let Ok(r) = serde_json::from_slice::<Row>(l) else { continue };
        let Some((m, u)) = r.message.as_ref().and_then(|m| Some((m, m.usage.as_ref()?))) else { continue };
        if r.kind.as_deref() != Some("assistant") || m.model.as_deref() == Some("<synthetic>") { continue; }
        let Some(ts) = r.timestamp.as_deref().and_then(time) else { continue };
        let cw = n(&u.cache_creation_input_tokens);
        let cw1 = cw.min(u.cache_creation.as_ref().map_or(0.0, |k| n(&k.ephemeral_1h_input_tokens)));
        // One answer is written once per part, each with the same use: one record per message and request.
        let id = m.id.as_deref().unwrap_or("");
        let mut k = format!("c:{id}:{}", r.request.as_deref().unwrap_or(""));
        if id.is_empty() { k += &format!(":{}:{ts}", file.display()); }
        let rec = Rec { key: key(&k), ts, session: names.get(&r.session.as_deref().map_or_else(|| stem(file), Into::into)), model: names.get(&norm(m.model.as_deref().unwrap_or(""))),
            input: n(&u.input_tokens), read: n(&u.cache_read_input_tokens), cw5: cw - cw1, cw1, output: n(&u.output_tokens), cost: None, provider: "claude" };
        match out.last_mut() { Some(p) if p.key == rec.key => *p = rec, _ => out.push(rec) }
    }
    out
}
/// Codex writes running totals: each event adds what they grew by. Cached tokens are inside its input_tokens.
fn parse_codex(b: &[u8], file: &Path) -> Vec<Rec> {
    let (mut names, mut out) = (Names::default(), vec![]);
    let (mut model, mut session, mut prev) = ("unknown".to_owned(), String::new(), Value::Null);
    static WANT: LazyLock<regex::bytes::Regex> = LazyLock::new(|| regex::bytes::Regex::new("token_count|turn_context|session_meta").unwrap());
    for l in b.split(|c| *c == b'\n').filter(|l| WANT.is_match(l)) {
        #[derive(Deserialize)] struct Row<'a> { #[serde(borrow, rename = "type")] kind: Text<'a>, #[serde(borrow)] timestamp: Text<'a>, #[serde(borrow)] payload: Option<&'a RawValue> }
        #[derive(Deserialize)] struct Kind<'a> { #[serde(borrow, rename = "type")] kind: Text<'a> }
        let Ok(r) = serde_json::from_slice::<Row>(l) else { continue };
        let Some(raw) = r.payload.map(RawValue::get) else { continue };
        let kind = r.kind.as_deref().unwrap_or("");
        if !matches!(kind, "session_meta" | "turn_context") && serde_json::from_str::<Kind>(raw).ok().and_then(|k| k.kind).as_deref() != Some("token_count") { continue; } // an answer that has the word in it
        let p: Value = serde_json::from_str(raw).unwrap_or_default();
        if kind == "session_meta" { if let Some(i) = p["id"].as_str().filter(|i| !i.is_empty()) { session = i.into(); } continue; }
        if kind == "turn_context" { if let Some(m) = [&p["model"], &p["collaboration_mode"]["settings"]["model"]].into_iter().find(|m| truthy(m)) { model = norm(&text(m)); } continue; }
        let t = &p["info"]["total_token_usage"];
        if !truthy(t) { continue; }
        let g = |v: &Value, k: &str| f(&v[k]).max(0.0);
        // Totals that went down start again from this event's own call.
        let grown = !prev.is_null() && g(t, "total_tokens") >= g(&prev, "total_tokens");
        let last = if truthy(&p["info"]["last_token_usage"]) { &p["info"]["last_token_usage"] } else { t };
        let d = |k: &str| if grown { g(t, k) - g(&prev, k) } else { g(last, k) };
        let (input, output, read, cw5) = (d("input_tokens"), d("output_tokens"), d("cached_input_tokens"), d("cache_write_input_tokens"));
        prev = t.clone();
        let at = r.timestamp.as_deref().unwrap_or("");
        let Some(ts) = time(at).filter(|_| input != 0.0 || output != 0.0) else { continue };
        let own = if session.is_empty() { stem(file) } else { session.clone() };
        out.push(Rec { key: key(&format!("x:{at}:{}:{}", g(&prev, "total_tokens"), g(&prev, "input_tokens"))), ts, session: names.get(&own), model: names.get(&model), input: (input - read - cw5).max(0.0), read, cw5, cw1: 0.0, output, cost: None, provider: "codex" });
    }
    out
}
fn parse_agy(b: &[u8], file: &Path) -> Vec<Rec> {
    let session: Arc<str> = file.ancestors().nth(3).and_then(|p| p.file_name()).map(|n| n.to_string_lossy()).unwrap_or_default().into();
    let mut names = Names::default();
    lines_with(b, b"\"input_tokens\"").filter_map(|l| {
        let o: Value = serde_json::from_slice(l).ok()?;
        let ts = time(o["created_at"].as_str()?).filter(|_| truthy(&o["model"]))?;
        let g = |k: &str| f(&o[k]).max(0.0);
        Some(Rec { key: key(&format!("a:{session}:{}", text(&o["step_index"]))), ts, session: session.clone(), model: names.get(&norm(&text(&o["model"]))), input: g("input_tokens"), read: g("cache_read_tokens"), output: g("output_tokens"), provider: "antigravity", ..Default::default() })
    }).collect()
}
/// OpenCode's database: 1.x keeps messages in `message`, 2.x in `session_message`, with copies of the older ones.
fn read_opencode(file: &Path, since: f64) -> rusqlite::Result<Vec<Rec>> {
    let db = rusqlite::Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    db.busy_timeout(Duration::from_secs(2))?;
    let tables = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name IN ('message', 'session_message')")?.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    let (mut names, mut out) = (Names::default(), vec![]);
    for t in tables {
        let mut q = db.prepare(&format!("SELECT session_id, json_extract(data, '$.tokens', '$.cost', '$.time.created', '$.model.id', '$.modelID', '$.model.providerID', '$.providerID') FROM {t} WHERE time_created >= ?"))?;
        let mut rows = q.query([since as i64])?;
        while let Some(r) = rows.next()? {
            let Ok(d) = serde_json::from_str::<Value>(&r.get::<_, String>(1)?) else { continue };
            let g = |v: &Value| f(v).max(0.0);
            let (input, read, cw5, output, ts) = (g(&d[0]["input"]), g(&d[0]["cache"]["read"]), g(&d[0]["cache"]["write"]), g(&d[0]["output"]) + g(&d[0]["reasoning"]), f(&d[2]));
            if ts == 0.0 || input + read + cw5 + output == 0.0 { continue; }
            let any = |a: usize, b: usize| if truthy(&d[a]) { text(&d[a]) } else { text(&d[b]) };
            // Named by time and tokens: a forked session copies messages under new ids. A cost of 0 is real for
            // OpenCode's own free models; elsewhere it means a subscription or no known price.
            let model = any(3, 4);
            let cost = d[1].as_f64().filter(|c| *c > 0.0 || (*c == 0.0 && any(5, 6) == "opencode"));
            out.push(Rec { key: key(&format!("o:{ts}:{input}:{read}:{output}")), ts, session: names.get(&r.get::<_, String>(0)?), model: names.get(if model.is_empty() { "unknown" } else { &model }), input, read, cw5, cw1: 0.0, output, cost, provider: "opencode" });
        }
    }
    Ok(out)
}

// ── The scan ──
struct Source { file: PathBuf, kind: &'static str, at: f64, size: u64 }
fn jsonl(dir: &Path, since: f64, kind: &'static str, depth: u8, out: &mut Vec<Source>) {
    let mut l: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    l.sort_by_key(|e| e.file_name());
    for e in l {
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() { if depth < 8 { jsonl(&e.path(), since, kind, depth + 1, out); } }
        else if t.is_file() && e.file_name().to_string_lossy().ends_with(".jsonl") { if let Ok(m) = e.metadata() { if mtime(&m) >= since { out.push(Source { file: e.path(), kind, at: mtime(&m), size: m.len() }); } } }
    }
}
fn sources(since: f64) -> Vec<Source> {
    let mut out = vec![];
    jsonl(&crate::context::claude_dir().join("projects"), since, "claude", 0, &mut out);
    let codex = env_var("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex"));
    for d in ["sessions", "archived_sessions"] { jsonl(&codex.join(d), since, "codex", 0, &mut out); }
    for e in std::fs::read_dir(home().join(".gemini/antigravity-cli/brain")).into_iter().flatten().flatten() {
        // The same steps are written to both: one is read.
        let l = e.path().join(".system_generated/logs");
        if let Some((file, m)) = ["transcript_full.jsonl", "transcript.jsonl"].iter().find_map(|n| { let p = l.join(n); let m = p.metadata().ok()?; Some((p, m)) }) { if mtime(&m) >= since { out.push(Source { file, kind: "antigravity", at: mtime(&m), size: m.len() }); } }
    }
    let db = threads::opencode_db();
    if let Ok(m) = db.metadata() {
        let wal = PathBuf::from(format!("{}-wal", db.display())).metadata().ok(); // new messages reach this file first
        let at = mtime(&m).max(wal.as_ref().map_or(0.0, mtime));
        if at >= since { out.push(Source { file: db, kind: "opencode", at, size: m.len() + wal.map_or(0, |w| w.len()) }); }
    }
    out
}
type Files = HashMap<PathBuf, (f64, u64, Arc<Vec<Rec>>)>;
/// Every record of the last 90 days, once. A file is read again only when it changed.
fn collect(seen: &mut Files, now: f64) -> Vec<Rec> {
    let since = now - 91.0 * DAY;
    let list = sources(since);
    let got = git::par(&list, std::thread::available_parallelism().map_or(4, |n| n.get()).min(8), |s| {
        if let Some(x) = seen.get(&s.file).filter(|x| x.0 == s.at && x.1 == s.size) { return x.2.clone(); }
        if s.kind == "opencode" { return Arc::new(read_opencode(&s.file, since).unwrap_or_else(|e| { eprintln!("[usage] opencode {e}"); vec![] })); }
        let b = std::fs::read(&s.file).unwrap_or_default();
        Arc::new(match s.kind { "claude" => parse_claude(&b, &s.file), "codex" => parse_codex(&b, &s.file), _ => parse_agy(&b, &s.file) })
    });
    *seen = list.into_iter().zip(&got).map(|(s, r)| (s.file, (s.at, s.size, r.clone()))).collect();
    let (mut out, mut at): (Vec<Rec>, HashMap<u128, usize>) = Default::default();
    for r in got.iter().flat_map(|l| l.iter()).filter(|r| r.ts >= since) { match at.entry(r.key) { std::collections::hash_map::Entry::Occupied(i) => out[*i.get()] = r.clone(), std::collections::hash_map::Entry::Vacant(v) => { v.insert(out.len()); out.push(r.clone()); } } }
    out
}

// ── One view of it ──
fn local(ms: f64) -> libc::tm { let t = (ms / 1000.0).floor() as libc::time_t; unsafe { let mut o = std::mem::zeroed(); libc::localtime_r(&t, &mut o); o } }
/// Now, as a file's name can have it: 20260131-235959.
pub fn stamp() -> String { let t = local(crate::util::now_ms() as f64); format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec) }
fn day_of(ms: f64) -> i32 { let t = local(ms); (t.tm_year + 1900) * 10000 + (t.tm_mon + 1) * 100 + t.tm_mday }
fn start_of_day(ms: f64) -> f64 { let mut t = local(ms); (t.tm_hour, t.tm_min, t.tm_sec, t.tm_isdst) = (0, 0, 0, -1); (unsafe { libc::mktime(&mut t) }) as f64 * 1000.0 }
/// The numbers of the last 24 hours or some days, of one environment and one provider or all.
fn summarize(recs: &[Rec], view: &Value, prices: &Prices, now: f64) -> Map<String, Value> {
    #[derive(Default)] struct Sum { tokens: f64, cost: f64, sessions: HashSet<usize>, priced: bool }
    let hourly = view["range"] == "24h";
    let days = if hourly { 1.0 } else { Some(f(&view["range"])).filter(|d| *d != 0.0).or_else(|| view["range"].as_str()?.parse().ok()).unwrap_or(30.0).clamp(1.0, 90.0) };
    let from = if hourly { now - DAY } else { start_of_day(now) - (days - 1.0) * DAY };
    let (step, first) = if hourly { (36e5, (from / 36e5).floor() * 36e5) } else { (DAY, from) };
    let only = |k: &str| view[k].as_str().filter(|v| *v != "all" && !v.is_empty());
    let (env, provider) = (only("env"), only("provider"));
    let mut buckets: Vec<(f64, Vec<(&str, f64, f64)>)> = vec![];
    let mut t = first;
    while t <= now { buckets.push((t, vec![])); t += step; }
    let by_day: HashMap<i32, usize> = buckets.iter().enumerate().map(|(i, b)| (day_of(b.0), i)).collect(); // a change of clock makes a day 23 or 25 hours
    // tokens, input, cache read, cache write, output, cost, then the cost of each and the savings
    let (mut tot, mut ids): ([f64; 11], HashMap<(&str, &str), usize>) = Default::default();
    let mut providers: Vec<(&str, Sum)> = vec![];
    let mut models: Vec<((&str, &str), Sum)> = vec![];
    let mut dates: Vec<(i32, Sum)> = vec![];
    let mut unpriced: Vec<&str> = vec![];
    let mut known: HashMap<&str, Option<Price>> = HashMap::new();
    fn at<'a, K: PartialEq>(l: &'a mut Vec<(K, Sum)>, k: K) -> &'a mut Sum { let i = l.iter().position(|x| x.0 == k).unwrap_or_else(|| { l.push((k, Sum::default())); l.len() - 1 }); &mut l[i].1 }
    for r in recs {
        if r.ts < from || r.ts > now || env.is_some_and(|e| e != "local") || provider.is_some_and(|p| p != r.provider) { continue; }
        let (tokens, c) = (r.tokens(), r.cost(*known.entry(&r.model).or_insert_with(|| prices.of(&r.model))));
        let cost = c.map_or(0.0, |c| c[0] + c[1] + c[2] + c[3]);
        if c.is_none() && !unpriced.contains(&&*r.model) { unpriced.push(&r.model); }
        for (t, v) in tot.iter_mut().zip([tokens, r.input, r.read, r.cw5 + r.cw1, r.output, cost].into_iter().chain(c.unwrap_or_default())) { *t += v; }
        let n = ids.len();
        let sid = *ids.entry((r.provider, &r.session)).or_insert(n);
        let day = day_of(r.ts);
        for (i, s) in [at(&mut providers, r.provider), at(&mut dates, day), at(&mut models, (r.provider, &r.model))].into_iter().enumerate() {
            s.tokens += tokens; s.cost += cost;
            if i < 2 { s.sessions.insert(sid); } else if s.tokens == tokens { s.priced = c.is_some(); }
        }
        let i = if hourly { Some(((r.ts - first) / step) as usize) } else { by_day.get(&day).copied() };
        if let Some(b) = i.and_then(|i| buckets.get_mut(i)) { match b.1.iter_mut().find(|p| p.0 == r.provider) { Some(p) => { p.1 += tokens; p.2 += cost; } None => b.1.push((r.provider, tokens, cost)) } }
    }
    let round = |x: f64| num((x * 1e6 + 0.5).floor() / 1e6);
    providers.sort_by(|a, b| b.1.cost.total_cmp(&a.1.cost).then(b.1.tokens.total_cmp(&a.1.tokens)));
    dates.sort_by_key(|d| std::cmp::Reverse(d.0));
    let mut totals: Map<String, Value> = ["tokens", "input", "cacheRead", "cacheWrite", "output", "cost", "costInput", "costCacheRead", "costCacheWrite", "costOutput", "savings"].iter().zip(tot).map(|(k, v)| (k.to_string(), num(v))).collect();
    totals.insert("sessions".into(), ids.len().into());
    let o = json!({
        "range": if hourly { json!("24h") } else { num(days) }, "hourly": hourly, "totals": totals,
        "providers": providers.iter().map(|(id, s)| json!({ "id": id, "tokens": num(s.tokens), "cost": round(s.cost), "sessions": s.sessions.len() })).collect::<Vec<_>>(),
        "models": models.iter().map(|((p, m), s)| json!({ "model": m, "provider": p, "tokens": num(s.tokens), "cost": round(s.cost), "priced": s.priced })).collect::<Vec<_>>(),
        "days": dates.iter().map(|(d, s)| json!({ "day": format!("{}-{:02}-{:02}", d / 10000, d / 100 % 100, d % 100), "tokens": num(s.tokens), "cost": round(s.cost), "sessions": s.sessions.len() })).collect::<Vec<_>>(),
        "buckets": buckets.iter().map(|(t, l)| json!({ "t": num(*t), "byProvider": l.iter().map(|p| (p.0.to_owned(), json!({ "tokens": num(p.1), "cost": num(p.2) }))).collect::<Map<_, _>>() })).collect::<Vec<_>>(),
        "unpriced": unpriced,
    });
    match o { Value::Object(m) => m, _ => unreachable!() }
}

#[derive(Default)]
struct Kept { files: Files, recs: Vec<Rec>, at: Option<Instant>, used: u64 }
pub fn stats(view: &Value, fresh: bool) -> Value {
    static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Default::default);
    static PRICES: LazyLock<Mutex<Prices>> = LazyLock::new(Default::default);
    let now = now_ms() as f64;
    let mut k = std::thread::scope(|s| {
        // The list is fetched beside the scan.
        let p = s.spawn(|| { let mut p = PRICES.lock().unwrap(); p.load(&config_dir().join("model-prices.json"), now, || net::get_json(PRICE_URL, &[], 10)); });
        let mut k = KEPT.lock().unwrap();
        if fresh || k.at.is_none_or(|a| a.elapsed() > Duration::from_secs(60)) { let k = &mut *k; k.recs = collect(&mut k.files, now); k.at = Some(Instant::now()); }
        let _ = p.join();
        k
    });
    let prices = PRICES.lock().unwrap();
    k.used += 1;
    let used = k.used;
    // Nothing is kept once the window has been shut for a while.
    std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(120)); let mut k = KEPT.lock().unwrap(); if k.used == used { *k = Kept { used, ..Default::default() }; } });
    let label = if cfg!(target_os = "macos") { "macOS" } else if cfg!(windows) { "Windows" } else { "Linux" };
    let mut o = json!({ "envs": [{ "id": "local", "label": label }], "pricing": if prices.live.is_some() { json!({ "source": "LiteLLM", "at": num(prices.at) }) } else { json!({ "source": "built-in", "at": 0 }) } });
    o.as_object_mut().unwrap().append(&mut summarize(&k.recs, view, &prices, now_ms() as f64));
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn near(a: f64, b: f64) { assert!((a - b).abs() < 1e-9, "{a} {b}"); }
    fn sum(c: [f64; 5]) -> f64 { c[0] + c[1] + c[2] + c[3] }
    #[test]
    fn transcripts() {
        let cl = |id: &str| json!({ "type": "assistant", "sessionId": "s1", "requestId": format!("r{id}"), "timestamp": "2026-12-10T10:00:00Z", "message": { "id": id, "model": "claude-opus-5-5", "usage": { "input_tokens": 10, "cache_read_input_tokens": 1000, "cache_creation_input_tokens": 300, "output_tokens": 50, "cache_creation": { "ephemeral_1h_input_tokens": 200, "ephemeral_5m_input_tokens": 100 } } } }).to_string();
        let t = [cl("m1"), cl("m1"), cl("m2"), json!({ "type": "user", "message": { "usage": {} } }).to_string()].join("\n");
        let c = parse_claude(t.as_bytes(), Path::new("f.jsonl"));
        assert_eq!((c.len(), c[0].cw5, c[0].cw1), (2, 100.0, 200.0));
        let p = Prices::default();
        let x = c[0].cost(p.of(&c[0].model)).unwrap();
        near(sum(x), (10.0 * 4.0 + 1000.0 * 0.2 + 100.0 * 5.0 + 200.0 * 8.0 + 50.0 * 20.0) / 1e6);
        near(x[4], 1000.0 * 3.8 / 1e6);
        let tc = |ts: &str, i: u64, c: u64, o: u64| { let u = json!({ "input_tokens": i, "cached_input_tokens": c, "output_tokens": o, "total_tokens": i + o }); json!({ "timestamp": ts, "type": "event_msg", "payload": { "type": "token_count", "info": { "total_token_usage": u, "last_token_usage": u } } }).to_string() };
        let t = [json!({ "type": "session_meta", "payload": { "id": "sess" } }).to_string(), json!({ "type": "turn_context", "payload": { "model": "gpt-6.2-sol" } }).to_string(), tc("2026-12-10T10:00:00Z", 1000, 600, 50), tc("2026-12-10T10:00:01Z", 1000, 600, 50), tc("2026-12-10T10:01:00Z", 2500, 1800, 80)].join("\n");
        let x: Vec<_> = parse_codex(t.as_bytes(), Path::new("r.jsonl")).iter().map(|r| (r.input, r.read, r.output, r.model.to_string(), r.session.to_string())).collect();
        assert_eq!(x, [(400.0, 600.0, 50.0, "gpt-6.2-sol".into(), "sess".into()), (300.0, 1200.0, 30.0, "gpt-6.2-sol".into(), "sess".to_string())]);
        let a = parse_agy(json!({ "step_index": 3, "created_at": "2026-12-10T10:00:00Z", "model": "gemini-4-neon-high", "input_tokens": 500, "cache_read_tokens": 4000, "output_tokens": 20 }).to_string().as_bytes(), Path::new("/h/.gemini/antigravity-cli/brain/conv1/.system_generated/logs/transcript_full.jsonl"));
        assert_eq!((&*a[0].model, &*a[0].session, a[0].input, a[0].read), ("gemini-4-neon", "conv1", 500.0, 4000.0));
        assert_eq!(norm("claude-sonnet-4-5-20250929"), "claude-sonnet-4-5");
        assert_eq!(norm("claude-opus-5-5[1m]"), "claude-opus-5-5");
    }
    #[test]
    fn costs() {
        let p = Prices::default();
        assert!(p.of("gpt-9-mystery").is_none());
        let r = |model: &str, input: f64, read: f64, output: f64, cost: Option<f64>| { let r = Rec { model: model.into(), input, read, output, cost, ..Default::default() }; r.cost(p.of(model)).unwrap() };
        for m in ["claude-opus-5-5", "kimi-mystery"] { near(sum(r(m, 100.0, 500.0, 10.0, Some(0.5))), 0.5); }
        near(sum(r("gpt-5.6-luna-free", 100.0, 500.0, 10.0, Some(0.0))), 0.0);
        near(r("gpt-6.1-sol", 1000.0, 271000.0, 100.0, None)[1], 271000.0 * 0.1 / 1e6); // at the threshold, the normal rate
        let b = r("gpt-6.1-sol", 1000.0, 300000.0, 100.0, None);
        near(b[0], 0.004); near(b[1], 0.06); near(b[3], 0.0015);
    }
    #[test]
    fn views() {
        let now = start_of_day(1797000000000.0) + 12.0 * 36e5;
        let rec = |ago: f64, provider: &'static str, model: &str, input: f64| Rec { ts: now - ago * DAY, provider, model: model.into(), session: format!("{provider}{ago}").into(), input, ..Default::default() };
        let l = [rec(0.0, "claude", "claude-opus-5-5", 1e6), rec(1.2, "codex", "gpt-6.2-sol", 2e5), rec(10.0, "claude", "claude-opus-5-5", 1e6), rec(40.0, "claude", "claude-opus-5-5", 1e6), rec(2.0, "antigravity", "gemini-x", 5e5)];
        let s = |v: Value| Value::Object(summarize(&l, &v, &Prices::default(), now));
        let w = s(json!({ "range": 7 }));
        assert_eq!((w["buckets"].as_array().unwrap().len(), f(&w["totals"]["tokens"]), &w["totals"]["sessions"], &w["unpriced"]), (7, 1.7e6, &json!(3), &json!(["gemini-x"])));
        assert_eq!(w["providers"].as_array().unwrap().iter().map(|p| (text(&p["id"]), f(&p["cost"]))).collect::<Vec<_>>(), [("claude".into(), 4.0), ("codex".into(), 0.4), ("antigravity".to_string(), 0.0)]);
        for (v, t) in [(json!({ "range": 30 }), 2.7e6), (json!({ "range": 30, "provider": "codex" }), 2e5), (json!({ "range": 30, "env": "wsl:Ubuntu" }), 0.0), (json!({ "range": "24h" }), 1e6)] { assert_eq!(f(&s(v)["totals"]["tokens"]), t); }
        assert!(s(json!({ "range": "24h" }))["buckets"].as_array().unwrap().len() >= 24);
    }
    #[test]
    fn price_list() {
        let d = std::env::temp_dir().join(format!("tv-prices-{}", random36(8)));
        std::fs::create_dir_all(&d).unwrap();
        let (file, now) = (d.join("model-prices.json"), 1797000000000.0);
        let list = || Some(json!({ "claude-opus-5-5": { "input_cost_per_token": 3e-6, "output_cost_per_token": 1.5e-5, "cache_read_input_token_cost": 3e-7, "cache_creation_input_token_cost": 3.75e-6, "cache_creation_input_token_cost_above_1hr": 6e-6 },
            "gemini/gemini-4-neon": { "input_cost_per_token": 2e-6, "output_cost_per_token": 1e-5 }, "gemini-4-neon": { "input_cost_per_token": 9e-6, "output_cost_per_token": 9e-5 },
            "gpt-6.1-sol": { "input_cost_per_token": 2e-6, "output_cost_per_token": 1e-5, "input_cost_per_token_above_272k_tokens": 4e-6, "output_cost_per_token_above_272k_tokens": 1.5e-5 }, "image-model": { "input_cost_per_image": 0.04 } }));
        let mut p = Prices::default();
        p.load(&file, now, || None);
        assert_eq!(p.of("claude-opus-5-5").unwrap().rate.input, 4.0);
        p.load(&file, now + 18e5, || panic!("no new request within the hour"));
        p.load(&file, now + 72e5, list);
        assert_eq!(p.of("claude-opus-5-5").unwrap(), Price { rate: Rate { input: 3.0, output: 15.0, read: 0.3, cw5: 3.75, cw1: 6.0 }, long: None });
        assert_eq!((p.of("gemini-4-neon").unwrap().rate.input, p.of("claude-sonnet-5-5").unwrap().rate.input, p.of("gpt-6.1-sol").unwrap().long.unwrap().1.output), (2.0, 2.0, 15.0));
        let mut again = Prices::default();
        again.load(&file, now + 9.0 * DAY, || None); // offline later: the kept list
        assert_eq!((again.of("claude-opus-5-5"), again.of("gpt-6.1-sol")), (p.of("claude-opus-5-5"), p.of("gpt-6.1-sol")));
        std::fs::remove_dir_all(d).unwrap();
    }
}
