//! Themes: the colours of the interface, as folders with a `theme.json` (and optionally a
//! style sheet), in the `themes` folder of the settings folder or next to the program.
//! A theme starts from one of the three built-in colour schemes (`base`) and sets the CSS
//! variables it names in `colors`; see docs/themes.md. Only colours and CSS: nothing that
//! runs, and nothing that loads from elsewhere (`url(` and `@import` are refused).

use serde::Serialize;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The variables of src/app.css that a theme may set.
pub const VARIABLES: &[&str] = &[
    "bg", "fg", "nickcol", "sep", "nick-self", "info", "join", "part", "time", "quote", "hilite", "link", "error",
    "header-bg", "header-lab", "header-val", "tabbar", "tab", "tab-sel", "tab-fg", "activity", "attention", "panel",
    "strip", "list-bg", "list-fg", "list-off", "input-bg", "input-fg", "accent", "select", "selection", "p0", "p1",
    "p2", "p3", "p4", "p5", "p6", "p7", "p8",
];

/// at most this much extra CSS per theme
const MAX_CSS: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    /// the built-in scheme it starts from: "default", "dark" or "light"
    pub base: String,
    /// CSS variable (without "--") → colour
    pub colors: Map<String, Value>,
    /// extra CSS from the theme's style sheet, empty without one
    pub css: String,
    /// "user" (settings folder) or "installed" (next to the program)
    pub origin: &'static str,
    pub dir: PathBuf,
}

/// Where themes live: the settings folder first (its theme wins), then MultiZilla's own.
pub fn folders() -> Vec<PathBuf> {
    let mut out = vec![crate::config::app_dir().join("themes")];
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        out.push(exe_dir.join("themes"));
    }
    out
}

/// A colour as CSS knows it, and nothing else: #rgb, #rrggbb(aa), or rgb()/rgba()/hsl()/hsla()
/// with numbers.
fn is_colour(v: &str) -> bool {
    let v = v.trim();
    if let Some(hex) = v.strip_prefix('#') {
        return [3, 4, 6, 8].contains(&hex.len()) && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    let Some((f, rest)) = v.split_once('(') else { return false };
    ["rgb", "rgba", "hsl", "hsla"].contains(&f.to_ascii_lowercase().as_str())
        && rest.strip_suffix(')').is_some_and(|inner| inner.chars().all(|c| c.is_ascii_digit() || " ,.%/deg".contains(c)))
}

pub fn parse(text: &str, dir: &Path, origin: &'static str) -> Result<Theme, String> {
    let at = dir.display();
    let v: Value = serde_json::from_str(text).map_err(|e| format!("{at}: theme.json: {e}"))?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let folder = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let id = Some(s("id")).filter(|i| !i.is_empty()).unwrap_or(folder);
    if !crate::plugins::valid_id(&id) {
        return Err(format!("{at}: theme.json: id \"{id}\" must be lowercase letters, digits, - or _"));
    }
    let base = match s("base").as_str() {
        "" | "default" => "default",
        "dark" => "dark",
        "light" => "light",
        other => return Err(format!("{at}: theme.json: base \"{other}\" must be default, dark or light")),
    };
    let mut colors = Map::new();
    for (k, val) in v.get("colors").and_then(Value::as_object).cloned().unwrap_or_default() {
        let key = k.trim_start_matches("--").to_string();
        match val.as_str() {
            Some(c) if VARIABLES.contains(&key.as_str()) && is_colour(c) => {
                colors.insert(key, Value::String(c.trim().to_string()));
            }
            _ => return Err(format!("{at}: theme.json: colors.{k}: not a known variable with a colour (#rrggbb, rgb(…))")),
        }
    }
    let mut css = String::new();
    let sheet = s("css");
    if !sheet.is_empty() {
        let file = dir.join(&sheet);
        let inside = file.canonicalize().ok().zip(dir.canonicalize().ok()).is_some_and(|(f, d)| f.starts_with(d));
        if !inside {
            return Err(format!("{at}: css \"{sheet}\" is not in the theme's folder"));
        }
        css = std::fs::read_to_string(&file).map_err(|e| format!("{at}: {sheet}: {e}"))?;
        let lower = css.to_ascii_lowercase();
        if css.len() > MAX_CSS {
            return Err(format!("{at}: {sheet}: larger than 64 KB"));
        }
        if lower.contains("url(") || lower.contains("@import") || lower.contains("expression(") {
            return Err(format!("{at}: {sheet}: url(…) and @import are not allowed in a theme"));
        }
    }
    Ok(Theme {
        name: Some(s("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()),
        id,
        version: s("version"),
        author: s("author"),
        description: s("description"),
        base: base.into(),
        colors,
        css,
        origin,
        dir: dir.to_path_buf(),
    })
}

/// Every theme found (the first one with an id wins), and what was wrong with the others.
pub fn discover() -> (Vec<Theme>, Vec<String>) {
    let (mut found, mut bad) = (Vec::<Theme>::new(), Vec::new());
    for (i, folder) in folders().into_iter().enumerate() {
        let origin = if i == 0 { "user" } else { "installed" };
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join("theme.json").is_file()).collect();
        dirs.sort();
        for dir in dirs {
            let r = std::fs::read_to_string(dir.join("theme.json")).map_err(|e| format!("{}: {e}", dir.display())).and_then(|t| parse(&t, &dir, origin));
            match r {
                Ok(t) if found.iter().any(|f| f.id == t.id) => {}
                Ok(t) => found.push(t),
                Err(e) => bad.push(e),
            }
        }
    }
    (found, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_only() {
        assert!(is_colour("#1e1e2e"));
        assert!(is_colour("#fff"));
        assert!(is_colour("rgba(30, 30, 46, 0.5)"));
        assert!(is_colour("hsl(220deg 15% 20%)"));
        assert!(!is_colour("red; background: url(x)"));
        assert!(!is_colour("url(https://example.com/x.png)"));
        assert!(!is_colour("#12345"));
    }

    #[test]
    fn reads_a_theme() {
        let dir = Path::new("nord");
        let t = parse(r##"{"name": "Nord", "base": "dark", "colors": {"--bg": "#2e3440", "accent": "#88c0d0"}}"##, dir, "user").unwrap();
        assert_eq!(t.id, "nord");
        assert_eq!(t.base, "dark");
        assert_eq!(t.colors["bg"], "#2e3440");
        assert_eq!(t.colors["accent"], "#88c0d0");
        assert!(parse(r##"{"colors": {"bg": "url(x)"}}"##, dir, "user").is_err());
        assert!(parse(r##"{"colors": {"made-up": "#000"}}"##, dir, "user").is_err());
        assert!(parse(r##"{"base": "pink"}"##, dir, "user").is_err());
    }
}
