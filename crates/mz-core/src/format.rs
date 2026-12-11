//! Text of both networks -> safe HTML for the message window.
//!
//! Everything is escaped first; only these tags come out: b, i, u, s, code, pre, a (http,
//! https, mailto, tg links), span.spoiler, span.mention and blockquote. So the interface
//! can show the result as HTML.

use fancy_regex::Regex as FRegex;
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn safe_url(u: &str) -> Option<String> {
    let l = u.trim().to_lowercase();
    if l.starts_with("http://") || l.starts_with("https://") || l.starts_with("mailto:") || l.starts_with("tg://") {
        Some(escape(u.trim()))
    } else {
        None
    }
}

fn url_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r#"https?://[^\s<>"\u{e000}]+[^\s<>"\u{e000}.,;:!?)\]'’”]"#).unwrap())
}

/// Plain text with clickable links (and line breaks) as HTML.
pub fn linkify(text: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for m in url_re().find_iter(text) {
        out.push_str(&escape(&text[last..m.start()]));
        let u = escape(m.as_str());
        out.push_str(&format!(r#"<a href="{u}">{u}</a>"#));
        last = m.end();
    }
    out.push_str(&escape(&text[last..]));
    out.replace('\n', "<br>")
}

// ------------------------------------------------------------------ Telegram entities

/// One formatting entity of a Telegram message, offsets in UTF-16 code units (as TDLib).
#[derive(Clone, Debug)]
pub struct Entity {
    pub offset: usize,
    pub length: usize,
    /// "bold", "italic", "underline", "strike", "code", "pre", "spoiler", "url", "text_url",
    /// "mention", "mention_name", "hashtag", "email", "quote"
    pub kind: String,
    pub url: Option<String>,
}

fn open_tag(e: &Entity, text: &str) -> (String, String) {
    let t = |a: &str, b: &str| (a.to_string(), b.to_string());
    match e.kind.as_str() {
        "bold" => t("<b>", "</b>"),
        "italic" => t("<i>", "</i>"),
        "underline" => t("<u>", "</u>"),
        "strike" => t("<s>", "</s>"),
        "code" => t("<code>", "</code>"),
        "pre" => t("<pre>", "</pre>"),
        "spoiler" => t(r#"<span class="spoiler">"#, "</span>"),
        "quote" => t("<blockquote>", "</blockquote>"),
        "mention" | "mention_name" | "hashtag" => t(r#"<span class="mention">"#, "</span>"),
        "url" => match safe_url(text) {
            Some(u) => (format!(r#"<a href="{u}">"#), "</a>".into()),
            None => t("", ""),
        },
        "text_url" => match e.url.as_deref().and_then(safe_url) {
            Some(u) => (format!(r#"<a href="{u}">"#), "</a>".into()),
            None => t("", ""),
        },
        "email" => (format!(r#"<a href="mailto:{}">"#, escape(text)), "</a>".into()),
        _ => t("", ""),
    }
}

/// Telegram text with its entities -> HTML. Entities may nest; offsets count UTF-16 units.
pub fn tg_html(text: &str, entities: &[Entity]) -> String {
    // UTF-16 offset -> byte offset
    let mut u16_to_byte = Vec::with_capacity(text.len() + 1);
    for (b, c) in text.char_indices() {
        for _ in 0..c.len_utf16() {
            u16_to_byte.push(b);
        }
    }
    u16_to_byte.push(text.len());
    let byte = |u: usize| *u16_to_byte.get(u).unwrap_or(&text.len());

    // events: (byte position, is_close, order, tag)
    let mut events: Vec<(usize, bool, usize, String)> = Vec::new();
    let mut ents: Vec<&Entity> = entities.iter().filter(|e| e.length > 0).collect();
    ents.sort_by_key(|e| (e.offset, std::cmp::Reverse(e.length)));
    for (i, e) in ents.iter().enumerate() {
        let (s, end) = (byte(e.offset), byte(e.offset + e.length));
        if s >= end {
            continue;
        }
        let (o, c) = open_tag(e, &text[s..end]);
        if o.is_empty() {
            continue;
        }
        events.push((s, false, i, o));
        events.push((end, true, usize::MAX - i, c));
    }
    // at the same position: closes before opens; inner closes (later opens) first
    events.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
    let mut out = String::new();
    let mut last = 0;
    let has_link = ents.iter().any(|e| matches!(e.kind.as_str(), "url" | "text_url"));
    for (pos, _close, _o, tag) in events {
        let piece = &text[last..pos];
        out.push_str(&if has_link { escape(piece).replace('\n', "<br>") } else { linkify(piece) });
        out.push_str(&tag);
        last = pos;
    }
    let rest = &text[last..];
    out.push_str(&if has_link { escape(rest).replace('\n', "<br>") } else { linkify(rest) });
    out
}

// ------------------------------------------------------------------ Discord markdown

/// Names for Discord's mentions: users, channels and roles by id.
#[derive(Default, Clone)]
pub struct Names {
    pub users: HashMap<String, String>,
    pub channels: HashMap<String, String>,
    pub roles: HashMap<String, String>,
}

fn dc_token() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(concat!(
            r"<@!?(\d+)>|<#(\d+)>|<@&(\d+)>|<a?:(\w+):(\d+)>|<t:(-?\d+)(?::([tTdDfFR]))?>|",
            r"\[([^\]\n]+)\]\(<?(https?://[^\s)>]+)>?\)"
        ))
        .unwrap()
    })
}

fn styles() -> &'static Vec<(FRegex, &'static str)> {
    static R: OnceLock<Vec<(FRegex, &'static str)>> = OnceLock::new();
    R.get_or_init(|| {
        vec![
            (FRegex::new(r"(?s)\*\*(.+?)\*\*").unwrap(), "<b>$1</b>"),
            (FRegex::new(r"(?s)__(.+?)__").unwrap(), "<u>$1</u>"),
            (FRegex::new(r"(?s)(?<![\w*])\*(?!\s)(.+?)(?<!\s)\*(?![\w*])").unwrap(), "<i>$1</i>"),
            (FRegex::new(r"(?s)(?<![\w_])_(?!\s)(.+?)(?<!\s)_(?![\w_])").unwrap(), "<i>$1</i>"),
            (FRegex::new(r"(?s)~~(.+?)~~").unwrap(), "<s>$1</s>"),
            (FRegex::new(r"(?s)\|\|(.+?)\|\|").unwrap(), r#"<span class="spoiler">$1</span>"#),
        ]
    })
}

/// <t:…> as Discord shows it, in local time.
pub fn stamp(seconds: i64, style: &str) -> String {
    use chrono::{Local, TimeZone};
    let Some(d) = Local.timestamp_opt(seconds, 0).single() else { return seconds.to_string() };
    if style == "R" {
        let diff = seconds - Local::now().timestamp();
        let mins = diff.abs() / 60;
        let n = if mins < 60 {
            format!("{} min", mins.max(1))
        } else if mins < 48 * 60 {
            format!("{} h", mins / 60)
        } else {
            format!("{} d", mins / 1440)
        };
        return if diff > 0 { format!("+{n}") } else { format!("−{n}") };
    }
    let fmt = match style {
        "t" => "%H:%M",
        "T" => "%H:%M:%S",
        "d" | "D" => "%d/%m/%Y",
        _ => "%d/%m/%Y %H:%M",
    };
    d.format(fmt).to_string()
}

fn lookup<'a>(m: &'a HashMap<String, String>, id: &str, fallback: &'a str) -> &'a str {
    m.get(id).map(String::as_str).unwrap_or(fallback)
}

/// Discord text without markup but with names instead of ids (snippets, searching).
pub fn dc_plain(text: &str, n: &Names) -> String {
    dc_token()
        .replace_all(text, |c: &regex::Captures| {
            if let Some(u) = c.get(1) {
                format!("@{}", lookup(&n.users, u.as_str(), "?"))
            } else if let Some(ch) = c.get(2) {
                format!("#{}", lookup(&n.channels, ch.as_str(), "channel"))
            } else if let Some(r) = c.get(3) {
                format!("@{}", lookup(&n.roles, r.as_str(), "role"))
            } else if let Some(e) = c.get(4) {
                format!(":{}:", e.as_str())
            } else if let Some(t) = c.get(6) {
                stamp(t.as_str().parse().unwrap_or(0), c.get(7).map(|m| m.as_str()).unwrap_or("f"))
            } else {
                format!("{} ({})", &c[8], &c[9])
            }
        })
        .into_owned()
}

/// One piece outside code: mentions and links become placeholders first, so the styles can
/// span them but never break up a link.
fn dc_inline(text: &str, n: &Names) -> String {
    let mut held: Vec<String> = Vec::new();
    let mut hold = |s: String| {
        held.push(s);
        format!("\u{e000}{}\u{e001}", held.len() - 1)
    };
    let clean = text.replace(['\u{e000}', '\u{e001}'], "");
    let s = dc_token()
        .replace_all(&clean, |c: &regex::Captures| {
            if let Some(u) = c.get(1) {
                hold(format!(r#"<span class="mention">@{}</span>"#, escape(lookup(&n.users, u.as_str(), "?"))))
            } else if let Some(ch) = c.get(2) {
                hold(format!(r#"<span class="mention">#{}</span>"#, escape(lookup(&n.channels, ch.as_str(), "channel"))))
            } else if let Some(r) = c.get(3) {
                hold(format!(r#"<span class="mention">@{}</span>"#, escape(lookup(&n.roles, r.as_str(), "role"))))
            } else if let Some(e) = c.get(4) {
                hold(format!(":{}:", escape(e.as_str())))
            } else if let Some(t) = c.get(6) {
                hold(escape(&stamp(t.as_str().parse().unwrap_or(0), c.get(7).map(|m| m.as_str()).unwrap_or("f"))))
            } else {
                let u = escape(&c[9]);
                hold(format!(r#"<a href="{u}">{}</a>"#, escape(&c[8])))
            }
        })
        .into_owned();
    let s = url_re()
        .replace_all(&s, |c: &regex::Captures| {
            let u = escape(&c[0]);
            hold(format!(r#"<a href="{u}">{u}</a>"#))
        })
        .into_owned();
    let mut s = escape(&s);
    for (rx, rep) in styles() {
        s = rx.replace_all(&s, *rep).into_owned();
    }
    let back = Regex::new("\u{e000}(\\d+)\u{e001}").unwrap();
    back.replace_all(&s, |c: &regex::Captures| held[c[1].parse::<usize>().unwrap_or(0)].clone()).into_owned()
}

/// Discord markdown -> HTML for the message window.
pub fn dc_html(text: &str, n: &Names) -> String {
    static CODE: OnceLock<Regex> = OnceLock::new();
    let code = CODE.get_or_init(|| Regex::new(r"(?s)```(?:[\w+-]*\n)?.*?```|`[^`\n]+`").unwrap());
    let fence = Regex::new(r"^```(?:[\w+-]*\n)?").unwrap();
    let quote = Regex::new(r"^>>?>? ").unwrap();
    let head = Regex::new(r"^(#{1,3}) (.+)$").unwrap();
    let mut out = String::new();
    let mut last = 0;
    let mut pieces: Vec<(bool, &str)> = Vec::new();
    for m in code.find_iter(text) {
        pieces.push((false, &text[last..m.start()]));
        pieces.push((true, m.as_str()));
        last = m.end();
    }
    pieces.push((false, &text[last..]));
    for (is_code, part) in pieces {
        if is_code {
            if part.starts_with("```") {
                let body = fence.replace(part, "");
                let body = body.strip_suffix("```").unwrap_or(&body).trim_matches('\n');
                out.push_str(&format!("<pre>{}</pre>", escape(body)));
            } else {
                out.push_str(&format!("<code>{}</code>", escape(&part[1..part.len() - 1])));
            }
            continue;
        }
        let lines: Vec<String> = part
            .split('\n')
            .map(|line| {
                let (is_quote, line) = match quote.find(line) {
                    Some(q) => (true, &line[q.end()..]),
                    None => (false, line),
                };
                let mut body = match head.captures(line) {
                    Some(h) => format!("<b>{}</b>", dc_inline(&h[2], n)),
                    None => dc_inline(line, n),
                };
                if is_quote {
                    body = format!("<blockquote>{body}</blockquote>");
                }
                body
            })
            .collect();
        out.push_str(&lines.join("<br>"));
    }
    out
}


/// What you type → text and formatting for Telegram: **bold**, __italic__, `code`,
/// ```block```, ~~strike~~, ||spoiler|| and [text](https://link). Offsets are in UTF-16
/// units, as Telegram counts them.
pub fn md_entities(input: &str) -> (String, Vec<Entity>) {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut u16pos = 0usize;
    let mut ents = Vec::new();
    let mut i = 0;
    let push = |out: &mut String, u16pos: &mut usize, c: char| {
        out.push(c);
        *u16pos += c.len_utf16();
    };
    let starts = |i: usize, pat: &str| -> bool {
        let p: Vec<char> = pat.chars().collect();
        i + p.len() <= chars.len() && chars[i..i + p.len()] == p[..]
    };
    let find = |from: usize, pat: &str| -> Option<usize> {
        let p: Vec<char> = pat.chars().collect();
        (from..chars.len().saturating_sub(p.len() - 1)).find(|&j| chars[j..j + p.len()] == p[..])
    };
    while i < chars.len() {
        let mut matched = false;
        for (pat, kind) in [("```", "pre"), ("**", "bold"), ("__", "italic"), ("~~", "strike"), ("||", "spoiler"), ("`", "code")] {
            if starts(i, pat) {
                let n = pat.chars().count();
                if let Some(end) = find(i + n, pat).filter(|&e| e > i + n) {
                    let inner: String = chars[i + n..end].iter().collect();
                    let inner = if kind == "pre" { inner.trim_matches('\n').to_string() } else { inner };
                    let start = u16pos;
                    let (txt, sub) = if kind == "code" || kind == "pre" { (inner.clone(), vec![]) } else { md_entities(&inner) };
                    for e in sub {
                        ents.push(Entity { offset: e.offset + start, ..e });
                    }
                    for c in txt.chars() {
                        push(&mut out, &mut u16pos, c);
                    }
                    ents.push(Entity { offset: start, length: u16pos - start, kind: kind.into(), url: None });
                    i = end + n;
                    matched = true;
                    break;
                }
            }
        }
        if matched {
            continue;
        }
        if chars[i] == '[' {
            if let Some(close) = find(i + 1, "](") {
                if let Some(end) = find(close + 2, ")") {
                    let label: String = chars[i + 1..close].iter().collect();
                    let url: String = chars[close + 2..end].iter().collect();
                    if !label.is_empty() && safe_url(&url).is_some() && !label.contains('\n') {
                        let start = u16pos;
                        for c in label.chars() {
                            push(&mut out, &mut u16pos, c);
                        }
                        ents.push(Entity { offset: start, length: u16pos - start, kind: "text_url".into(), url: Some(url) });
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        push(&mut out, &mut u16pos, chars[i]);
        i += 1;
    }
    ents.retain(|e| e.length > 0);
    ents.sort_by_key(|e| e.offset);
    (out, ents)
}

// ------------------------------------------------------------------ plugins: formatting

/// The kinds of formatting a plugin may give (see docs/plugins/README.md); others are dropped.
const PLUGIN_KINDS: &[&str] = &["bold", "italic", "underline", "strike", "code", "pre", "spoiler", "quote", "text_url", "mention"];

/// Formatting as a plugin sends it: [{"type": "bold", "offset": 0, "length": 4}, …], offsets
/// in UTF-16 units; "text_url" has "url".
pub fn entities_from_json(v: &serde_json::Value) -> Vec<Entity> {
    let n = |e: &serde_json::Value, k: &str| e.get(k).and_then(serde_json::Value::as_u64).map(|x| x as usize);
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let kind = e.get("type").and_then(serde_json::Value::as_str).filter(|k| PLUGIN_KINDS.contains(k))?;
                    Some(Entity {
                        offset: n(e, "offset")?,
                        length: n(e, "length")?,
                        kind: kind.to_string(),
                        url: e.get("url").and_then(serde_json::Value::as_str).map(String::from),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn entities_to_json(ents: &[Entity]) -> serde_json::Value {
    serde_json::Value::Array(
        ents.iter()
            .map(|e| {
                let mut v = serde_json::json!({"type": e.kind, "offset": e.offset, "length": e.length});
                if let Some(u) = &e.url {
                    v["url"] = serde_json::json!(u);
                }
                v
            })
            .collect(),
    )
}

/// Entities after cutting `by` UTF-16 units off the front of the text (or adding them).
pub fn shift(ents: Vec<Entity>, by: isize) -> Vec<Entity> {
    ents.into_iter()
        .filter_map(|e| {
            let start = e.offset as isize + by;
            let end = (e.offset + e.length) as isize + by;
            (end > 0).then(|| Entity { offset: start.max(0) as usize, length: (end - start.max(0)) as usize, ..e })
        })
        .collect()
}

pub fn u16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Building plain text with entities: the text so far and the open ranges.
#[derive(Default)]
struct Builder {
    out: String,
    pos: usize,
    open: Vec<(String, usize, Option<String>)>,
    ents: Vec<Entity>,
}

impl Builder {
    fn push(&mut self, s: &str) {
        self.out.push_str(s);
        self.pos += u16_len(s);
    }
    fn open(&mut self, kind: &str, url: Option<String>) {
        self.open.push((kind.to_string(), self.pos, url));
    }
    /// Closes the last open range of this kind.
    fn close(&mut self, kind: &str) {
        if let Some(i) = self.open.iter().rposition(|(k, _, _)| k == kind) {
            let (kind, start, url) = self.open.remove(i);
            if self.pos > start {
                self.ents.push(Entity { offset: start, length: self.pos - start, kind, url });
            }
        }
    }
    fn close_all(&mut self) {
        while let Some((k, _, _)) = self.open.last().cloned() {
            self.close(&k);
        }
    }
    fn newline(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.push("\n");
        }
    }
    fn finish(mut self) -> (String, Vec<Entity>) {
        self.close_all();
        // no line breaks at the end, and no formatting hanging past the text
        let trimmed = self.out.trim_end_matches('\n').to_string();
        let len = u16_len(&trimmed);
        let mut ents: Vec<Entity> = self
            .ents
            .into_iter()
            .filter(|e| e.offset < len)
            .map(|e| Entity { length: e.length.min(len - e.offset), ..e })
            .collect();
        ents.sort_by_key(|e| e.offset);
        (trimmed, ents)
    }
}

/// "&amp;", "&#39;", "&#x1F600;" … -> the characters.
fn unescape(s: &str) -> String {
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| Regex::new(r"&(#[0-9]+|#[xX][0-9a-fA-F]+|[a-zA-Z]+);").unwrap());
    re.replace_all(s, |c: &regex::Captures| {
        let n = &c[1];
        let ch = if let Some(h) = n.strip_prefix("#x").or_else(|| n.strip_prefix("#X")) {
            u32::from_str_radix(h, 16).ok().and_then(char::from_u32)
        } else if let Some(d) = n.strip_prefix('#') {
            d.parse().ok().and_then(char::from_u32)
        } else {
            match n {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                _ => None,
            }
        };
        ch.map(String::from).unwrap_or_else(|| c[0].to_string())
    })
    .into_owned()
}

/// Matrix's HTML (formatted_body) -> plain text with entities. Only the formatting is taken
/// over; the HTML itself never reaches the window.
pub fn html_entities(html: &str) -> (String, Vec<Entity>) {
    static TAG: OnceLock<Regex> = OnceLock::new();
    static HREF: OnceLock<Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| Regex::new(r"(?s)<(/?)([a-zA-Z][a-zA-Z0-9-]*)([^>]*)>").unwrap());
    let href = HREF.get_or_init(|| Regex::new(r#"(?i)href\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
    let mut b = Builder::default();
    // inside these, nothing is shown (Matrix's quoted reply, scripts)
    let mut hidden: Vec<String> = Vec::new();
    let mut pre = 0;
    // numbered lists: the next number per open list (None: bullets)
    let mut lists: Vec<Option<usize>> = Vec::new();
    let mut last = 0;
    for c in tag.captures_iter(html) {
        let m = c.get(0).unwrap();
        if hidden.is_empty() {
            let text = unescape(&html[last..m.start()]);
            // outside <pre>, line breaks in the source are only white space
            let text = if pre > 0 { text } else { text.replace(['\n', '\r'], " ") };
            b.push(&text);
        }
        last = m.end();
        let closing = !c[1].is_empty();
        let name = c[2].to_lowercase();
        let attrs = &c[3];
        if ["mx-reply", "script", "style"].contains(&name.as_str()) {
            if closing {
                hidden.pop();
            } else {
                hidden.push(name);
            }
            continue;
        }
        if !hidden.is_empty() {
            continue;
        }
        let kind = match name.as_str() {
            "b" | "strong" => Some("bold"),
            "i" | "em" => Some("italic"),
            "u" | "ins" => Some("underline"),
            "s" | "del" | "strike" => Some("strike"),
            "code" if pre == 0 => Some("code"),
            "pre" => Some("pre"),
            "blockquote" => Some("quote"),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Some("bold"),
            "span" if attrs.contains("data-mx-spoiler") || closing => Some("spoiler"),
            "a" => Some("a"),
            _ => None,
        };
        match (name.as_str(), closing) {
            ("br", _) => b.push("\n"),
            ("p" | "div" | "pre" | "blockquote" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => b.newline(),
            ("li", false) => {
                b.newline();
                let marker = match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "• ".to_string(),
                };
                b.push(&marker);
            }
            _ => {}
        }
        match (name.as_str(), closing) {
            ("ol", false) => lists.push(Some(1)),
            ("ul", false) => lists.push(None),
            ("ol" | "ul", true) => {
                lists.pop();
            }
            ("pre", false) => pre += 1,
            ("pre", true) => pre -= 1,
            _ => {}
        }
        match (kind, closing) {
            (Some("a"), false) => {
                let url = href.captures(attrs).and_then(|h| h.get(1).or(h.get(2))).map(|u| unescape(u.as_str()));
                // a link to a Matrix user is a mention
                match url {
                    Some(u) if u.starts_with("https://matrix.to/#/@") => b.open("mention", None),
                    Some(u) => b.open("text_url", Some(u)),
                    None => b.open("a", None),
                }
            }
            (Some("a"), true) => {
                for k in ["text_url", "mention", "a"] {
                    if b.open.last().is_some_and(|(o, _, _)| o == k) {
                        b.close(k);
                        break;
                    }
                }
            }
            (Some(k), false) => b.open(k, None),
            (Some(k), true) => b.close(k),
            (None, _) => {}
        }
        if closing && matches!(name.as_str(), "p" | "div" | "pre" | "blockquote" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            b.newline();
        }
    }
    if hidden.is_empty() {
        b.push(&unescape(&html[last..]).replace(['\n', '\r'], " "));
    }
    let (text, ents) = b.finish();
    (text, ents.into_iter().filter(|e| e.kind != "a").collect())
}

/// IRC's mIRC codes (bold, italics, underline, strike, monospace) -> plain text with
/// entities. Colours and reverse are left out; the text stays.
pub fn irc_entities(s: &str) -> (String, Vec<Entity>) {
    let mut b = Builder::default();
    let mut it = s.chars().peekable();
    let mut buf = [0u8; 4];
    let toggle = |b: &mut Builder, kind: &str| {
        if b.open.iter().any(|(k, _, _)| k == kind) {
            b.close(kind);
        } else {
            b.open(kind, None);
        }
    };
    while let Some(c) = it.next() {
        match c {
            '\x02' => toggle(&mut b, "bold"),
            '\x1d' => toggle(&mut b, "italic"),
            '\x1f' => toggle(&mut b, "underline"),
            '\x1e' => toggle(&mut b, "strike"),
            '\x11' => toggle(&mut b, "code"),
            '\x0f' => b.close_all(),
            '\x16' => {}
            '\x03' => {
                for _ in 0..2 {
                    if it.peek().is_some_and(|d| d.is_ascii_digit()) {
                        it.next();
                    }
                }
                if it.peek() == Some(&',') {
                    let mut look = it.clone();
                    look.next();
                    if look.peek().is_some_and(|d| d.is_ascii_digit()) {
                        it.next();
                        for _ in 0..2 {
                            if it.peek().is_some_and(|d| d.is_ascii_digit()) {
                                it.next();
                            }
                        }
                    }
                }
            }
            _ => b.push(c.encode_utf8(&mut buf)),
        }
    }
    b.close_all();
    let mut ents = b.ents;
    ents.sort_by_key(|e| e.offset);
    (b.out, ents)
}

/// Plain text with entities -> IRC's mIRC codes, for sending. A link with its own label
/// becomes "label (url)"; a spoiler stays plain text.
pub fn irc_codes(text: &str, ents: &[Entity]) -> String {
    let code = |k: &str| match k {
        "bold" => Some("\x02"),
        "italic" => Some("\x1d"),
        "underline" => Some("\x1f"),
        "strike" => Some("\x1e"),
        "code" | "pre" => Some("\x11"),
        _ => None,
    };
    let mut u16_to_byte = Vec::with_capacity(text.len() + 1);
    for (b, c) in text.char_indices() {
        for _ in 0..c.len_utf16() {
            u16_to_byte.push(b);
        }
    }
    u16_to_byte.push(text.len());
    let byte = |u: usize| *u16_to_byte.get(u).unwrap_or(&text.len());
    // (byte position, closing, what to insert)
    let mut inserts: Vec<(usize, bool, String)> = Vec::new();
    for e in ents {
        let (s, end) = (byte(e.offset), byte(e.offset + e.length));
        if let Some(c) = code(&e.kind) {
            inserts.push((s, false, c.into()));
            inserts.push((end, true, c.into()));
        } else if e.kind == "text_url" {
            if let Some(u) = e.url.as_deref().filter(|u| *u != &text[s..end]) {
                inserts.push((end, true, format!(" ({u})")));
            }
        }
    }
    inserts.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut out = String::new();
    let mut last = 0;
    for (pos, _, s) in inserts {
        out.push_str(&text[last..pos]);
        out.push_str(&s);
        last = pos;
    }
    out.push_str(&text[last..]);
    out
}

/// Plain text with entities -> HTML for Matrix's formatted_body (None: no formatting).
pub fn matrix_html(text: &str, ents: &[Entity]) -> Option<String> {
    if ents.is_empty() {
        return None;
    }
    Some(tg_html(text, ents).replace(r#"<span class="spoiler">"#, "<span data-mx-spoiler>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(e: &[Entity]) -> Vec<(&str, usize, usize)> {
        e.iter().map(|x| (x.kind.as_str(), x.offset, x.length)).collect()
    }

    #[test]
    fn matrix_html_in() {
        let (t, e) = html_entities("<b>bold</b> and <em>it</em> &amp; <code>&lt;x&gt;</code>");
        assert_eq!(t, "bold and it & <x>");
        assert_eq!(kinds(&e), vec![("bold", 0, 4), ("italic", 9, 2), ("code", 14, 3)]);
        // the quoted reply goes, a script never shows, links keep their address
        let (t, e) = html_entities(r#"<mx-reply><blockquote>old</blockquote></mx-reply>new <a href="https://x.org">site</a><script>x</script>"#);
        assert_eq!(t, "new site");
        assert_eq!((e[0].kind.as_str(), e[0].url.as_deref()), ("text_url", Some("https://x.org")));
        let (t, e) = html_entities(r#"hi <a href="https://matrix.to/#/@ann:x.org">Ann</a>"#);
        assert_eq!((t.as_str(), kinds(&e)), ("hi Ann", vec![("mention", 3, 3)]));
        let (t, _) = html_entities("<p>one</p><p>two<br>three</p><ul><li>a</li><li>b</li></ul><ol><li>c</li></ol>");
        assert_eq!(t, "one\ntwo\nthree\n• a\n• b\n1. c");
        let (t, e) = html_entities("<span data-mx-spoiler>secret</span> <span>x</span>");
        assert_eq!((t.as_str(), kinds(&e)), ("secret x", vec![("spoiler", 0, 6)]));
        // whatever comes in, the HTML made from it is ours
        let (t, e) = html_entities(r#"<img src=x onerror=alert(1)><a href="javascript:alert(1)">x</a>"#);
        assert_eq!(tg_html(&t, &e), "x");
    }

    #[test]
    fn irc_codes_both_ways() {
        let (t, e) = irc_entities("\x02bold\x02 \x0304,12red\x03 \x1dit\x0f plain");
        assert_eq!(t, "bold red it plain");
        assert_eq!(kinds(&e), vec![("bold", 0, 4), ("italic", 9, 2)]);
        // unclosed: up to the end
        assert_eq!(kinds(&irc_entities("a \x02b").1), vec![("bold", 2, 1)]);
        let (t, e) = md_entities("**hi** [site](https://x.org) `x`");
        assert_eq!(irc_codes(&t, &e), "\x02hi\x02 site (https://x.org) \x11x\x11");
        assert_eq!(irc_entities(&irc_codes(&t, &e)).1.len(), 2);
    }

    #[test]
    fn plugin_entities() {
        let v = serde_json::json!([{"type": "bold", "offset": 0, "length": 2}, {"type": "evil", "offset": 0, "length": 1}, {"type": "text_url", "offset": 3, "length": 1, "url": "https://x.org"}]);
        let e = entities_from_json(&v);
        assert_eq!(kinds(&e), vec![("bold", 0, 2), ("text_url", 3, 1)]);
        assert_eq!(entities_from_json(&entities_to_json(&e)).len(), 2);
        assert_eq!(kinds(&shift(e, -1)), vec![("bold", 0, 1), ("text_url", 2, 1)]);
    }

    fn names() -> Names {
        let mut n = Names::default();
        n.users.insert("1".into(), "Jan".into());
        n.channels.insert("2".into(), "general".into());
        n
    }

    #[test]
    fn discord_markdown() {
        assert_eq!(
            dc_html("**hi <@1>** and _it_ ~~no~~", &names()),
            r#"<b>hi <span class="mention">@Jan</span></b> and <i>it</i> <s>no</s>"#
        );
        assert_eq!(dc_html("a `<b>` b", &names()), "a <code>&lt;b&gt;</code> b");
        assert_eq!(dc_html("```rs\nfn x() {}\n```", &names()), "<pre>fn x() {}</pre>");
        assert_eq!(dc_html("> quoted", &names()), "<blockquote>quoted</blockquote>");
        assert_eq!(dc_html("x <script>", &names()), "x &lt;script&gt;");
        assert_eq!(
            dc_html("see https://example.com/a_b_c ok", &names()),
            r#"see <a href="https://example.com/a_b_c">https://example.com/a_b_c</a> ok"#
        );
        assert_eq!(dc_html("[site](https://x.org)", &names()), r#"<a href="https://x.org">site</a>"#);
        assert_eq!(dc_html("snake_case_word", &names()), "snake_case_word");
    }

    #[test]
    fn discord_plain() {
        assert_eq!(dc_plain("hey <@1> in <#2>", &names()), "hey @Jan in #general");
        assert_eq!(dc_plain("<:pog:123>", &names()), ":pog:");
    }

    #[test]
    fn telegram_entities() {
        let e = |offset, length, kind: &str| Entity { offset, length, kind: kind.into(), url: None };
        assert_eq!(tg_html("hello world", &[e(0, 5, "bold")]), "<b>hello</b> world");
        assert_eq!(tg_html("a <b> c", &[]), "a &lt;b&gt; c");
        // emoji count two UTF-16 units
        assert_eq!(tg_html("😀 bold", &[e(3, 4, "bold")]), "😀 <b>bold</b>");
        assert_eq!(tg_html("ab", &[e(0, 2, "bold"), e(0, 1, "italic")]), "<b><i>a</i>b</b>");
        let t = Entity { offset: 0, length: 4, kind: "text_url".into(), url: Some("javascript:alert(1)".into()) };
        assert_eq!(tg_html("link", &[t]), "link");
        let t = Entity { offset: 0, length: 4, kind: "text_url".into(), url: Some("https://x.org".into()) };
        assert_eq!(tg_html("link", &[t]), r#"<a href="https://x.org">link</a>"#);
        assert_eq!(tg_html("go to https://x.org now", &[]), r#"go to <a href="https://x.org">https://x.org</a> now"#);
        assert_eq!(tg_html("a\nb", &[]), "a<br>b");
    }

    #[test]
    fn markdown_in() {
        let (t, e) = md_entities("a **b** __c__ `d*` [x](https://x.org) é**ü**");
        assert_eq!(t, "a b c d* x éü");
        let k: Vec<(&str, usize, usize)> = e.iter().map(|x| (x.kind.as_str(), x.offset, x.length)).collect();
        assert_eq!(k, vec![("bold", 2, 1), ("italic", 4, 1), ("code", 6, 2), ("text_url", 9, 1), ("bold", 12, 1)]);
        assert_eq!(md_entities("2 ** 3 and a_b").0, "2 ** 3 and a_b");
        let (t, e) = md_entities("😀**x**");
        assert_eq!((t.as_str(), e[0].offset), ("😀x", 2));
    }
}
