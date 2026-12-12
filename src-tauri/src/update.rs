//! Is there a newer MultiZilla? The newest release on GitHub (drafts and pre-releases don't
//! count: the API's "latest" leaves them out), compared with this build's version. Only
//! looks: downloading and installing stay with the user, from the release page.

use serde_json::{json, Value};

const LATEST: &str = "https://api.github.com/repos/Smile4ever/MultiZilla/releases/latest";

/// "0.6.0", "v0.7.1" → [0, 6, 0]; anything after a "-" or "+" (0.7.0-beta) is left out.
fn parts(v: &str) -> Vec<u64> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let v = v.split(['-', '+']).next().unwrap_or("");
    v.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// Whether `latest` is a higher version than `current`.
pub fn newer(latest: &str, current: &str) -> bool {
    let (mut a, mut b) = (parts(latest), parts(current));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

/// {"current", "latest", "newer", "url", "name"}; "latest" is null when GitHub has no
/// release yet.
pub async fn check() -> Result<Value, String> {
    let current = env!("CARGO_PKG_VERSION");
    let r = crate::media::http()
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|e| format!("GitHub: {e}"))?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(json!({"current": current, "latest": null, "newer": false, "url": null, "name": null}));
    }
    if !r.status().is_success() {
        return Err(format!("GitHub: HTTP {}", r.status()));
    }
    let v: Value = r.json().await.map_err(|e| format!("GitHub: {e}"))?;
    let tag = v["tag_name"].as_str().unwrap_or("").trim().trim_start_matches(['v', 'V']).to_string();
    if tag.is_empty() {
        return Err("GitHub: the newest release has no version".into());
    }
    log::info!("update check: this is {current}, newest release {tag}");
    Ok(json!({
        "current": current,
        "latest": tag,
        "newer": newer(&tag, current),
        "url": v["html_url"].as_str().filter(|u| u.starts_with("https://github.com/")),
        "name": v["name"].as_str(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("0.7.0", "0.6.0"));
        assert!(newer("0.10.0", "0.9.3"));
        assert!(newer("v1.0", "0.99.99"));
        assert!(newer("0.6.1", "0.6"));
        assert!(!newer("0.6.0", "0.6.0"));
        assert!(!newer("0.6.0", "0.7.0"));
        assert!(!newer("0.7.0-beta", "0.7.0"));
    }
}
