//! Media helpers: voice recordings (WebM → Ogg/Opus, waveforms), the local video
//! stream (a video plays while TDLib is still downloading it), geocoding with
//! OpenStreetMap, and small file jobs for the interface (save as, temporary files).

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// ------------------------------------------------------------------ files

pub fn temp_dir() -> PathBuf {
    let d = crate::config::temp_base().join("MultiZilla");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Bytes from the interface (a recording, a pasted image) as a temporary file.
pub fn save_temp(bytes: &[u8], name: &str) -> Result<PathBuf, String> {
    let clean: String = name.chars().filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_')).collect();
    let p = temp_dir().join(format!("{}-{}", chrono::Utc::now().timestamp_millis(), if clean.is_empty() { "file".into() } else { clean }));
    std::fs::write(&p, bytes).map_err(|e| e.to_string())?;
    Ok(p)
}

/// Files whose opening may run something: the interface asks first.
pub fn risky(path: &str) -> bool {
    const EXT: [&str; 32] = [
        "exe", "bat", "cmd", "com", "msi", "msix", "appx", "scr", "pif", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf",
        "wsh", "hta", "cpl", "jar", "lnk", "reg", "sh", "command", "app", "pkg", "dmg", "run", "bin", "py", "pyw", "desktop",
    ];
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| EXT.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("MultiZilla/", env!("CARGO_PKG_VERSION"), " (https://github.com/Smile4ever/MultiZilla)"))
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .expect("http client")
    })
}

/// A Discord attachment (or other https file) saved where you chose.
pub async fn fetch_to(url: &str, dst: &Path) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("only https".into());
    }
    let r = http().get(url).send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("HTTP {}", r.status()));
    }
    let bytes = r.bytes().await.map_err(|e| e.to_string())?;
    tokio::fs::write(dst, &bytes).await.map_err(|e| e.to_string())
}

/// An address on the map: OpenStreetMap's Nominatim, at most one question per second
/// (their rule). Returns (lat, lon) or None.
pub async fn geocode(address: &str) -> Result<Option<(f64, f64)>, String> {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    loop {
        let wait = {
            let mut last = LAST.lock().unwrap();
            let now = std::time::Instant::now();
            match *last {
                Some(t) if now.duration_since(t) < std::time::Duration::from_millis(1100) => {
                    Some(std::time::Duration::from_millis(1100) - now.duration_since(t))
                }
                _ => {
                    *last = Some(now);
                    None
                }
            }
        };
        match wait {
            Some(d) => tokio::time::sleep(d).await,
            None => break,
        }
    }
    let r = http()
        .get("https://nominatim.openstreetmap.org/search")
        .query(&[("q", address), ("format", "json"), ("limit", "1")])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = r.json().await.map_err(|e| e.to_string())?;
    let first = v.as_array().and_then(|a| a.first());
    Ok(first.and_then(|f| {
        let lat = f.get("lat")?.as_str()?.parse().ok()?;
        let lon = f.get("lon")?.as_str()?.parse().ok()?;
        Some((lat, lon))
    }))
}

// ------------------------------------------------------------------ video stream

/// Asks the backend for a byte range of a file: returns its local path once those bytes
/// are there, and the total size.
pub type Ensure = Arc<
    dyn Fn(String, u64, u64) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<(String, u64)>> + Send>>
        + Send
        + Sync,
>;

pub struct Stream {
    pub port: u16,
    /// file (as the interface names it: "123" or "tg-2:123") -> its type
    pub mimes: Mutex<HashMap<String, String>>,
}

/// A small HTTP server on 127.0.0.1 that serves Telegram files with Range support,
/// downloading each part just before it is needed — so a video plays while it is
/// still downloading.
pub async fn start_stream(ensure: Ensure) -> Option<Arc<Stream>> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.ok()?;
    let port = listener.local_addr().ok()?.port();
    let stream = Arc::new(Stream { port, mimes: Mutex::new(HashMap::new()) });
    let s2 = stream.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else { continue };
            let ensure = ensure.clone();
            let s3 = s2.clone();
            tauri::async_runtime::spawn(async move {
                let _ = serve(sock, ensure, s3).await;
            });
        }
    });
    Some(stream)
}

async fn serve(mut sock: tokio::net::TcpStream, ensure: Ensure, stream: Arc<Stream>) -> std::io::Result<()> {
    let mut buf = vec![0u8; 8192];
    let mut have = 0;
    loop {
        let n = sock.read(&mut buf[have..]).await?;
        if n == 0 {
            return Ok(());
        }
        have += n;
        if buf[..have].windows(4).any(|w| w == b"\r\n\r\n") || have == buf.len() {
            break;
        }
    }
    let req = String::from_utf8_lossy(&buf[..have]).to_string();
    let first = req.lines().next().unwrap_or("");
    let path = first.split_whitespace().nth(1).unwrap_or("/");
    // /f/<file>: "123", or "tg-2:123" for a file of another Telegram account
    let id: Option<String> = path
        .strip_prefix("/f/")
        .and_then(|s| s.split(['?', '/']).next())
        .map(|s| s.replace("%3A", ":").replace("%3a", ":"))
        .filter(|s| s.rsplit(':').next().is_some_and(|n| n.parse::<i32>().is_ok()));
    let Some(id) = id else {
        sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await?;
        return Ok(());
    };
    let range = req
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
        .and_then(|l| l.split_once('=').map(|x| x.1.trim().to_string()));
    let (mut start, mut end): (u64, Option<u64>) = (0, None);
    if let Some(r) = &range {
        let (a, b) = r.split_once('-').unwrap_or((r, ""));
        start = a.trim().parse().unwrap_or(0);
        end = b.trim().parse().ok();
    }
    // first part: what the player asked for, at most 1 MB at a time
    let Some((_, total)) = (ensure)(id.clone(), start, 1).await else {
        sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await?;
        return Ok(());
    };
    let last = end.unwrap_or(total.saturating_sub(1)).min(total.saturating_sub(1)).min(start + (1 << 20) - 1);
    let len = last + 1 - start.min(last + 1);
    let Some((local, _)) = (ensure)(id.clone(), start, len).await else {
        sock.write_all(b"HTTP/1.1 500 Error\r\nContent-Length: 0\r\n\r\n").await?;
        return Ok(());
    };
    let mime = stream.mimes.lock().unwrap().get(&id).cloned().unwrap_or_else(|| "video/mp4".into());
    let mut data = vec![0u8; len as usize];
    {
        let mut f = std::fs::File::open(&local)?;
        f.seek(SeekFrom::Start(start))?;
        let mut got = 0;
        while got < data.len() {
            let n = f.read(&mut data[got..])?;
            if n == 0 {
                break;
            }
            got += n;
        }
        data.truncate(got);
    }
    let head = format!(
        "HTTP/1.1 206 Partial Content\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        start,
        start + data.len() as u64 - 1,
        total,
        data.len()
    );
    sock.write_all(head.as_bytes()).await?;
    sock.write_all(&data).await?;
    sock.flush().await
}

/// Writes text (a saved conversation) where you chose.
pub fn write_text(path: &Path, text: &str) -> Result<(), String> {
    let mut f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risky_files() {
        assert!(risky("C:/x/setup.EXE"));
        assert!(risky("a.ps1"));
        assert!(!risky("photo.jpg"));
    }
}
