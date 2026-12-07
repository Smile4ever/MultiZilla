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

#[cfg(test)]
mod tests {
    use super::*;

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
