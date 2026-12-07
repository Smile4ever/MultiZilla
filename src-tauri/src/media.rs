//! Media helpers: voice recordings (WebM → Ogg/Opus, waveforms), the local video
//! stream (a video plays while TDLib is still downloading it), geocoding with
//! OpenStreetMap, and small file jobs for the interface (save as, temporary files).

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// ------------------------------------------------------------------ WebM → Ogg

/// Reads an EBML variable-length number; `keep_marker` for element ids.
fn vint(b: &[u8], pos: &mut usize, keep_marker: bool) -> Option<u64> {
    let first = *b.get(*pos)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || *pos + len > b.len() {
        return None;
    }
    let mut v: u64 = if keep_marker { first as u64 } else { (first as u64) & ((1u64 << (8 - len)) - 1) };
    for i in 1..len {
        v = (v << 8) | b[*pos + i] as u64;
    }
    *pos += len;
    // all ones = unknown size (live recordings)
    if !keep_marker && v == (1u64 << (7 * len)) - 1 {
        return Some(u64::MAX);
    }
    Some(v)
}

struct Opus {
    head: Option<Vec<u8>>,
    /// (timestamp in ms, packet)
    packets: Vec<(u64, Vec<u8>)>,
    cluster_time: u64,
}

const SEGMENT: u64 = 0x18538067;
const CLUSTER: u64 = 0x1F43B675;
const TRACKS: u64 = 0x1654AE6B;
const TRACK_ENTRY: u64 = 0xAE;
const CODEC_PRIVATE: u64 = 0x63A2;
const TIMECODE: u64 = 0xE7;
const SIMPLE_BLOCK: u64 = 0xA3;
const BLOCK_GROUP: u64 = 0xA0;
const BLOCK: u64 = 0xA1;

fn walk(b: &[u8], mut pos: usize, end: usize, out: &mut Opus) {
    while pos < end {
        let Some(id) = vint(b, &mut pos, true) else { return };
        let Some(size) = vint(b, &mut pos, false) else { return };
        let body_end = if size == u64::MAX { end } else { (pos + size as usize).min(end) };
        match id {
            SEGMENT | CLUSTER | TRACKS | TRACK_ENTRY | BLOCK_GROUP => {
                walk(b, pos, body_end, out);
                // an element of unknown size runs to the end of its parent
                pos = body_end;
                continue;
            }
            CODEC_PRIVATE => out.head = Some(b[pos..body_end].to_vec()),
            TIMECODE => {
                out.cluster_time = b[pos..body_end].iter().fold(0u64, |a, x| (a << 8) | *x as u64);
            }
            SIMPLE_BLOCK | BLOCK => {
                let mut p = pos;
                if vint(b, &mut p, false).is_some() && p + 3 <= body_end {
                    let rel = i16::from_be_bytes([b[p], b[p + 1]]) as i64;
                    p += 3; // timecode and flags; MediaRecorder writes no lacing
                    let t = (out.cluster_time as i64 + rel).max(0) as u64;
                    out.packets.push((t, b[p..body_end].to_vec()));
                }
            }
            _ => {}
        }
        pos = body_end;
    }
}

/// Opus samples (48 kHz) in one packet, from its TOC byte.
fn opus_samples(p: &[u8]) -> u64 {
    let Some(&toc) = p.first() else { return 0 };
    let config = toc >> 3;
    let frame = match config {
        0..=11 => [480, 960, 1920, 2880][(config % 4) as usize],
        12..=15 => [480, 960][(config % 2) as usize],
        _ => [120, 240, 480, 960][(config % 4) as usize],
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => p.get(1).map(|c| (c & 0x3F) as u64).unwrap_or(1),
    };
    frame * frames
}

/// A WebM/Opus recording (what Chromium's MediaRecorder makes) as Ogg/Opus, which is
/// what Telegram and Discord expect for voice messages. Returns the duration in seconds.
pub fn webm_to_ogg(src: &Path, dst: &Path) -> Result<f64, String> {
    let data = std::fs::read(src).map_err(|e| e.to_string())?;
    let mut o = Opus { head: None, packets: Vec::new(), cluster_time: 0 };
    walk(&data, 0, data.len(), &mut o);
    if o.packets.is_empty() {
        return Err("no audio in the recording".into());
    }
    let head = o.head.filter(|h| h.starts_with(b"OpusHead")).unwrap_or_else(|| {
        let mut h = b"OpusHead".to_vec();
        h.extend([1, 1, 0x38, 0x01, 0x80, 0xBB, 0, 0, 0, 0, 0]); // v1, mono, pre-skip 312, 48 kHz
        h
    });
    let pre_skip = u16::from_le_bytes([head[10], head[11]]) as u64;
    let mut tags = b"OpusTags".to_vec();
    let vendor = b"MultiZilla";
    tags.extend((vendor.len() as u32).to_le_bytes());
    tags.extend(vendor);
    tags.extend(0u32.to_le_bytes());

    let mut out = Vec::new();
    {
        use ogg::writing::{PacketWriteEndInfo as E, PacketWriter};
        let mut w = PacketWriter::new(&mut out);
        let serial = 0x4D5A_0001;
        w.write_packet(head, serial, E::EndPage, 0).map_err(|e| e.to_string())?;
        w.write_packet(tags, serial, E::EndPage, 0).map_err(|e| e.to_string())?;
        let mut granule = 0u64;
        let n = o.packets.len();
        for (i, (_, p)) in o.packets.into_iter().enumerate() {
            granule += opus_samples(&p);
            let end = if i + 1 == n {
                E::EndStream
            } else if i % 50 == 49 {
                E::EndPage
            } else {
                E::NormalPacket
            };
            w.write_packet(p, serial, end, granule).map_err(|e| e.to_string())?;
        }
        let secs = granule.saturating_sub(pre_skip) as f64 / 48000.0;
        drop(w);
        std::fs::write(dst, &out).map_err(|e| e.to_string())?;
        Ok(secs)
    }
}

