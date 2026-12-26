//! How the pilot gets by without a model, or with less of one: a model's time to think is nearly all the time a task
//! takes, whatever the model. Plain commands ("open github.com", "click Save") are read here and done at once. A goal
//! that was reached before is done again with the lines that worked, as long as the page is the one they were written for.
use crate::util::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;

// ── The controls of an outline: [l3 Pricing], [c0 input "Search" = "lamp"], [c9] text of a row ──
/// What a control is called, without its id and what it holds now; and the id.
fn controls(outline: &str) -> Vec<(String, String, String)> {
    let id = re!(r#"\[((?:f\d)?([a-z])\d+)(?: ((?:"[^"]*"|[^\]"])*))?\]"#);
    let mut l = vec![];
    for line in outline.split('\n') {
        for m in id.captures_iter(line) {
            let rest = m.get(3).map_or("", |r| r.as_str());
            let (kind, name) = match re!(r#"^(\w+) "([^"]*)""#).captures(rest) {
                Some(q) => (q[1].to_owned(), q[2].to_owned()),
                None if rest.is_empty() => ("row".into(), line[m.get(0).unwrap().end()..].split('[').next().unwrap().trim().chars().take(60).collect()),
                None => (m[2].to_owned(), re!(r"( (disabled|selected|focused|open|closed|pressed|on|off|empty))+$").replace(rest, "").into_owned()),
            };
            l.push((m[1].to_owned(), kind, name));
        }
    }
    l
}
const MARK: char = '\u{1}';
/// A line that can be said again on another drawing of the page: ids become names. None: it points at a place.
pub fn portable(line: &str, outline: &str) -> Option<String> {
    let line = re!(r"^(?:[-*•]\s+|\d+[.)]\s+)").replace(line.trim(), "").trim_matches('`').to_owned();
    let verb = line.split([' ', ':']).next()?.to_lowercase();
    if matches!(&*verb, "js" | "look") { return None; }
    let all = controls(outline);
    let mark = |id: &str| -> Option<String> {
        let c = all.iter().find(|c| c.0 == id).filter(|c| !c.2.is_empty())?;
        let n = all.iter().filter(|x| x.1 == c.1 && x.2 == c.2).position(|x| x.0 == id)?;
        Some(format!("{MARK}{}|{}{MARK}{n}{MARK}", c.1, c.2))
    };
    let Some(m) = re!(r"^([A-Za-z]+:?\s+)\[?((?:f\d)?[a-z]\d+)(?:\]|\b)(?s:(.*))$").captures(&line).filter(|_| !matches!(&*verb, "go" | "open" | "press" | "say" | "wait" | "find")) else {
        return (!re!(r"^[a-z]+\s+\d+(\.\d+)?\s*,\s*\d").is_match(&line)).then_some(line);
    };
    let mut rest = m[3].to_owned();
    if verb == "drag" { let t = re!(r"^(\s*(?:to|->|→)?\s*)\[?((?:f\d)?[a-z]\d+)\]?\s*$").captures(&rest)?; rest = format!("{}{}", &t[1], mark(&t[2])?); }
    Some(format!("{}{}{rest}", &m[1], mark(&m[2])?))
}
/// The line for the page as it is now. None: what it uses isn't there.
fn here(line: &str, outline: &str) -> Option<String> {
    let (all, mut ok) = (controls(outline), true);
    let t = re!("\u{1}([^\u{1}|]*)\\|([^\u{1}]*)\u{1}(\\d+)\u{1}").replace_all(line, |m: &regex::Captures| all.iter().filter(|c| c.1 == m[1] && c.2 == m[2]).nth(m[3].parse().unwrap_or(0)).map_or_else(|| { ok = false; String::new() }, |c| c.0.clone())).into_owned();
    ok.then_some(t)
}

// ── Goals reached before ──
#[derive(Clone, Debug, PartialEq)]
pub struct Turn { /** The page it was written for: with the values as slots, and as it was. */ pub page: String, pub raw: String, pub lines: Vec<String> }
/// Values of a goal ("Rabat", 7) are slots: the same goal with others finds it too.
#[derive(Clone, Debug)]
pub struct Recipe { goal: String, values: Vec<String>, pub turns: Vec<Turn>, pub done: String, /** The page the answer was read from. "": it was given blindly. */ pub last: String, at: i64, /** With other values than then. */ other: bool }
fn hash(s: &str) -> String { format!("{:016x}", s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))) }
/// `v` as a word of its own, not inside another.
fn swap(s: &str, v: &str, to: &str) -> String {
    if v.is_empty() { return s.into(); }
    let (low, v) = (s.to_lowercase(), v.to_lowercase());
    if low.len() != s.len() { return s.replace(&v, to); } // letters whose lower case is longer
    let (mut out, mut at) = (String::new(), 0);
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    while let Some(i) = low[at..].find(&v).map(|i| i + at) {
        let e = i + v.len();
        let own = !(word(low[..i].chars().next_back()) && word(v.chars().next())) && !(word(low[e..].chars().next()) && word(v.chars().next_back()));
        out += &s[at..i];
        out += if own { to } else { &s[i..e] };
        at = e;
    }
    out + &s[at..]
}
fn slot(i: usize) -> String { format!("\u{2}{i}\u{2}") }
fn slots(s: &str, values: &[String]) -> String { values.iter().enumerate().fold(s.to_owned(), |s, (i, v)| swap(&s, v, &slot(i))) }
fn filled(s: &str, values: &[String]) -> String { values.iter().enumerate().fold(s.to_owned(), |s, (i, v)| s.replace(&slot(i), v)) }
/// A page as the model saw it, without ids and focus, which differ between two drawings of the same thing.
fn page(url: &str, outline: &str, values: &[String]) -> String {
    let t = re!(r"\[(?:f\d)?[a-z]\d+").replace_all(outline, "[").replace(" focused]", "]");
    hash(&slots(&format!("{}\n{t}", url.split('#').next().unwrap()), values))
}
/// The values of a goal: what of it was typed or chosen, and its numbers that stand in a line.
fn values(goal: &str, lines: &[&String]) -> Vec<String> {
    let mut l: Vec<String> = vec![];
    let mut add = |v: &str| { let v = v.trim(); if v.chars().count() < 60 && !v.is_empty() && !l.iter().any(|x| x.eq_ignore_ascii_case(v)) && swap(goal, v, "\u{3}") != goal { l.push(v.into()); } };
    for t in lines { if let Some(m) = re!(r#"(?i)^(?:type|fill|paste|select)\b(?s:.*)"((?:[^"\\]|\\.)*)""#).captures(t) { add(&m[1]); } }
    for m in re!(r"\d[\d.,:/-]*\d|\d").find_iter(goal) { if lines.iter().any(|t| swap(t, m.as_str(), "\u{3}") != **t) { add(m.as_str()); } }
    l.sort_by_key(|v| std::cmp::Reverse(v.len())); // "blue lamp" before "blue"
    l
}
fn plain(s: &str) -> String { re!(r"\s+").replace_all(s.trim().trim_end_matches(['.', '!', ' ']), " ").to_lowercase() }
/// Points at what was said before, or holds what must not be kept.
pub fn stands_alone(goal: &str, past: bool) -> bool {
    if goal.chars().count() > 600 || re!(r"(?i)\b(password|passcode|mot de passe|contraseña|cvv|pin code|secret|token|credit card|card number)\b").is_match(goal) { return false; }
    !past || (goal.chars().all(|c| (c as u32) < 0x250) && !re!(r"(?i)\b(it|its|that|this|these|those|them|they|again|other|others|another|next|previous|same|also|more|one|ones|too|instead|continue|autre|suivante?|encore|même|ça|celui|celle|le précédent|lui|aussi)\b").is_match(goal))
}
impl Recipe {
    /// `turns`: (address, page, its lines). `last`: address and page the answer was read from.
    pub fn new(goal: &str, turns: &[(String, String, Vec<String>)], done: &str, last: Option<(String, String)>) -> Option<Recipe> {
        let goal = plain(goal);
        let mut l: Vec<&(String, String, Vec<String>)> = vec![];
        for t in turns.iter().filter(|t| !t.2.is_empty()) {
            // Back where it was before: what lies between led nowhere.
            if let Some(i) = l.iter().position(|x| page(&x.0, &x.1, &[]) == page(&t.0, &t.1, &[])) { l.truncate(i); }
            l.push(t);
        }
        if l.is_empty() || l.len() > 25 || done.chars().count() > 2000 { return None; }
        let v = values(&goal, &l.iter().flat_map(|t| &t.2).collect::<Vec<_>>());
        // One that begins with the address of a site it names does not depend on where it is said.
        let anywhere = |i: usize, t: &[String]| i == 0 && t[0].strip_prefix("go ").and_then(|u| url::Url::parse(u).ok()).and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").split('.').next().unwrap().to_owned())).is_some_and(|h| goal.contains(&*h));
        Some(Recipe { turns: l.iter().enumerate().map(|(i, t)| Turn { page: if anywhere(i, &t.2) { "*".into() } else { page(&t.0, &t.1, &v) }, raw: page(&t.0, &t.1, &[]), lines: t.2.iter().map(|x| slots(x, &v)).collect() }).collect(), done: slots(done, &v), last: last.map_or(String::new(), |(u, o)| page(&u, &o, &v)), goal: slots(&goal, &v), values: v, at: now_ms() as i64, other: false })
    }
    /// The same for this goal, if it is one of its kind.
    fn fits(&self, goal: &str) -> Option<Recipe> {
        let g = plain(goal);
        if g == filled(&self.goal, &self.values).to_lowercase() { return Some(self.clone()); }
        if self.values.is_empty() { return None; }
        let (mut pat, mut order) = ("^".to_owned(), vec![]);
        for (i, p) in self.goal.split('\u{2}').enumerate() {
            if i % 2 == 0 { pat += &regex::escape(p); continue; }
            let n: usize = p.parse().ok()?;
            if order.contains(&n) { return None; } // said twice
            order.push(n);
            pat += if self.values.get(n)?.starts_with(|c: char| c.is_ascii_digit()) { r"(\d[\d.,:/-]*)" } else { "(.+?)" };
        }
        let m = regex::Regex::new(&(pat + "$")).ok()?.captures(&g)?;
        let mut v = self.values.clone();
        for (i, n) in order.into_iter().enumerate() {
            let new = &m[i + 1];
            let words = |s: &str| s.split_whitespace().count();
            if words(new) > words(&v[n]) + 2 || (re!(r"(?i)(,|;|\b(and|then|or|et|puis|ou|y|und)\b)").is_match(new) && !re!(r"(?i)(,|;|\b(and|then|or|et|puis|ou|y|und)\b)").is_match(&v[n])) { return None; }
            // As it was written, with its capitals.
            v[n] = goal.to_lowercase().find(new).and_then(|i| goal.get(i..i + new.len())).unwrap_or(new).into();
        }
        Some(Recipe { values: v, other: true, ..self.clone() })
    }
    pub fn at(&self, i: usize, url: &str, outline: &str) -> bool { self.turns.get(i).is_some_and(|t| t.page == "*" || t.raw == page(url, outline, &[]) || t.page == page(url, outline, &self.values)) }
    pub fn ended(&self, url: &str, outline: &str) -> bool { self.last.is_empty() || self.last == page(url, outline, &self.values) }
    pub fn answer(&self) -> String { filled(&self.done, &self.values) }
    /// The lines of a turn on this page. Second: another value picks what is used ("trip 8" for "trip 7"): to be checked.
    pub fn lines(&self, i: usize, outline: &str) -> Option<(Vec<String>, bool)> {
        let t = self.turns.get(i)?;
        let picks = self.other && t.lines.iter().any(|l| l.split(MARK).nth(1).is_some_and(|n| n.contains('\u{2}')) || re!("(?i)^(click|dblclick|rightclick|hover|check|uncheck|scroll|drag)\\s+[\"“][^\"”]*\u{2}").is_match(l));
        Some((t.lines.iter().map(|l| here(&filled(l, &self.values), outline)).collect::<Option<_>>()?, picks))
    }
}

// ── Kept between starts of the app ──
static LOCK: Mutex<()> = Mutex::new(());
fn file() -> PathBuf { config_dir().join("page-recipes.json") }
fn all() -> Vec<Recipe> {
    let s = |v: &Value| v.as_str().unwrap_or("").to_owned();
    let l = |v: &Value| v.as_array().into_iter().flatten().map(s).collect::<Vec<_>>();
    crate::config::read_json(&file()).and_then(|v| Some(v.as_array()?.iter().map(|r| Recipe { goal: s(&r["goal"]), values: l(&r["values"]), turns: r["turns"].as_array().into_iter().flatten().map(|t| Turn { page: s(&t["page"]), raw: s(&t["raw"]), lines: l(&t["lines"]) }).collect(), done: s(&r["done"]), last: s(&r["last"]), at: r["at"].as_i64().unwrap_or(0), other: false }).collect())).unwrap_or_default()
}
fn save(l: &[Recipe]) {
    let v: Vec<Value> = l.iter().map(|r| json!({ "goal": r.goal, "values": r.values, "turns": r.turns.iter().map(|t| json!({ "page": t.page, "raw": t.raw, "lines": t.lines })).collect::<Vec<_>>(), "done": r.done, "last": r.last, "at": r.at })).collect();
    crate::config::write_json(&file(), &v.into());
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(file(), std::fs::Permissions::from_mode(0o600)); }
}
const MONTH: i64 = 30 * 86_400_000;
/// How a goal was reached before; of several, the one that starts on this page.
pub fn known(goal: &str, url: &str, outline: &str) -> Option<Recipe> {
    let _l = LOCK.lock().unwrap();
    let now = now_ms() as i64;
    let l: Vec<Recipe> = all().iter().rev().filter(|r| now - r.at < MONTH).filter_map(|r| r.fits(goal)).collect();
    l.iter().find(|r| r.at(0, url, outline)).or_else(|| l.iter().find(|r| r.lines(0, outline).is_some())).cloned()
}
pub fn keep(r: Recipe) {
    let _l = LOCK.lock().unwrap();
    let mut l = all();
    l.retain(|x| x.goal != r.goal || x.turns.first().map(|t| &t.page) != r.turns.first().map(|t| &t.page));
    l.push(r);
    if l.len() > 200 { l.drain(..l.len() - 200); }
    save(&l);
}
/// It was wrong, or the person stopped it.
pub fn drop(r: &Recipe) { let _l = LOCK.lock().unwrap(); let mut l = all(); let n = l.len(); l.retain(|x| x.goal != r.goal); if l.len() != n { save(&l); } }

// ── Plain commands ──
const VERBS: &str = r"open|go|goto|visit|click|press|tap|hit|push|search|look|find|type|enter|write|scroll|reload|refresh|select|choose|pick|check|tick|fill|book|buy|add|tell|show|give|read|say|summarize|summarise|list|compare|sort|filter|download|upload|send|save|log|sign|close|play|copy|make|get|create|delete|remove|set|switch|change|use|come|return|ouvre|ouvrir|va|aller|clique|cliquer|cherche|chercher|écris|écrire|défile|dis|donne|montre|recharge";
/// "open x.com and search for y": its parts. An "and" only parts it in front of something to do.
pub fn parts(goal: &str) -> Vec<String> {
    let goal = goal.trim();
    let (mut l, mut from) = (vec![], 0);
    for m in re!(r"(?i)\s*[,;.]?\s+(?:and then|then|and|puis|et puis|et|&)\s+|\s*[,;]\s+|\n+").find_iter(goal) {
        let next = re!(&format!(r"(?i)^(?:{VERBS})\b")).is_match(&goal[m.end()..]);
        let open = goal[..m.start()].matches('"').count() % 2 == 1;
        if next && !open && m.start() > from { l.push(goal[from..m.start()].to_owned()); from = m.end(); }
    }
    l.push(goal[from..].to_owned());
    l
}
const SITES: [(&str, &str, &str); 16] = [("google", "https://www.google.com/", "search?q="), ("youtube", "https://www.youtube.com/", "results?search_query="), ("github", "https://github.com/", "search?q="), ("wikipedia", "https://www.wikipedia.org/", "w/index.php?search="), ("gmail", "https://mail.google.com/", ""), ("google maps", "https://www.google.com/maps/", "search/"), ("reddit", "https://www.reddit.com/", "search/?q="), ("facebook", "https://www.facebook.com/", ""), ("instagram", "https://www.instagram.com/", ""), ("linkedin", "https://www.linkedin.com/", ""), ("amazon", "https://www.amazon.com/", "s?k="), ("duckduckgo", "https://duckduckgo.com/", "?q="), ("bing", "https://www.bing.com/", "search?q="), ("stack overflow", "https://stackoverflow.com/", "search?q="), ("npm", "https://www.npmjs.com/", "search?q="), ("whatsapp", "https://web.whatsapp.com/", "")];
/// One plain command: its line, and what to say once it is done. None: this needs a model.
pub fn plainly(part: &str, outline: &str) -> Option<(String, String)> {
    let s = re!(r"(?i)^(?:(?:please|pls|plz|can you|could you|just|now|ok|okay|hey|s'il te pla[iî]t|stp)[\s,]+)+").replace(part.trim(), "");
    let s = re!(r"(?i)[\s,]*(?:\b(?:please|pls|plz|for me|stp)\b)?[\s.!]*$").replace(&s, "").into_owned();
    if s.is_empty() || s.len() > 160 || s.contains(MARK) { return None; }
    let all = controls(outline);
    let bare = |t: &str| re!(r"\s+").replace_all(t.trim().trim_matches(['"', '“', '”', '\'', '«', '»', ' ']), " ").into_owned();
    // The one control of that name.
    let one = |t: &str, fields: bool| -> Option<(String, String)> {
        let want = bare(t).to_lowercase();
        let field = |k: &str| matches!(k, "input" | "textarea" | "select" | "searchbox" | "combobox" | "textbox" | "editor" | "field" | "password");
        let l: Vec<_> = all.iter().filter(|c| !c.2.is_empty() && c.2.to_lowercase() == want && (!fields || field(&c.1))).collect();
        (l.len() == 1).then(|| (l[0].0.clone(), l[0].2.clone()))
    };
    let said = |t: &str| serde_json::to_string(&t).unwrap();
    let q = |t: &str| url::form_urlencoded::byte_serialize(t.as_bytes()).collect::<String>();
    if let Some(m) = re!(r"(?i)^(?:scroll|go|défile|descends|page)\s*(?:to the |to |vers le |en |a little |a bit )?(down|up|top|bottom|bas|haut)(?: of (?:the )?page)?$").captures(&s) {
        let w = match &*m[1].to_lowercase() { "bas" => "down".into(), "haut" => "up".into(), w => w.to_owned() };
        let to = matches!(&*w, "top" | "bottom"); return Some((format!("scroll {w}"), if to { format!("At the {w} of the page.") } else { format!("Scrolled {w}.") }));
    }
    if re!(r"(?i)^(?:go |come |va |retourne )?(?:back|en arrière)(?: to the (?:last|previous) page)?$").is_match(&s) { return Some(("back".into(), "Went back.".into())); }
    if re!(r"(?i)^(?:go )?forward$").is_match(&s) { return Some(("forward".into(), "Went forward.".into())); }
    if re!(r"(?i)^(?:reload|refresh|recharger?|actualiser?)(?: (?:the |this |la )?(?:page|tab|site))?$").is_match(&s) { return Some(("reload".into(), "Reloaded the page.".into())); }
    if let Some(m) = re!(r"(?i)^(?:press|hit)(?: the)? (enter|escape|esc|tab|space|backspace|(?:ctrl|cmd|shift|alt)\+[\w+]+|arrow ?(?:up|down|left|right))(?: key)?$").captures(&s) { let k = match &*m[1].to_lowercase() { "esc" => "Escape".into(), _ => m[1].replace(' ', "") }; return Some((format!("press {k}"), format!("Pressed {k}."))); }
    if let Some(m) = re!(r"(?i)^(?:search|look|google|cherche|chercher|recherche)(?: (?:for|up))?\s+(.+?)(?:\s+(?:on|in|sur|dans)\s+([\w .]+))?$").captures(&s) {
        let (what, by) = (bare(&m[1]), s.to_lowercase().starts_with("google"));
        if what.split_whitespace().count() > 8 || re!(r"(?i)^(at|into|like|how|what|why|which|the (?:cheap|best|new|near)\w*|a|an|in|on)\b").is_match(&what) { return None; }
        if let Some(site) = m.get(2).map(|x| x.as_str().trim().to_lowercase()).filter(|w| !matches!(&**w, "this page" | "this site" | "the page" | "the site" | "here" | "page")).or(by.then(|| "google".into())) {
            let s = SITES.iter().find(|x| x.0 == site.trim_end_matches(".com") && !x.2.is_empty())?;
            return Some((format!("go {}{}{}", s.1, s.2, q(&what)), format!("Searched {} for {what}.", s.0)));
        }
        let l: Vec<_> = all.iter().filter(|c| matches!(&*c.1, "input" | "searchbox" | "combobox" | "textarea") && re!(r"(?i)\b(search|recherche|rechercher|chercher|buscar|suche|find)|بحث").is_match(&c.2)).collect();
        return (l.len() == 1).then(|| (format!("type {} {} enter", l[0].0, said(&what)), format!("Searched for {what}.")));
    }
    if let Some(m) = re!(r#"(?i)^(?:type|enter|write|put|fill|écris|écrire)\s+(["“«'].+?["”»']|\S+)\s+(?:in|into|in the|into the|to|dans|dans le)\s+(.+?)(?:\s+(?:field|box|input|champ))?$"#).captures(&s) {
        let (id, name) = one(re!(r"(?i)^(the|le|la)\s+").replace(&m[2], "").as_ref(), true)?; let t = bare(&m[1]);
        return Some((format!("type {id} {}", said(&t)), format!("Typed it into {name}.")));
    }
    if let Some(m) = re!(r"(?i)^(open|go to|goto|go|visit|navigate to|take me to|ouvre|ouvrir|va sur|aller sur|aller à|click(?: on)?|press|tap(?: on)?|hit|clique(?: sur)?|cliquer sur)\s+(.+)$").captures(&s) {
        let (verb, what) = (m[1].to_lowercase(), bare(&m[2])); let press = re!(r"^(click|press|tap|hit|cliq)").is_match(&verb);
        if !press && re!(r"(?i)^(https?://\S+|localhost(:\d+)?(/\S*)?|(\d{1,3}\.){3}\d{1,3}(:\d+)?(/\S*)?|([\w-]+\.)+[a-z]{2,}(:\d+)?(/\S*)?)$").is_match(&what) && !re!(r"(?i)^[^/]*\.(pdf|txt|js|ts|css|html|py|rs|md|json|png|jpe?g|zip|csv|xlsx?|docx?)$").is_match(&what) { return Some((format!("go {what}"), format!("Opened {}.", what.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/')))); }
        let short = re!(r"(?i)^(?:the|le|la|les)\s+|\s+(?:button|link|tab|menu|page|section|item|bouton|lien|onglet)$").replace_all(&what, "").into_owned();
        if let Some((id, name)) = one(&what, false).or_else(|| one(&short, false)) { return Some((format!("click {id}"), if press { format!("Clicked {name}.") } else { format!("Opened {name}.") })); }
        if !press { let w = short.to_lowercase(); let n = SITES.iter().find(|x| x.0 == w)?; return Some((format!("go {}", n.1), format!("Opened {}.", short))); }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    const HOME: &str = "[l0 Home] [l1 Trips] [l2 Sign in]\n# Find a trip\nFrom [c0 input \"From\" empty] To [c1 input \"To\" = \"x\"] [c2 select \"Class\" = \"Second\": Second | First] [c3 Search] [c4 input \"Search trips\" empty focused]";
    #[test] fn plain_commands() {
        let p = |s: &str| plainly(s, HOME).map(|x| x.0);
        for (s, l) in [("open github.com", "go github.com"), ("Please open https://a.b/c?d=1.", "go https://a.b/c?d=1"), ("go to localhost:3000", "go localhost:3000"), ("click Search", "click c3"), ("click the \"Sign in\" link", "click l2"), ("open Trips", "click l1"), ("scroll down", "scroll down"), ("scroll to the bottom of the page", "scroll bottom"), ("go back", "back"), ("refresh the page", "reload"), ("search for blue lamps", "type c4 \"blue lamps\" enter"), ("search rust on github", "go https://github.com/search?q=rust"), ("type \"Rabat\" in From", "type c0 \"Rabat\""), ("open 127.0.0.1:81/a.html", "go 127.0.0.1:81/a.html"), ("open youtube", "go https://www.youtube.com/"), ("press enter", "press enter")] {
            assert_eq!(p(s).as_deref(), Some(l), "{s}");
        }
        for s in ["open the cheapest trip", "click Delete", "find the price of trip 7", "search for the cheapest hotel in fes", "summarize this page", "book a trip to Rabat", "open report.pdf", "what is this?", ""] { assert_eq!(p(s), None, "{s}"); }
        assert_eq!(parts("open github.com and search for rust, then click Search"), ["open github.com", "search for rust", "click Search"]);
        assert_eq!(parts("click Terms and Conditions"), ["click Terms and Conditions"]);
    }
    #[test] fn a_goal_again() {
        let list = "[l5 Details of trip 7]\n[l6 Details of trip 8]";
        let t = |url: &str, o: &str, l: &[&str]| (url.to_owned(), o.to_owned(), l.iter().map(|x| portable(x, o).unwrap()).collect::<Vec<_>>());
        let turns = [t("http://a/", HOME, &["type c0 \"Rabat\"", "click c3"]), t("http://a/list", list, &["click l5"])];
        let r = Recipe::new("Book trip 7 from Rabat.", &turns, "Booked trip 7.", Some(("http://a/item?i=7".into(), "Booked trip 7".into()))).unwrap();
        // The same words: the same lines, with the ids of today.
        let same = r.fits("book trip 7 from rabat").unwrap();
        let later = HOME.replace("c0", "c10").replace("c3 ", "c9 ").replace(" focused", "");
        assert!(same.at(0, "http://a/", &later) && !same.at(0, "http://a/", &(later.clone() + "\nSold out")) && !same.at(0, "http://b/", &later));
        assert_eq!(same.lines(0, &later), Some((vec!["type c10 \"Rabat\"".into(), "click c9".into()], false)));
        assert_eq!(same.lines(0, "nothing"), None);
        // Other values.
        let r = r.fits("Book trip 8 from Fes").unwrap();
        assert!(r.at(0, "http://a/", HOME));
        assert_eq!(r.lines(0, HOME).unwrap().0[0], "type c0 \"Fes\"");
        assert_eq!(r.lines(1, list), Some((vec!["click l6".into()], true)));
        assert!(r.ended("http://a/item?i=8", "Booked trip 8") && !r.ended("http://a/item?i=8", "Trip 8 is full"));
        assert_eq!(r.answer(), "Booked trip 8.");
        for g in ["book trip 8 from fes and cancel trip 9", "book the cheapest trip", "cancel trip 7 from rabat"] { assert!(r.fits(g).is_none(), "{g}"); }
        assert!(portable("click 10,20", HOME).is_none() && portable("js 1", HOME).is_none() && portable("click c99", HOME).is_none());
        assert!(stands_alone("open the next one", false) && !stands_alone("open the next one", true) && !stands_alone("type my password", false));
    }
}
