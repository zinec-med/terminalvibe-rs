//! A chat's page: what was said, and under it where the next message is written.
use crate::app::{App, Hit};
use crate::chat::{now, Chat, On};
use crate::edit::Kind;
use crate::flow::{self, Do, Lay, Look, Now, Op, Part};
use crate::font::{MEDIUM, REGULAR, SEMIBOLD};
use crate::icons::icon;
use crate::md::{Span, Style};
use crate::paint::{Canvas, Rect};
use crate::theme::{mix, Theme};
use crate::thread::{said, View};
use serde_json::{json, Value};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::Instant;

fn st<'v>(v: &'v Value, k: &str) -> &'v str { v[k].as_str().unwrap_or("") }
fn yes(v: &Value) -> bool { !matches!(v, Value::Null | Value::Bool(false)) && v != "" && v != 0 }
fn plain(t: &str) -> [Span; 1] { [Span { text: t.into(), style: Style::default() }] }
/// What changed after a message: the snapshot taken before it, against the next one. "later": it shows with the next message.
fn changes(c: &Chat, chat: &Value, cwd: &str, ts: i64, next: Option<i64>, idle: bool) -> Option<(Vec<Value>, Option<String>)> {
    let l = chat["snaps"].as_array()?; let at = |s: &Value| s["at"].as_i64().unwrap_or(0); if ts <= 0 || l.is_empty() { return None; }
    let of = |ts: i64| l.iter().rposition(|s| s["promptTs"].as_i64() == Some(ts)).or_else(|| l.iter().rposition(|s| at(s) <= ts)).or_else(|| l.iter().position(|s| at(s) <= ts + 5000));
    let i = of(ts).filter(|i| at(&l[*i]) >= ts - 60000)?; if next.and_then(of) == Some(i) { return Some((vec![], Some("later".into()))); }
    let s = &l[i]; let from = st(s, "from"); let dir = s["cwd"].as_str().unwrap_or(cwd); let to = s["to"].as_str().or_else(|| l.get(i + 1).and_then(|n| n["from"].as_str()));
    let Some(to) = to else { if idle { c.want.borrow_mut().push((dir.into(), from.into(), format!("@{}", at(s)))); } return None }; if to == from { return Some((vec![], None)); }
    let key = format!("{from}..{to}"); match c.diffs.get(&key) { Some(Some(f)) => Some((f.clone(), Some(key))), Some(None) => None, None => { c.want.borrow_mut().push((dir.into(), from.into(), to.into())); None } }
}
/// A question of the agent's, above the composer.
fn ask(l: &mut Lay, a: &Value, w: f32, folded: bool, high: f32) {
    let k = l.k; let (t, m, d) = (l.t.fg, l.t.muted, l.t.dim); let zone = Rect::new(0, 0, w as i32, l.z(26.0)); let head = a["header"].as_str().filter(|h| !h.is_empty()).unwrap_or(if yes(&a["multi"]) { "Choose any" } else { "Needs your answer" });
    l.over(zone, |l, hot| { let c = if hot { t } else { m }; l.icon(8.0 * k, 13.0 * k, "question", 13.0, c); let b = l.base(0.0, 26.0, 11.5, false); l.fit(27.0 * k, b, w - 60.0 * k, head, MEDIUM, 11.5, c); l.icon(w - 20.0 * k, 13.0 * k, if folded { "caret-up" } else { "caret-down" }, 12.0, c); }); l.p.hits.push((zone, Do::Act("askfold", String::new()))); l.y = 26.0 * k; if folded { return; }
    l.boxed("ask|body", 0.0, w, Some(high), false, |l| {
        l.y += 2.0 * k; let q = Look { size: 13.0, lh: 18.85, weight: MEDIUM, c: t, sent: false }; for s in st(a, "question").split('\n') { l.rich(&plain(s), 8.0 * k, w - 16.0 * k, q); } l.y += 8.0 * k;
        let detail: Vec<String> = match &a["detail"] { Value::String(s) => vec![s.clone()], Value::Array(x) => x.iter().filter_map(|s| s.as_str().map(Into::into)).collect(), _ => vec![] }; if detail.iter().any(|d| !d.trim().is_empty()) { let t: Vec<(String, crate::md::Tone)> = vec![(detail.join("\n"), crate::md::Tone::Plain)]; l.lines(&t, 8.0 * k, w - 16.0 * k, 11.5, 17.25, m, true); l.y += 10.0 * k; }
        let (accent, fg, bg) = (l.t.accent, l.t.fg, l.t.surface); let mut n = 0;
        for (i, o) in a["options"].as_array().into_iter().flatten().enumerate() {
            if yes(&o["input"]) { continue; } if yes(&o["submit"]) { l.y += 4.0 * k; let label = o["label"].as_str().unwrap_or("Submit"); let bw = l.width(label, MEDIUM, 12.5 * k) + 24.0 * k; let r = Rect::new((w - bw - 4.0 * k) as i32, l.y as i32, bw as i32, l.z(28.0)); l.over(r, |l, hot| { l.p.ops.push(Op::Round(r, 10.0 * k, if hot { mix(accent, fg, 0.12) } else { accent })); let b = l.base(r.y as f32, 28.0, 12.5, false); l.say(r.x as f32 + 12.0 * k, b, label, MEDIUM, 12.5, 0x0d1017); }); l.p.hits.push((r, Do::Act("ask", i.to_string()))); l.y += 32.0 * k; continue; }
            n += 1; let y = l.y; let look = Look { size: 13.0, lh: 18.2, weight: MEDIUM, c: t, sent: false }; let x = 33.0 * k; let room = w - x - 34.0 * k; let at = l.p.ops.len(); l.y += 7.0 * k; l.rich(&plain(st(o, "label")), x, room, look); if yes(&o["desc"]) { l.y += 1.0 * k; for s in st(o, "desc").split('\n') { l.rich(&plain(s), x, room, Look { size: 12.0, lh: 16.8, weight: REGULAR, c: m, sent: false }); } } l.y += 7.0 * k;
            let r = Rect::new(0, y as i32, w as i32, (l.y - y) as i32); let said = l.p.ops.split_off(at); let multi = o["checked"].is_boolean(); let on = o["checked"] == true;
            l.over(r, |l, hot| if hot { l.p.ops.push(Op::Round(r, 10.0 * k, mix(bg, fg, 0.06))); }); l.p.ops.extend(said); let s = Rect::new(l.z(8.0), (y + 8.5 * k) as i32, l.z(15.0), l.z(15.0));
            if multi { if on { l.p.ops.push(Op::Round(s, 5.0 * k, accent)); l.icon(s.x as f32 + 2.0 * k, s.y as f32 + 7.5 * k, "check", 11.0, 0x0d1017); } else { l.p.ops.push(Op::Frame(s, 5.0 * k, d)); } } else { let (cx, cy, rad) = (s.x as f32 + 7.5 * k, s.y as f32 + 7.5 * k, 6.7 * k); let ring: Vec<(f32, f32)> = (0..=28).map(|i| { let a = i as f32 / 28.0 * std::f32::consts::TAU; (cx + rad * a.cos(), cy + rad * a.sin()) }).collect(); l.over(r, |l, hot| l.p.ops.push(Op::Path(ring.clone(), 1.4 * k, if hot { accent } else { d }))); }
            if n < 10 { let q = Rect::new((w - 26.0 * k) as i32, (y + 7.0 * k) as i32, l.z(18.0), l.z(18.0)); l.p.ops.push(Op::Round(q, 6.0 * k, mix(bg, fg, 0.08))); let t = n.to_string(); let tw = l.width(&t, REGULAR, 11.0 * k); let b = l.base(q.y as f32, 18.0, 11.0, false); l.say(q.x as f32 + (q.w as f32 - tw) / 2.0, b, &t, REGULAR, 11.0, m); }
            l.p.hits.push((r, Do::Act("ask", i.to_string())));
        }
        if a["options"].as_array().is_some_and(|o| o.iter().any(|o| yes(&o["input"]))) { let b = l.base(l.y, 22.0, 12.0, false); l.say(8.0 * k, b, "Or type your own answer below", REGULAR, 12.0, d); l.y += 24.0 * k; } l.y += 4.0 * k; 0.0
    });
}
/// Messages that wait for the agent to be done.
/// How long until then, as "00:04:59".
fn left(at: i64, now: i64) -> String { let s = ((at - now).max(0) + 999) / 1000; format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
/// A message that has the agent merge a pull request: its number.
/// What waits to be sent. Returns where each message is, and its bubble.
fn queue(l: &mut Lay, q: &[Value], paused: bool, copied: Option<&str>, w: f32, cwd: &str) -> Vec<(String, Rect, Rect)> {
    let k = l.k; let (fg, m, d, line) = (l.t.fg, l.t.muted, l.t.dim, l.t.border); l.y += 8.0 * k; let label = if paused { "Queue paused".into() } else { format!("{} queued message{}", q.len(), if q.len() == 1 { "" } else { "s" }) }; let y = l.y; let b = l.base(y, 28.0, 12.0, false); l.say(0.0, b, &label, REGULAR, 12.0, m);
    let r = Rect::new((w - 26.0 * k) as i32, (y + k) as i32, l.z(26.0), l.z(26.0)); l.over(r, |l, hot| { if hot { l.p.ops.push(Op::Round(r, 10.0 * k, l.t.hover)); } l.icon(r.x as f32 + 7.0 * k, r.y as f32 + 13.0 * k, if paused { "play" } else { "pause" }, 12.0, if hot { fg } else { m }); }); l.p.hits.push((r, Do::Act("queue", "pause:".into()))); l.p.tips.push((r, if paused { "Resume queue" } else { "Pause queue" }.into())); l.y = y + 28.0 * k;
    let mut out = vec![]; let grips = q.len() > 1; let edge = w - if grips { 24.0 * k } else { 0.0 };
    for x in q {
        l.y += 12.0 * k; let top = l.y; let id = st(x, "id"); let most = w * 0.85 - 26.0 * k - (w - edge); let look = Look { size: 13.0, lh: 20.15, weight: REGULAR, c: m, sent: true };
        let (blocks, replies) = match crate::login::merge_of(st(x, "text")) { Some(n) => (vec![crate::md::Block::Text(vec![vec![plain(&format!("Merge queued for PR #{n}")).to_vec()].concat()])], vec![]), None => { let s = crate::thread::sent(st(x, "text"), crate::theme::dark(l.t.bg), cwd); (s.0, s.2) } };
        let spans: Vec<Vec<Span>> = blocks.into_iter().flat_map(|b| match b { crate::md::Block::Text(t) => t, _ => vec![plain(said(st(x, "text"))).to_vec()] }).collect(); let mut wide = spans.iter().map(|s| s.iter().map(|s| l.width(&s.text, REGULAR, 13.0 * k) + if s.style.chip.is_some() { 26.0 * k } else { 0.0 }).sum::<f32>()).fold(0.0, f32::max);
        for q in &replies { wide = wide.max(crate::flow::replied_wide(l.f, q, k)); }
        // When it goes, if that was said.
        let at = x["sendAt"].as_i64().filter(|a| *a > 0); let timer = x["scheduleMode"] == "countdown"; let often = x["repeat"].as_str().and_then(crate::schedule::often); let when = at.map(|a| if let Some(o) = &often { if timer { format!("{o}, {}", left(a, now())) } else { format!("{o}, next {}", crate::web::full(a)) } } else if timer { left(a, now()) } else { format!("Scheduled for {}", crate::web::full(a)) }); if let Some(t) = &when { wide = wide.max(16.0 * k + if timer { t.len() as f32 * 6.6 * k } else { l.width(t, REGULAR, 11.0 * k) }); }
        let pics: Vec<(usize, Rc<str>)> = x["files"].as_array().into_iter().flatten().enumerate().filter(|f| yes(&f.1["image"]) && !st(f.1, "path").is_empty()).map(|f| (f.0, st(f.1, "path").into())).collect(); if !pics.is_empty() { wide = wide.max(pics.len() as f32 * 38.0 * k - 6.0 * k); }
        let wide = wide.min(most).ceil() + k; let x0 = edge - wide - 13.0 * k; let at = l.p.ops.len(); l.y += 9.0 * k;
        if let Some(t) = &when { let b = l.base(l.y, 16.5, 11.0, timer); l.icon(x0, l.y + 8.25 * k, if often.is_some() { "arrows-clockwise" } else if timer { "timer" } else { "clock" }, 11.0, m); if timer { l.mono(x0 + 16.0 * k, b, wide, t, 11.0, m); } else { let t = crate::flow::cut(l.f, t, REGULAR, 11.0 * k, wide - 16.0 * k); l.say(x0 + 16.0 * k, b, &t, REGULAR, 11.0, m); } l.y += 24.5 * k; }
        if !pics.is_empty() { let per = ((wide + 6.0 * k) / (38.0 * k)).floor().max(1.0) as usize; for row in pics.chunks(per) { for (n, (i, src)) in row.iter().enumerate() { if !l.pics.all.contains_key(src) && !l.pics.want.contains(src) { l.pics.want.push(src.clone()); } let r = Rect::new((x0 + n as f32 * 38.0 * k) as i32, l.y as i32, l.z(32.0), l.z(32.0)); l.p.ops.push(Op::Pic(r, 10.0 * k, true, src.clone())); l.p.hits.push((r, Do::Act("queue", format!("pic:{i}:{id}")))); } l.y += 38.0 * k; } l.y += 2.0 * k; }
        for q in &replies { l.replied(q, x0, wide); } for s in &spans { l.rich(s, x0, wide, look); } l.y += 9.0 * k; let said = l.p.ops.split_off(at);
        let r = Rect::new((x0 - 13.0 * k).round() as i32, top.round() as i32, (wide + 26.0 * k).round() as i32, (l.y.round() - top.round()) as i32); l.p.ops.push(Op::Dash(r, 26.0 * k, line)); l.p.ops.extend(said);
        if grips { let g = Rect::new((w - 20.0 * k) as i32, r.y + (r.h - l.z(28.0)) / 2, l.z(20.0), l.z(28.0)); l.over(g, |l, hot| l.icon(g.x as f32 + 3.0 * k, g.y as f32 + 14.0 * k, "dots-six-vertical", 14.0, if hot { fg } else { d })); l.p.hits.push((g, Do::Act("grip", id.into()))); l.p.tips.push((g, "Drag to reorder".into())); }
        // Its buttons show under it while the mouse is on it.
        l.y += 4.0 * k; let y = l.y; let zone = Rect::new(0, top as i32, w as i32, (y + 24.0 * k - top) as i32); let mut right = w; let done = copied == Some(id); let mut btns = vec![];
        for (ic, tip, what) in [("x", "Remove", "remove"), ("pencil-simple", "Edit", "edit"), (if done { "check" } else { "copy" }, "Copy", "copy")] { let r = Rect::new((right - 26.0 * k) as i32, y as i32, l.z(26.0), l.z(24.0)); btns.push((r, ic)); l.p.hits.push((r, Do::Act("queue", format!("{what}:{id}")))); l.p.tips.push((r, tip.into())); right -= 30.0 * k; }
        let tw = l.width("Send now", MEDIUM, 12.0 * k); let send = Rect::new((right - tw - 29.0 * k) as i32, y as i32, (tw + 29.0 * k) as i32, l.z(24.0)); l.p.hits.push((send, Do::Act("queue", format!("send:{id}")))); let sent = x["at"].as_i64().unwrap_or(0); let b = l.base(y, 24.0, 12.0, false); let time = crate::thread::clock(sent); let n = l.width(&time, REGULAR, 11.0 * k); let tx = send.x as f32 - 8.0 * k - n; let tb = l.base(y, 24.0, 11.0, false); if sent > 0 { l.p.tips.push((Rect::new(tx as i32, y as i32, n as i32, l.z(24.0)), format!("Queued {}", crate::web::full(sent)))); }
        l.over(zone, |l, on| if on {
            for (r, ic) in &btns { l.over(*r, |l, hot| l.icon(r.x as f32 + 6.5 * k, r.y as f32 + 12.0 * k, ic, 13.0, if hot { fg } else { m })); }
            l.over(send, |l, hot| { let c = if hot { fg } else { m }; l.icon(send.x as f32 + 6.0 * k, send.y as f32 + 12.0 * k, "arrow-up", 13.0, c); l.say(send.x as f32 + 23.0 * k, b, "Send now", MEDIUM, 12.0, c); }); if sent > 0 { l.say(tx, tb, &time, REGULAR, 11.0, d); }
        });
        l.y = y + 24.0 * k; out.push((id.to_owned(), zone, r));
    }
    out
}
/// What sends: white with a dark sign, or dark with a white one. Never a colour of the theme.
pub fn plain_ink(t: &Theme) -> (u32, u32) { if crate::theme::dark(t.bg) { (0xffffff, 0) } else { (0, 0xffffff) } }
/// A filled triangle with round corners, drawn on a square of 24.
pub fn play(cv: &mut Canvas, cx: f32, cy: f32, size: f32, c: u32) {
    let u = size / 24.0; let tip = (12.25f32).atan2(7.25); let mut p = vec![]; let mut arc = |x: f32, y: f32, from: f32, to: f32| for i in 0..=6 { let a = from + (to - from) * i as f32 / 6.0; p.push((cx + (x + 1.25 * a.cos() - 12.0) * u, cy + (y + 1.25 * a.sin() - 12.0) * u)); };
    arc(7.25, 4.75, -std::f32::consts::PI, -tip); arc(19.51, 12.0, -tip, tip); arc(7.25, 19.25, tip, std::f32::consts::PI); cv.poly(&p, c);
}
/// Lay out what changed since the last time.
fn lay(a: &App, cv: &mut Canvas, c: &mut Chat, id: &str, chat: &Value, w: i32, high: i32) {
    let deep = match a.set["threadSettings"]["detail"].as_str() { Some("steps") => 1, Some("all") => 2, _ => 0u8 };
    let (t, k) = (&a.theme, a.scale); let look = { let mut h = DefaultHasher::new(); (deep, t.bg, t.fg, t.accent, a.agents.found.is_some(), a.agents.lists.len()).hash(&mut h); h.finish() }; let key = (w, high, k.to_bits(), look); if !c.stale && c.laid_for == key { return; }
    // What is at the top stays there.
    let anchor = if c.stick { None } else { let y = c.top - c.column.1; c.laid.chunks.iter().rev().find(|x| x.2 <= y).map(|x| (x.0.clone(), y - x.2)) }; let cwd = a.chat_cwd(id); let work = c.work(); let given: Vec<Value> = chat["segments"].as_array().cloned().unwrap_or_default(); let mut laid = std::mem::take(&mut c.laid); let mut pics = std::mem::take(&mut c.pics); let was = laid.chunks.len();
    let parent = chat["forkOf"].as_str().and_then(|p| a.thread_name(p)); let lines = a.context_lines(chat); let signed = crate::login::signed();
    { let me = &*c; let idle = work.is_none(); let others = a.others_in(id, &cwd); let turn_at = me.turn.as_ref().map_or(0, |t| t.since); let diffs = |ts: i64, next: Option<i64>| changes(me, chat, &cwd, ts, next, idle);
        let v = View { chat, segs: &me.segs, given: &given, agents: &a.agents, open: &me.open, deep, pending: &me.pending, work: work.as_ref(), alive: me.live.is_some(), born: me.live.as_ref().map_or(0, |l| l.born), tells: me.live.as_ref().is_some_and(|l| !l.tasks.is_empty()), awaiting: me.turn.as_ref().is_some_and(|t| t.awaiting), most: me.most, cwd: &cwd, diffs: &diffs, high, now: now(), parent, lines: &lines, signed: &signed, mixed: &|from, to| others.iter().any(|(at, stop)| *at <= to && *stop >= from), turn_at, gone_to: me.gone_to }; laid.build(&v, cv.fonts, t, k, w, &mut pics, look);
        // Live parts whose height is known from before have it at once.
        let mut know = false; for (n, l) in &mut pics.live { if l.h.is_none() { if let Some(h) = a.blocks.tall.get(n) { l.h = Some(*h); know = true; } } } if know { laid.forget(); laid.build(&v, cv.fonts, t, k, w, &mut pics, look); } }
    if let Some(q) = chat["queuedMessages"].as_array().filter(|q| !q.is_empty()) { let mut l = Lay::new(cv.fonts, t, k, &mut pics); let copied = c.copied.as_ref().filter(|x| x.1 > Instant::now()).map(|x| x.0.clone()); if !laid.chunks.is_empty() { l.y = 8.0 * k; } let rows = queue(&mut l, q, chat["queuePaused"] == true, copied.as_deref(), w as f32, &cwd); let p = l.done(); c.rows = rows; c.counts = q.iter().any(|m| m["scheduleMode"] == "countdown" && yes(&m["sendAt"])); let at = laid.tall; laid.tall += p.h; laid.chunks.push(("queue".into(), p.into(), at)); }
    else { c.rows.clear(); c.counts = false; } if laid.chunks.len() < was { c.sel = None; } if let Some((key, off)) = anchor { if let Some(x) = laid.chunks.iter().find(|x| x.0 == key) { c.top = x.2 + off + c.column.1; } }
    c.laid = laid; c.pics = pics; c.laid_for = key; c.stale = false; if let Some(s) = &mut c.seek { if !s.q.is_empty() && c.laid.hidden > 0 && c.most != usize::MAX { c.most = usize::MAX; c.stale = true; } s.run(&c.laid, cv.fonts, true); }
}
struct Btn { on: &'static str, w: i32, icon: u32, text: String, more: String, c: u32, logo: Option<(String, u32)> }
pub fn paint(a: &mut App, cv: &mut Canvas, area: Rect, id: &str, all: bool, age: u8, done: &mut Vec<Rect>) {
    a.show_chat(id); let last = a.chats[id].last; if !all && !a.chats[id].news && !(age == 2 && last) { if let Some(c) = a.chats.get_mut(id) { c.last = false; } return; }
    let (t, k) = (a.theme.clone(), a.scale); let z = |v: f32| (v * k).round() as i32; let one = z(1.0).max(1); let was = cv.clip; let news = a.chats[id].news || all; cv.clip = area.cut(&was); let clip = cv.clip;
    let chat = a.chat_of(id); let pick = a.pick_of(id); let mode = a.send_mode(id); a.chat_mode = mode.0.into(); let focus = a.active().as_deref() == Some(id) && a.focused && a.chat_active().is_some() && !a.chats.get(id).is_some_and(|c| c.off); let off = a.genui_off(id); let mut hits: Vec<(Rect, On)> = vec![];
    let kids = a.kids_of(id); let head = a.parent_bar(id); let whole = area; let beside = a.host_of(id).is_some(); let tops = head.is_none() && !beside; let area = if head.is_some() { Rect { y: area.y + z(36.0), h: area.h - z(36.0), ..area } } else if tops { Rect { y: area.y + z(40.0), h: area.h - z(40.0), ..area } } else { area }; cv.clip = area.cut(&was); let clip = cv.clip;
    let mut card: Option<(usize, i32)> = None; let mut c = a.chats.remove(id).unwrap(); c.edge.tiles.clear();
    // How high the composer is.
    let wrap = area.w - z(14.0); let w = (wrap - z(32.0)).min(z(788.0)).max(z(120.0)); let x = area.x + (wrap - w) / 2; let reply = c.files.iter().find(|f| yes(&f["reply"])).map(|f| (crate::flow::two(cv.fonts, st(f, "cite"), 12.0 * k, (w - z(44.0)) as f32), Some(st(f, "agent")).filter(|a| !a.is_empty()).unwrap_or("the agent").to_owned())); let quote = if let Some(r) = &reply { z(40.0 + 16.0 * r.0.len() as f32) } else { 0 } + if c.editing.is_some() { z(40.8) } else { 0 } + shelf(tiled(&c.files).len(), w - z(26.0), k).1;
    let inner = w - z(26.0); c.edit.md = match a.set["thread.markdown"].as_str() { Some("off") => crate::mdin::Mode::Off, Some("markers") => crate::mdin::Mode::Marks, _ => crate::mdin::Mode::Rendered }; c.edit.lay(cv.fonts, inner as f32, 14.0 * k); let lh = 21.7 * k; let tall = c.edit.tall(lh).max(2.0 * lh); let most = z(240.0).min(area.h / 2).max(z(44.0)); let mic = a.mic_on(id); let ih = if mic == 2 { z(44.0) } else { (tall.round() as i32).max(z(44.0)).min(most) };
    let ch = one * 2 + z(10.0) + quote + ih + z(4.0) + z(28.0) + z(6.0); let fresh = c.loaded && c.segs.iter().all(|s| s.items.is_empty()) && c.pending.is_empty() && c.turn.is_none() && !chat["segments"].as_array().is_some_and(|s| s.iter().any(|s| yes(&s["used"])));
    let cy = if fresh { area.y + ((area.h - ch - z(28.0)) / 2 + z(10.0)).max(z(48.0)) } else { area.y + area.h - z(10.0) - z(28.0) - ch }; let bx = Rect::new(x, cy, w, ch); let top = z(16.0); let side = (area.w - z(788.0)) / 2; let left = side.max(z(if c.turns().count() > 1 { 32.0 } else { 16.0 })); let mut col = Rect::new(area.x + left, area.y, (area.w - left - side.max(z(16.0)) - if c.barred { z(6.0) } else { 0 }).max(z(100.0)), area.h); let tw = (w - z(36.0)).min(z(752.0));
    let asks = c.live.as_ref().and_then(|l| l.ask.clone()).map(|q| { let high = (cy - area.y - z(70.0)) as f32 * 0.75; let mut pics = std::mem::take(&mut c.pics); let mut l = Lay::new(cv.fonts, &t, k, &mut pics); ask(&mut l, &q, tw as f32 - 12.0 * k, c.folded, high); let p = l.done(); c.pics = pics; p });
    let above = crate::trays::lay(a, cv, &mut c, id, &chat, &kids, tw, area.h, &t); let (risen, lid) = (above.h, above.open);
    let fly = area.y + area.h - cy + z(40.0) + asks.as_ref().map_or(0, |p| p.h) + risen;
    let body = area; c.body = body; c.column = (col.x, top); lay(a, cv, &mut c, id, &chat, col.w, area.h); c.tall = c.laid.tall + top + fly;
    // Whether there is a scrollbar changes the width; with one it stays, should it be needed only because of it.
    if (c.tall > body.h) != c.barred { let was = c.barred; c.barred = !was; let by = if was { z(6.0) } else { -z(6.0) }; col.w += by; lay(a, cv, &mut c, id, &chat, col.w, area.h); c.tall = c.laid.tall + top + fly; if was && c.tall > body.h { c.barred = true; col.w -= by; lay(a, cv, &mut c, id, &chat, col.w, area.h); c.tall = c.laid.tall + top + fly; } }
    let end = (c.tall - body.h).max(0); if c.stick { c.top = end; } c.top = c.top.clamp(0, end); if c.top >= end { c.stick = true; }
    if c.jump.is_some() || c.seek.as_ref().is_some_and(|s| s.go) { crate::chatmenu::bring(a, cv.fonts, &mut c, id, end); }
    // The page.
    let back = a.back_of(id, whole); if head.is_some() || tops { let r = Rect { h: area.y - whole.y, ..whole }; cv.clip = r.cut(&was); cv.fill(r, t.bg); if let Some(b) = &back { b.draw(cv, whole); } cv.clip = clip; } cv.fill(area, t.bg); if let Some(b) = &back { b.draw(cv, whole); }
    let mouse = a.pointer(); let over = a.drag.is_none() && a.sheet.is_none() && !matches!(a.hover, Hit::Sheet(_)) && body.has(mouse.0, mouse.1) && mouse.1 < bx.y && !matches!(&a.hover, Hit::Chat(i, On::Edge(_)) if i == id); let time = (now() % 1_000_000) as f32 / 1000.0; let sel = c.sel.map(|(p, q)| (p.min(q), p.max(q))); c.moves = false; let (seen, flash) = crate::chatmenu::marks(&mut c, &t); /* What passes behind the composer ends at its lower edge. */ let under = Rect { h: area.h - z(46.0), ..area };
    if !fresh {
        cv.clip = under.cut(&clip); let mut moves = false; let mut drawn: Vec<(u64, Rect, Rect)> = vec![];
        for (i, (key, p, y)) in c.laid.chunks.iter().enumerate() {
            let oy = body.y + top + y - c.top; if oy + p.h < area.y { continue; } if oy > under.y + under.h { break; } moves |= p.moves; let s = sel.and_then(|(p0, q)| (i >= p0.0 && i <= q.0).then(|| (if i == p0.0 { p0.1 } else { 0 }, if i == q.0 { q.1 } else { p.text.len() })));
            let mut now = Now { mouse: over.then_some((mouse.0 - col.x, mouse.1 - oy)), sel: s, slid: &c.slid, time, seen: vec![], sel_c: mix(t.bg, t.accent, 0.35), marks: &seen.iter().filter(|m| m.0 == i).map(|m| m.1).chain(flash.iter().filter(|f| f.0 == *key).map(|f| f.1)).collect::<Vec<_>>(), pics: &c.pics, logos: &mut a.logos, t: &t, k }; flow::paint(p, cv, col.x, oy, &mut now); drawn.append(&mut now.seen);
        }
        a.blocks.shown.retain(|s| s.0 != id); for (n, r, part) in drawn { if let (Some(at), Some(p)) = (a.block_at(n), a.block_pic()) { p.paint(cv, r.x, r.y - at.y, part.cut(&Rect { h: at.h, ..r })); } a.blocks.shown.push((id.into(), n, r, part)); }
        { let last = c.laid.chunks.iter().rposition(|x| x.1.said.iter().any(|s| s.mine)).unwrap_or(0); let mut near = vec![]; for (i, (_, p, y)) in c.laid.chunks.iter().enumerate() { for (r, n) in &p.live { if let Some(l) = c.pics.live.get(n) { let y = body.y + top + y - c.top + r.y; near.push(crate::blocks::Near { id: *n, kind: l.kind, src: l.src.clone(), w: l.w, near: y + r.h > area.y - body.h && y < area.y + 2 * body.h, lock: i < last }); } } }
          if a.blocks.near.get(id).map_or(!near.is_empty(), |o| *o != near) { a.blocks.near.insert(id.into(), near); a.blocks.dirty = true; } }
        c.moves = moves || flash.is_some();
        // A waiting message that is dragged to another place: its bubble is at the mouse, and a line shows where it goes.
        if let Some((moved, from)) = &c.shift { if let (Some(row), Some(o)) = (c.rows.iter().find(|r| r.0 == *moved), c.laid.chunks.iter().find(|x| x.0 == "queue")) {
            let oy = body.y + top + o.2 - c.top; let at = |r: Rect| Rect { x: r.x + col.x, y: r.y + oy, ..r }; let b = at(row.2); let whole = b.cut(&cv.clip); let card = cv.deck().is_some(); let mut px = if card { vec![] } else { vec![t.bg; (b.w * b.h) as usize] }; if let Some(d) = cv.deck() { d.ops.push(crate::deck::Op::Flood(crate::deck::ROW, (b.w, b.h), t.bg)); if whole.w > 0 { d.ops.push(crate::deck::Op::Keep(crate::deck::ROW, whole, (whole.x - b.x, whole.y - b.y), (b.w, b.h))); } } else { for y in whole.y..whole.y + whole.h { let (s, d) = ((y * cv.w + whole.x) as usize, ((y - b.y) * b.w + whole.x - b.x) as usize); px[d..d + whole.w.max(0) as usize].copy_from_slice(&cv.px[s..s + whole.w.max(0) as usize]); } }
            cv.shade(at(row.1), t.bg, 0.55); if let Some((i, before)) = crate::chatmore::drop_at(&c.rows, moved, mouse.1 - oy) { let r = at(c.rows[i].1); cv.fill(Rect { y: if before { r.y } else { r.y + r.h - z(2.0) }, h: z(2.0), ..r }, t.accent); }
            cv.shot(Rect { x: b.x + mouse.0 - from.0, y: b.y + mouse.1 - from.1, ..b }, &px, 26.0 * k, 0.75, crate::deck::ROW);
        } }
        cv.clip = clip;
        if !c.loaded && c.laid.chunks.is_empty() { let (mx, my) = (area.x + area.w / 2, area.y + (bx.y - area.y) / 2); let l = "Loading conversation…"; let n = cv.width(l, REGULAR, 12.0 * k); cv.text(mx - n / 2, my + z(13.0), l, REGULAR, 12.0 * k, t.muted); }
        else if c.laid.chunks.is_empty() && c.rows.is_empty() {
            let (mx, y) = (area.x + area.w / 2, (area.y + z(48.0) + bx.y - z(35.0)) / 2 - z(36.5)); cv.icon(mx as f32, y as f32 + 12.0 * k, icon("chat-circle-dots"), 24.0 * k, t.dim, false);
            for (l, by, w, s, c) in [("No chat yet", 43.9, MEDIUM, 13.0, t.fg), ("Send a prompt to start.", 68.2, REGULAR, 12.0, t.muted)] { let n = cv.width(l, w, s * k); cv.text(mx - n / 2, y + z(by), l, w, s * k, c); }
        }
        // A mark for every message, at the left: where it is, and which show.
        { let n = c.turns().count() as i32; let fits = n > 1; if !fits { c.peek = None; } if fits {
            let rail = ((n - 1) * z(8.0)).min((area.h - z(236.0)).max(z(64.0))); let y0 = area.y + (area.h - rail) / 2; let mine = |h: &Hit| matches!(h, Hit::Chat(i, On::Tick(_)) if i == id); let at = if let Hit::Chat(_, On::Tick(i)) = &a.hover { mine(&a.hover).then_some(*i) } else { None };
            c.peek = match (at, c.peek) { (Some(_), _) if c.hush == mouse => None, (Some(i), _) if a.drag.is_none() => Some((i, None)), (_, Some((i, until))) if (i as i32) < n => Some((i, Some(until.unwrap_or_else(|| Instant::now() + std::time::Duration::from_millis(250))))), _ => None }; let on = c.peek.map(|p| p.0 as i32); let wide = ((area.w as f32 / k - 788.0) / 2.0 - 4.0).clamp(12.0, 40.0); let place = |i: i32| y0 + (rail as f32 * i as f32 / (n - 1) as f32).round() as i32; cv.fill(Rect::new(area.x + z(16.0), y0, one, rail), mix(t.bg, t.border, 0.15));
            let marks: Vec<(i32, i32)> = c.turns().map(|x| (body.y + top + x.2 - c.top + x.1.asked.0, x.1.asked.1 - x.1.asked.0)).collect(); for (i, (y, h)) in marks.into_iter().enumerate() {
                let i = i as i32; let far = on.map(|o| (o - i).abs()); let seen = y + h > area.y && y < area.y + area.h; let len = 24.0 * match far { Some(0) => 1.0, Some(1) => 0.667, Some(2) => 0.417, _ => 0.333 }; let b = Rect::new(area.x + z(4.0), place(i) - one, z(len), z(2.0)); cv.fill(b, if far == Some(0) { mix(t.bg, t.fg, 0.75) } else if seen { mix(t.bg, t.fg, 0.55) } else { mix(t.bg, t.muted, 0.3) });
                let from = if i == 0 { y0 - z(4.0) } else { (place(i - 1) + place(i)) / 2 }; let to = if i == n - 1 { y0 + rail + z(4.0) } else { (place(i) + place(i + 1)) / 2 }; if to > from { hits.push((Rect::new(area.x, from, z(4.0 + wide), to - from), On::Tick(i as usize))); }
            }
            if let Some(i) = on { card = Some((i as usize, place(i))); }
        } }
        if c.tall > body.h { let len = body.h - z(8.0); let bh = ((len as f32 * body.h as f32 / c.tall as f32) as i32).max(z(24.0)); let y = body.y + z(4.0) + ((len - bh) as f32 * c.top as f32 / end.max(1) as f32) as i32; c.bar = Rect::new(area.x + area.w - z(10.0), y, z(6.0), bh); let hot = a.hover == Hit::Chat(id.into(), On::Bar) || matches!(&a.drag, Some(crate::app::Drag::Chat(i, 2)) if i == id); cv.round(c.bar, 3.0 * k, t.fg, if hot { 0.25 } else { 0.12 }, 2.0); hits.push((Rect { x: c.bar.x - z(3.0), w: z(13.0), ..c.bar }, On::Bar)); }
    } else {
        let cwd = a.chat_cwd(id); let name = if cwd.is_empty() || chat["scratch"] == true { String::new() } else { crate::panel::base(&crate::veil::work(&cwd)).to_owned() }; let (l, m) = if name.is_empty() { ("What should we work on?", 0) } else { ("What should we build in ", 1) }; let sz = 23.0 * k; let n = cv.width(l, MEDIUM, sz); let nw = if m > 0 { cv.width(&name, SEMIBOLD, sz) } else { 0 }; let q = if m > 0 { cv.width("?", MEDIUM, sz) } else { 0 };
        let room = w - n - q; let nw = nw.min(room.max(z(40.0))); let mut x = bx.x + (w - n - nw - q) / 2; let y = bx.y - z(24.0); x += cv.text(x, y, l, MEDIUM, sz, if m > 0 { mix(t.bg, t.fg, 0.82) } else { t.fg }); if m > 0 { cv.fit(x, y, nw + 1, &name, SEMIBOLD, sz, t.fg); cv.text(x + nw, y, "?", MEDIUM, sz, mix(t.bg, t.fg, 0.82)); }
    }
    // A question sits on the composer's edge.
    crate::trays::paint(a, cv, &mut c, id, above, bx, tw, asks.as_ref().map_or(0, |p| p.h + z(6.0)), &t, &mut hits);
    c.tray = None; if let Some(p) = asks {
        let r = Rect::new(bx.x + (w - tw) / 2, bx.y - p.h - z(6.0), tw, p.h + z(6.0) + z(16.0)); cv.clip = Rect { h: bx.y - r.y, ..r }.cut(&clip); let s = if lid { Rect { y: r.y - z(24.0), h: r.h + z(24.0), ..r } } else { r }; cv.shadow(s, 18.0 * k, 20.0 * k, z(4.0), 0.25); cv.round(s, 18.0 * k, t.surface, 1.0, 4.0); cv.frame(s, 18.0 * k, k, t.border); if lid { cv.fill(Rect { h: one, ..r }, t.border); } let at = Rect::new(r.x + z(6.0), r.y + z(6.0), tw - z(12.0), p.h);
        flow::paint(&p, cv, at.x, at.y, &mut Now { seen: vec![], mouse: at.has(mouse.0, mouse.1).then_some((mouse.0 - at.x, mouse.1 - at.y)), sel: None, slid: &c.slid, time, sel_c: t.accent, marks: &[], pics: &c.pics, logos: &mut a.logos, t: &t, k }); cv.clip = clip; hits.push((Rect { h: bx.y - r.y, ..r }, On::Tray)); c.tray = Some((at, p));
    } else if !c.stick && !fresh { let l = "Scroll to end"; let many = match chat["queuedMessages"].as_array().map_or(0, Vec::len) { 0 => String::new(), n => format!("• {n} queued") }; let n = cv.width(l, MEDIUM, 11.0 * k); let m = if many.is_empty() { 0 } else { cv.width(&many, MEDIUM, 11.0 * k) + z(4.0) }; let wide = n + m + z(33.0);
        let r = Rect::new(bx.x + (w - wide) / 2, bx.y - z(28.0) - risen.max(0), wide, z(22.0)); let hot = a.hover == Hit::Chat(id.into(), On::Btn("end")); cv.shadow(r, 11.0 * k, 12.0 * k, z(4.0), 0.27); cv.round(r, 11.0 * k, if hot { mix(t.bg, t.fg, 0.1) } else { mix(t.bg, t.fg, 0.055) }, 1.0, 4.0); cv.frame(r, 11.0 * k, k, if hot { t.muted } else { t.border });
        cv.icon(r.x as f32 + 13.5 * k, r.y as f32 + 11.0 * k, icon("caret-down"), 11.0 * k, t.muted, false); cv.text(r.x + z(23.0), r.y + z(14.8), l, MEDIUM, 11.0 * k, t.fg); if m > 0 { cv.text(r.x + z(27.0) + n, r.y + z(14.8), &many, MEDIUM, 11.0 * k, t.muted); } hits.push((r, On::Btn("end"))); }
    composer(a, cv, &mut c, id, bx, &t, ih, quote, reply, lh, focus, &mut hits);
    if let Some(h) = c.hints.as_mut().filter(|_| focus) { crate::hints::paint(h, cv, id, &a.hover, bx, area.y, area.h, &t, k, &mut hits); }
    // The buttons under the text.
    let quota = a.plan_top(&pick.harness, &pick.model); if crate::usage::PLANS.contains(&&*pick.harness) { a.ask_limits(false); }
    let y = bx.y + ch - one - z(6.0) - z(28.0); let ok = mode.0 == "Stop" || c.edge.away == 0 && (mode.0 != "Send" || c.has_input() || mic > 1); c.calm = !ok; let lit = ["mode", "genui"].into_iter().find(|b| a.lit_chip(id, b)); let named = |c: &str| a.hover == Hit::Chat(id.into(), On::Btn(match c { "send" => "send", "attach" => "attach", "mic" => "mic", "model" => "model", "mode" => "mode", "genui" => "genui", _ => "ring" })) || lit == Some(c) || c == "model" && a.sheet.as_ref().is_some_and(|s| s.picks(id)) || c == "ring" && a.sheet.as_ref().is_some_and(|s| s.weighs(id, "ring")); let mut right = bx.x + w - one - z(6.0);
    { let r = Rect::new(right - z(28.0), y, z(28.0), z(28.0)); let hot = named("send"); if mode.0 == "Stop" { let red = if crate::theme::dark(t.bg) { mix(t.error, 0xe02020, 0.45) } else { t.error }; cv.round(r, 14.0 * k, if hot { mix(red, 0xffffff, 0.1) } else { red }, 1.0, 2.0); cv.round(Rect::new(r.x + z(9.0), r.y + z(9.0), z(10.0), z(10.0)), 2.5 * k, 0xffffff, 1.0, 4.0); } else if ok { let (paper, ink) = crate::chatview::plain_ink(&t); cv.round(r, 14.0 * k, if hot { mix(paper, ink, 0.14) } else { paper }, 1.0, 2.0); if mode.1 == "play" { play(cv, r.x as f32 + 14.5 * k, r.y as f32 + 14.0 * k, 12.0 * k, ink); } else { cv.icon(r.x as f32 + 14.0 * k, r.y as f32 + 14.0 * k, icon(match mode.1 { "queue" => "list-plus", i => i }), 14.0 * k, ink, false); } } else { cv.round(r, 14.0 * k, t.hover, 1.0, 2.0); cv.icon(r.x as f32 + 14.0 * k, r.y as f32 + 14.0 * k, icon("arrow-up"), 14.0 * k, t.dim, false); } hits.push((r, On::Btn("send"))); right = r.x - z(4.0); }
    let acc = a.agents.access(&pick.harness).iter().find(|x| x.0 == pick.access).copied().unwrap_or(("default", "Default", "shield")); let full = acc.1 == "Full access"; let effort = a.agents.effort_of(&pick.harness, &pick.model, &pick.effort); let ink = a.agents.ink(&pick.harness, t.fg); let bin = a.agents.bin(&pick.harness).to_owned(); let left = bx.x + z(7.0) + z(32.0);
    let mut l: Vec<Btn> = vec![Btn { on: "mic", w: z(28.0), icon: icon("microphone"), text: String::new(), more: String::new(), c: t.muted, logo: None }, Btn { on: "model", w: 0, icon: 0, text: a.agents.model_name(&pick, true), more: effort, c: t.fg, logo: Some((bin, ink)) }, Btn { on: "mode", w: 0, icon: icon(acc.2), text: acc.1.into(), more: String::new(), c: if full { t.error } else { t.muted }, logo: None }, Btn { on: "genui", w: z(28.0), icon: if off { crate::menu::SLASHED } else { icon("squares-four") }, text: String::new(), more: String::new(), c: t.muted, logo: None }]; if quota.is_some() { l.push(Btn { on: "ring", w: z(56.0), icon: 0, text: String::new(), more: String::new(), c: 0, logo: None }); }
    for b in &mut l { if b.w == 0 { b.w = if b.on == "model" { z(9.0) + z(15.0) + z(7.0) + cv.width(&b.text, MEDIUM, 13.0 * k) + if b.more.is_empty() { 0 } else { z(7.0) + cv.width(&b.more, REGULAR, 13.0 * k) } + z(9.0) } else { z(8.0) + z(14.0) + z(6.0) + cv.width(&b.text, MEDIUM, 12.5 * k) + z(8.0) }; } }
    let hidden = a.composer_hidden(); let hid = |k: &str| hidden.iter().any(|h| h == k || h == "a2ui" && k == "genui"); l.retain(|b| !hid(if b.on == "ring" { "ctx" } else { b.on }));
    // What there is no room for, goes: words first.
    let sum = |l: &[Btn]| l.iter().map(|b| b.w + z(4.0)).sum::<i32>(); if sum(&l) > right - left { l.retain(|b| b.on != "ring"); } if sum(&l) > right - left { if let Some(b) = l.iter_mut().find(|b| b.on == "mode") { b.text.clear(); b.w = z(28.0); } } if sum(&l) > right - left { l.retain(|b| b.on != "genui"); } if sum(&l) > right - left { if let Some(b) = l.iter_mut().find(|b| b.on == "model") { b.w -= if b.more.is_empty() { 0 } else { z(7.0) + cv.width(&b.more, REGULAR, 13.0 * k) }; b.more.clear(); } } if sum(&l) > right - left { l.retain(|b| b.on != "mic"); } if sum(&l) > right - left { l.retain(|b| b.on != "mode"); } let over = sum(&l) - (right - left); if over > 0 { if let Some(b) = l.iter_mut().find(|b| b.on == "model") { b.w = (b.w - over).max(z(33.0)); } }
    for b in l { let r = Rect::new(right - b.w, y, b.w, z(28.0)); let hot = named(b.on); if hot { cv.round(r, 13.0 * k, t.hover, 1.0, 4.0); } let cx = r.y as f32 + 14.0 * k; let mut x = r.x + if b.on == "model" { z(9.0) } else { z(8.0) };
        if b.on == "ring" {
            // The model's plan limit only: the context is under the box.
            let q = quota.unwrap_or(0.0); let (p, c) = (a.shown_use(q), crate::usage::heat(q, crate::flow::warning(&t), t.error).unwrap_or(t.fg));
            crate::usage::pill(cv, Rect::new(r.x + z(8.0), r.y + z(12.0), r.w - z(16.0), z(4.0)), &[(p / 100.0, c)], mix(t.surface, t.fg, 0.16));
        }
        else if let Some((n, ink)) = &b.logo { if let Some(l) = a.logos.get(n, z(15.0)) { cv.logo(x, r.y + z(6.5), z(15.0), l, *ink); } x += z(22.0); if b.more.is_empty() { cv.fit(x, r.y + z(18.6), r.x + r.w - z(6.0) - x, &b.text, MEDIUM, 13.0 * k, b.c); } else { x += cv.text(x, r.y + z(18.6), &b.text, MEDIUM, 13.0 * k, b.c); } if !b.more.is_empty() { cv.text(x + z(7.0), r.y + z(18.6), &b.more, REGULAR, 13.0 * k, t.muted); } }
        else if b.on == "mic" && mic == 2 { cv.round(r, 13.0 * k, mix(t.surface, t.accent, 0.16), 1.0, 4.0); cv.round(Rect::new(r.x + z(9.0), r.y + z(9.0), z(10.0), z(10.0)), 4.0 * k, t.error, 1.0, 4.0); } else if b.on == "mic" && mic == 1 { crate::shelf::spinner(cv, Rect::new(r.x + z(6.0), r.y + z(6.0), z(16.0), z(16.0)), t.muted, crate::shelf::turn()); }
        else if b.icon == crate::menu::SLASHED { crate::menu::slashed(cv, r.x as f32 + r.w as f32 / 2.0, cx, 16.0 * k, if hot { t.fg } else { b.c }, if hot { t.hover } else { t.surface }); }
        else if b.text.is_empty() { cv.icon(r.x as f32 + r.w as f32 / 2.0, cx, b.icon, 16.0 * k, if hot && b.c != t.error { t.fg } else { b.c }, false); } else { cv.icon(x as f32 + 7.0 * k, cx, b.icon, 14.0 * k, b.c, false); cv.text(x + z(20.0), r.y + z(18.4), &b.text, MEDIUM, 12.5 * k, if hot && b.c != t.error { t.fg } else { b.c }); } hits.push((r, On::Btn(b.on))); right = r.x - z(4.0); }
    if !hid("attach") { let r = Rect::new(bx.x + z(7.0), y, z(28.0), z(28.0)); let hot = named("attach"); if hot { cv.round(r, 13.0 * k, t.hover, 1.0, 4.0); } cv.icon(r.x as f32 + 14.0 * k, r.y as f32 + 14.0 * k, icon("paperclip"), 16.0 * k, if hot { t.fg } else { t.muted }, false); hits.push((r, On::Btn("attach"))); }
    if mic == 3 { cv.shade(Rect::new(bx.x + z(6.0), bx.y + z(6.0), bx.w - z(12.0), bx.h - z(12.0)), t.surface, 0.4); hits.retain(|h| !matches!(h.1, On::Btn(b) if b != "send")); }
    if tops { crate::foot::head(a, cv, id, Rect { h: area.y - whole.y, ..whole }.cut(&was), &chat, c.top, fresh, &mut hits); }
    // Where it works.
    let ring = c.context().and_then(|x| Some((x["used"].as_f64()? / x["max"].as_f64()? * 100.0).clamp(0.0, 100.0))).or((!c.segs.last().is_some_and(|s| s.meta["unsupported"] == true)).then_some(0.0));
    crate::foot::paint(a, cv, id, Rect::new(bx.x + z(6.0), bx.y + ch + z(4.0), w - z(12.0), z(24.0)), if hid("ctx") { None } else { ring }, c.unbounded(), &chat, &mut hits);
    if let Some((i, y)) = card { prompt_card(cv, &c, i, y, area, &t, k, &mut hits); }
    crate::chatmenu::cite_button(a, cv, &c, id, area, top, &t, &mut hits);
    if let Some(b) = head { cv.clip = whole.cut(&was); crate::trays::bar(a, cv, &mut c, id, b, Rect { h: area.y - whole.y, ..whole }, &t, &mut hits); }
    // Where the mouse finds all this.
    let tab = id.to_owned(); let mut new: Vec<(Rect, Hit)> = vec![(whole, Hit::Chat(tab.clone(), On::Body)), (bx, Hit::Chat(tab.clone(), On::Input))]; new.extend(a.block_hits(id)); new.extend(hits.into_iter().map(|(r, o)| (r, Hit::Chat(tab.clone(), o)))); if all { a.hits.splice(0..0, new); } else { let at = a.hits.iter().position(|h| matches!(&h.1, Hit::Chat(t, _) if *t == tab)).unwrap_or(0); let blocks = a.block_hits(id); a.hits.retain(|h| !matches!(&h.1, Hit::Chat(t, _) if *t == tab) && !(matches!(&h.1, Hit::Page(p) if p == crate::blocks::PAGE) && whole.has(h.0.x, h.0.y))); let _ = blocks; let at = at.min(a.hits.len()); a.hits.splice(at..at, new); }
    c.last = news; c.news = false; a.chats.insert(tab, c); cv.clip = was; if !all { done.push(whole); }
}
/// What was attached and shows above the text: pictures and files (the rest are only chips in it).
fn tiled(files: &[Value]) -> Vec<usize> { (0..files.len()).filter(|i| { let f = &files[*i]; yes(&f["path"]) && !["cite", "at", "thread", "url", "element", "skill", "reply"].iter().any(|k| yes(&f[*k]) || f[*k].is_object()) }).collect() }
/// How many tiles stand in a line, and how high at most two lines of them are.
fn shelf(n: usize, wide: i32, k: f32) -> (usize, i32) { let z = |v: f32| (v * k).round() as i32; let cols = ((wide + z(6.0)) / (z(64.0) + z(6.0))).max(1) as usize; let rows = n.div_ceil(cols).min(2) as i32; (cols, if rows == 0 { 0 } else { rows * (z(64.0) + z(6.0)) + z(2.0) }) }

#[allow(clippy::too_many_arguments)]
fn composer(a: &mut App, cv: &mut Canvas, c: &mut Chat, id: &str, bx: Rect, t: &Theme, ih: i32, quote: i32, reply: Option<(Vec<String>, String)>, lh: f32, focus: bool, hits: &mut Vec<(Rect, On)>) {
    let k = a.scale; let z = |v: f32| (v * k).round() as i32; let one = z(1.0).max(1); let clip = cv.clip;
    let drop = a.drop_on.as_deref() == Some(id); cv.round(bx, 26.0 * k, if drop { mix(t.bg, t.fg, 0.08) } else { t.surface }, 1.0, 4.0); cv.frame(bx, 26.0 * k, k, if drop { t.muted } else { t.border });
    let input = Rect::new(bx.x + one + z(12.0), bx.y + one + z(10.0) + quote, bx.w - z(26.0), ih); if a.mic_on(id) == 2 { c.input = Rect::default(); return a.mic_wave(cv, input); } c.input = input;
    let head = if c.editing.is_some() { z(40.8) } else { 0 };
    if head > 0 { let y = bx.y + one + z(10.0); cv.text(bx.x + z(17.0), y + z(22.6), "Editing queued message", REGULAR, 12.0 * k, t.muted); let n = cv.width("Cancel", REGULAR, 12.0 * k); let b = Rect::new(bx.x + bx.w - z(11.0) - n - z(16.0), y + z(6.0), n + z(16.0), z(24.8)); if a.hover == Hit::Chat(id.into(), On::Btn("unedit")) { cv.round(b, 10.0 * k, t.hover, 1.0, 4.0); } cv.text(b.x + z(8.0), y + z(22.6), "Cancel", REGULAR, 12.0 * k, t.accent); hits.push((b, On::Btn("unedit"))); }
    let tiles = tiled(&c.files); let (cols, under) = shelf(tiles.len(), bx.w - z(26.0), k);
    for (n, i) in tiles.iter().take(cols * 2).enumerate() {
        let f = &c.files[*i]; let (side, gap) = (z(64.0), z(6.0)); let r = Rect::new(bx.x + one + z(12.0) + (n % cols) as i32 * (side + gap), bx.y + one + z(10.0) + quote - under + (n / cols) as i32 * (side + gap), side, side);
        cv.round(r, 13.0 * k, t.hover, 1.0, 4.0);
        if n + 1 == cols * 2 && tiles.len() > cols * 2 { let l = format!("+{}", tiles.len() - n); let w = cv.width(&l, MEDIUM, 13.0 * k); cv.text(r.x + (side - w) / 2, r.y + z(37.0), &l, MEDIUM, 13.0 * k, t.muted); continue; }
        let pic = yes(&f["image"]) && a.pics.get(&json!({ "file": f["path"] }), side, side).map(|p| cv.picture(r, p, 13.0 * k, 4.0, 1.0)).is_some();
        if !pic { let (ic, col) = if yes(&f["image"]) { ("image", t.accent) } else { flow::file_icon(st(f, "name"), crate::theme::dark(t.bg)) }; cv.icon(r.x as f32 + 32.0 * k, r.y as f32 + 24.0 * k, icon(ic), 26.0 * k, col, false); cv.fit(r.x + z(5.0), r.y + z(55.0), side - z(10.0), st(f, "name"), REGULAR, 10.0 * k, t.fg); }
        hits.push((r, On::File(*i)));
        let x = Rect::new(r.x + r.w - z(20.0), r.y + z(2.0), z(18.0), z(18.0)); let hot = a.hover == Hit::Chat(id.into(), On::Unfile(*i)); cv.round(x, 9.0 * k, if hot { mix(t.bg, t.fg, 0.18) } else { t.surface }, 1.0, 2.0); cv.icon(x.x as f32 + 9.0 * k, x.y as f32 + 9.0 * k, icon("x"), 11.0 * k, if hot { t.fg } else { t.muted }, false); hits.push((x, On::Unfile(*i)));
    }
    if let Some((l, who)) = reply {
        let y = bx.y + one + z(10.0) + head; let r = Rect::new(bx.x + one + z(12.0), y, bx.w - z(26.0), quote - head - under - z(4.0)); cv.round(r, 13.0 * k, t.hover, 1.0, 4.0); cv.round(Rect::new(r.x + z(5.0), r.y + z(8.0), z(2.0), r.h - z(16.0)), k, t.muted, 1.0, 2.0);
        let hot = a.hover == Hit::Chat(id.into(), On::Btn("replied")); for (i, l) in l.iter().enumerate() { cv.text(r.x + z(12.0), y + z(28.0 + 12.2 + 16.0 * i as f32), l, REGULAR, 12.0 * k, if hot { t.fg } else { t.muted }); } hits.push((Rect { y: y + z(28.0), h: r.h - z(28.0), ..r }, On::Btn("replied")));
        cv.icon(r.x as f32 + 19.0 * k, y as f32 + 16.0 * k, icon("reply"), 14.0 * k, t.muted, false); cv.fit(r.x + z(32.0), y + z(20.2), r.w - z(64.0), &format!("Replying to {who}"), MEDIUM, 12.0 * k, t.muted);
        let b = Rect::new(r.x + r.w - z(26.0), y + z(6.0), z(20.0), z(20.0)); let hot = a.hover == Hit::Chat(id.into(), On::Btn("unreply")); if hot { cv.round(b, 10.0 * k, mix(t.bg, t.fg, 0.16), 1.0, 4.0); } cv.icon(b.x as f32 + 10.0 * k, b.y as f32 + 10.0 * k, icon("x"), 13.0 * k, if hot { t.fg } else { t.dim }, false); hits.push((b, On::Btn("unreply")));
    }
    let (row, cx) = c.edit.caret(cv.fonts); let tall = c.edit.tall(lh).round() as i32; let own = c.edit.lines.get(row).map_or(1.0, |l| l.h) * lh; if c.edit.last_seen() != Some(c.edit.cur) { let y = c.edit.top_of(row, lh) as i32; if y < c.edit.top { c.edit.top = y; } if y + own as i32 > c.edit.top + ih { c.edit.top = y + own.ceil() as i32 - ih; } c.edit.see(); } c.edit.top = c.edit.top.clamp(0, (tall - ih).max(0));
    cv.clip = Rect { x: input.x - z(2.0), w: input.w + z(6.0), ..input }.cut(&clip); let size = 14.0 * k; let up = |y: i32| y + ((lh - 1.14 * size) / 2.0).floor() as i32 + (0.92 * size).round() as i32;
    if let Some(t) = c.idea().filter(|_| c.edge.away == 0) {
        let w = cv.width("Tab", REGULAR, 10.5 * k) + z(12.0); let t = t.lines().next().unwrap_or(""); let n = cv.fit(input.x, up(input.y), input.w - w - z(12.0), t, REGULAR, size, a.theme.muted); let _ = n; let tw = cv.width(t, REGULAR, size).min(input.w - w - z(12.0));
        let r = Rect::new(input.x + tw + z(10.0), input.y + (lh as i32 - z(17.0)) / 2, w, z(17.0)); cv.frame(r, 5.0 * k, k, a.theme.line); cv.text(r.x + z(6.0), r.y + z(12.4), "Tab", REGULAR, 10.5 * k, a.theme.dim);
    } else if c.edit.text.is_empty() { let p = if c.edge.away != 0 { "This thread is working in another app. Wait for it to finish to send from here." } else if c.live.as_ref().and_then(|l| l.ask.as_ref()).is_some_and(|q| q["options"].as_array().is_some_and(|o| o.iter().any(|o| yes(&o["input"])))) { "Type your answer to the question above…" } else { "Ask anything. @ files, $ skills, / commands" }; cv.text(input.x, up(input.y), p, REGULAR, size, t.dim); }
    let s = c.edit.sel(); let sc = mix(t.surface, t.accent, 0.35);
    let mut down = 0.0; let mut ultra = false; let time = (now() % 1_000_000) as f32 / 1000.0; let still = !a.animates();
    for (i, l) in c.edit.lines.iter().enumerate() {
        let (lh, size) = (lh * l.h, size * l.h); let up = |y: i32| y + ((lh - 1.14 * size) / 2.0).floor() as i32 + (0.92 * size).round() as i32; let y = input.y + down as i32 - c.edit.top; down = (down + lh).round(); if y + lh as i32 <= input.y || y >= input.y + ih { continue; }
        if !s.is_empty() && s.start < l.at.end && s.end > l.at.start { let from = if s.start <= l.at.start { 0.0 } else { spot(c, cv, i, s.start) }; let to = if s.end >= l.at.end { l.pieces.last().map_or(0.0, |p| p.x + p.w) + 4.0 * k } else { spot(c, cv, i, s.end) }; cv.fill(Rect::new(input.x + from as i32, y, (to - from).ceil() as i32, lh.ceil() as i32), sc); }
        // What is written as code stands on a darker ground.
        let mut j = 0; while j < l.pieces.len() { let p = &l.pieces[j]; if !p.st.code { j += 1; continue; } let mut e = j; while l.pieces.get(e + 1).is_some_and(|n| n.st.code && !(l.pieces[e].st.pad && n.st.pad)) { e += 1; } let q = &l.pieces[e]; let h = if p.st.block { 15.0 } else { 17.0 }; let (x0, x1) = (input.x as f32 + p.x, input.x as f32 + q.x + q.w); if x1 > x0 { let r = Rect::new(x0.round() as i32, y + ((lh - h * k * l.h) / 2.0).round() as i32, (x1 - x0).round() as i32, (h * k * l.h).round() as i32); let bg = mix(t.surface, t.fg, 0.09); if p.st.block || !p.st.pad { cv.fill(r, bg); } else { cv.round(r, 6.0 * k, bg, 1.0, 4.0); } } j = e + 1; }
        for p in &l.pieces { let x = input.x + p.x.round() as i32; let s = p.st; if s.hide { continue; } if s.pad { if s.quote { cv.fill(Rect::new(x, y + z(2.8), z(2.0), z(16.0)), t.border); } continue; } let ink = match s.tone { 1 => t.dim, 2 => t.muted, 3 => t.accent, _ => t.fg }; let n = 14.0 * k * s.scale(); match p.kind { Kind::Chip(n) => { let f = &c.files; let f = f.iter().find(|f| st(f, "mention") == c.edit.chips[n].0); let (ic, col) = match f { Some(f) if yes(&f["cite"]) => ("quotes", t.accent), Some(f) if f["element"].is_object() => ("selection-all", t.palette[5]), Some(f) if yes(&f["url"]) => ("globe", t.muted), Some(f) if yes(&f["thread"]) => ("chats-circle", t.palette[2]), Some(f) if yes(&f["image"]) => ("image", t.accent), Some(f) if yes(&f["skill"]) => (if f["skill"] == "command" { "terminal" } else { "lightning" }, t.palette[3]), Some(f) if yes(&f["dir"]) => flow::file_icon("x/", crate::theme::dark(t.bg)), Some(f) => flow::file_icon(st(f, "name"), crate::theme::dark(t.bg)), None => ("file", t.muted) }; let ink = match f { Some(f) if yes(&f["cite"]) || yes(&f["image"]) => t.accent, Some(f) if f["element"].is_object() => t.palette[5], Some(f) if yes(&f["thread"]) => t.palette[2], Some(f) if yes(&f["skill"]) => t.palette[3], Some(f) if yes(&f["url"]) => t.palette[6], _ => t.palette[4] }; if let Some(u) = f.map(|f| st(f, "url")).filter(|u| ic == "globe" && !u.is_empty()) { crate::sources::draw(a, cv, x + z(1.0), y + ((lh - 14.0 * k) / 2.0).round() as i32, z(14.0), 13.0 * k, u, col); } else if !(ic == "image" && f.is_some_and(|f| yes(&f["path"]) && { let s = z(14.0); a.pics.get(&json!({ "file": f["path"] }), s, s).map(|p| cv.picture(Rect::new(x + z(1.0), y + ((lh - 14.0 * k) / 2.0).round() as i32, s, s), p, 4.0 * k, 4.0, 1.0)).is_some() })) { cv.icon(x as f32 + 8.0 * k, y as f32 + lh / 2.0, icon(ic), 13.0 * k, col, false); } cv.text(x + z(18.0), up(y), &c.edit.label[n], REGULAR, size, ink); if a.drag.is_none() && matches!(&a.hover, Hit::Chat(i, On::Input) if i == id) && { let m = a.pointer(); input.has(m.0, m.1) && Rect::new(x, y, p.w as i32, lh as i32).has(m.0, m.1) } { let n = cv.width(&c.edit.label[n], REGULAR, size); cv.fill(Rect::new(x + z(18.0), up(y) + z(3.0), n, one), ink); } } Kind::Word => { cv.text(x, up(y), &c.edit.text[p.at.clone()], REGULAR, size, t.accent); } Kind::Plain if s.ultra => { ultra = true; let word = &c.edit.text[p.at.clone()]; for (i, ch) in word.char_indices() { let f = cv.fonts.line(&word[..i], crate::edit::weight(s), n).1; cv.text(x + f.round() as i32, up(y), ch.encode_utf8(&mut [0; 4]), crate::edit::weight(s), n, rainbow(f / p.w.max(1.0), if still { None } else { Some(time) })); } }
            Kind::Plain if s.bullet > 0 => { cv.text(x, up(y), if s.bullet == 1 { "•" } else { "◦" }, REGULAR, n, t.muted); }
            Kind::Plain => { let w = &c.edit.text[p.at.clone()]; if s.code { let mut at = 0; let room = cv.clip; for ch in w.chars() { cv.letter(input.x + (p.x + at as f32 * 0.6 * n).round() as i32, up(y), ch, s.bold, s.italic, n, ink, room); at += flow::cells(ch); } } else { cv.text(x, up(y), w, crate::edit::weight(s), n, ink); if s.tone == 3 { cv.fill(Rect::new(x, up(y) + z(2.0), p.w.round() as i32, one), ink); } if s.strike { cv.fill(Rect::new(x, up(y) - (n * 0.3).round() as i32, p.w.round() as i32, one), ink); } } } } }
    }
    if ultra && !still { c.moves = true; }
    if focus && a.blink_on { let y = input.y + c.edit.top_of(row, lh).round() as i32 - c.edit.top; cv.fill(Rect::new(input.x + cx.round() as i32, y + z(2.0), one.max(z(1.4)), own as i32 - z(4.0)), t.fg); } cv.clip = clip; let _ = (MEDIUM, json!(null)); let _: Option<Part> = None;
}
/// The colors of a word that asks for more thought, going by in two seconds.
fn rainbow(at: f32, time: Option<f32>) -> u32 { const C: [u32; 7] = [0xf28ca8, 0xf6b477, 0xf1d880, 0xa9d78c, 0x89ccea, 0xbf9aeb, 0xf28ca8]; let f = match time { Some(t) => (at / 2.0 + t / 2.0).rem_euclid(1.0), None => at.clamp(0.0, 1.0) } * 6.0; let i = (f as usize).min(5); mix(C[i], C[i + 1], f - i as f32) }
fn spot(c: &Chat, cv: &mut Canvas, row: usize, i: usize) -> f32 { let (r, x) = c.edit.spot(cv.fonts, i); if r == row { x } else { c.edit.lines[row].pieces.last().map_or(0.0, |p| p.x + p.w) } }

/// What a mark at the left stands for: the message, and how the answer to it begins.
#[allow(clippy::too_many_arguments)]
fn prompt_card(cv: &mut Canvas, c: &Chat, i: usize, y: i32, area: Rect, t: &Theme, k: f32, hits: &mut Vec<(Rect, On)>) {
    let z = |v: f32| (v * k).round() as i32; let one = z(1.0).max(1); let Some((title, reply)) = c.told(i) else { return }; let w = z(320.0).min(area.w - z(48.0)); let tw = w - 2 * (one + z(12.0)); if tw < z(40.0) { return; }
    let title = if title.is_empty() { "User message" } else { &title }; let mut l = crate::view::wrap(cv, &reply, tw, 14.0 * k); l.retain(|l| !l.is_empty()); let more = l.len() > 3; l.truncate(3); let h = 2 * (one + z(12.0)) + z(20.0) + if l.is_empty() { 0 } else { z(4.0) + l.len() as i32 * z(20.0) };
    let r = Rect::new(area.x + z(36.0), (y - h / 2).clamp(area.y + z(4.0), (area.y + area.h - h - z(4.0)).max(area.y + z(4.0))), w, h); cv.shadow(r, 13.0 * k, 24.0 * k, z(8.0), 0.27); cv.round(r, 13.0 * k, mix(t.bg, t.fg, 0.1), 1.0, 4.0); cv.frame(r, 13.0 * k, k, t.line);
    let x = r.x + one + z(12.0); let mut y = r.y + one + z(12.0); cv.fit(x, y + z(14.9), tw, title, MEDIUM, 14.0 * k, t.fg); y += z(24.0);
    for (n, i) in l.iter().enumerate() { let s: String = i.iter().map(|p| p.0.as_str()).collect(); let s = if more && n == 2 { format!("{} …", s.trim_end()) } else { s }; cv.fit(x, y + z(14.9), tw + z(2.0), &s, REGULAR, 14.0 * k, t.muted); y += z(20.0); }
    hits.push((r, On::Tick(i)));
}