/// Telegram's waveform: 5-bit values (0–31), packed into bytes, little end first.
pub fn pack_waveform(values: &[u8]) -> Vec<u8> {
    let bits = values.len() * 5;
    let mut out = vec![0u8; bits.div_ceil(8)];
    for (i, v) in values.iter().enumerate() {
        let v = (*v).min(31) as u16;
        let bit = i * 5;
        let (byte, shift) = (bit / 8, bit % 8);
        let word = v << shift;
        out[byte] |= (word & 0xFF) as u8;
        if byte + 1 < out.len() {
            out[byte + 1] |= (word >> 8) as u8;
        }
    }
    out
}

pub fn unpack_waveform(data: &[u8]) -> Vec<u8> {
    let n = data.len() * 8 / 5;
    (0..n)
        .map(|i| {
            let bit = i * 5;
            let (byte, shift) = (bit / 8, bit % 8);
            let lo = data[byte] as u16;
            let hi = *data.get(byte + 1).unwrap_or(&0) as u16;
            (((hi << 8 | lo) >> shift) & 31) as u8
        })
        .collect()
}

// ------------------------------------------------------------------ files

pub fn temp_dir() -> PathBuf {
    let d = std::env::temp_dir().join("MultiZilla");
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

fn http() -> &'static reqwest::Client {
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
    dyn Fn(i32, u64, u64) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<(String, u64)>> + Send>>
        + Send
        + Sync,
>;

pub struct Stream {
    pub port: u16,
    pub mimes: Mutex<HashMap<i32, String>>,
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
    // /f/<file id>
    let id: Option<i32> = path.strip_prefix("/f/").and_then(|s| s.split(['?', '/']).next()).and_then(|s| s.parse().ok());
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
    let Some((_, total)) = (ensure)(id, start, 1).await else {
        sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await?;
        return Ok(());
    };
    let last = end.unwrap_or(total.saturating_sub(1)).min(total.saturating_sub(1)).min(start + (1 << 20) - 1);
    let len = last + 1 - start.min(last + 1);
    let Some((local, _)) = (ensure)(id, start, len).await else {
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
    fn waveform_round_trip() {
        let v: Vec<u8> = (0..100).map(|i| (i * 7 % 32) as u8).collect();
        let packed = pack_waveform(&v);
        assert_eq!(packed.len(), 63);
        assert_eq!(&unpack_waveform(&packed)[..100], &v[..]);
    }

    #[test]
    fn opus_toc() {
        assert_eq!(opus_samples(&[0xF8]), 960); // CELT 20 ms, one frame
        assert_eq!(opus_samples(&[0x78]), 960); // SILK 20 ms (config 15)
        assert_eq!(opus_samples(&[0xF9]), 1920); // two frames
    }

    #[test]
    fn risky_files() {
        assert!(risky("C:/x/setup.EXE"));
        assert!(risky("a.ps1"));
        assert!(!risky("photo.jpg"));
    }

    #[test]
    fn webm_walk() {
        // EBML header, Segment (unknown size), Tracks > TrackEntry > CodecPrivate, Cluster (unknown) > Timecode, SimpleBlock
        let mut b = vec![0x1A, 0x45, 0xDF, 0xA3, 0x80];
        b.extend([0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        let head = b"OpusHead\x01\x01\x38\x01\x80\xBB\x00\x00\x00\x00\x00";
        let mut ce = vec![0x63, 0xA2, 0x80 | head.len() as u8];
        ce.extend(head);
        let mut te = vec![0xAE, 0x80 | ce.len() as u8];
        te.extend(&ce);
        b.extend([0x16, 0x54, 0xAE, 0x6B, 0x80 | te.len() as u8]);
        b.extend(&te);
        b.extend([0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        b.extend([0xE7, 0x81, 0x00]);
        b.extend([0xA3, 0x86, 0x81, 0x00, 0x14, 0x80, 0xF8, 0x01]);
        let mut o = Opus { head: None, packets: vec![], cluster_time: 0 };
        walk(&b, 0, b.len(), &mut o);
        assert_eq!(o.head.as_deref(), Some(&head[..]));
        assert_eq!(o.packets, vec![(20, vec![0xF8, 0x01])]);
    }
}
