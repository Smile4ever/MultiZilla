//! A page's scripts, style sheets and fonts over https, downloaded outside Servo's own
//! network code.
//!
//! Servo 0.9 takes a connection that breaks off in the middle of a response body for the end
//! of the file (`servo-net`'s `http_loader` only treats decompression errors as errors), and
//! it opens connections to a host without a limit, which a CDN (discord.com's Cloudflare)
//! answers by closing them. Discord's 13 MB main script then arrives cut off at a different
//! place every start, and the app never starts. Here the downloads go through reqwest: a few
//! at a time per host, and a download that breaks off is tried again. When that fails too,
//! the load goes back to Servo.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use http::{header, HeaderMap, Method, StatusCode};
use net_traits::request::Destination;
use servo::WebResourceRequest;
use tokio::sync::Semaphore;

/// Downloads at the same time per host (what browsers allow per host over HTTP/1.1).
const PER_HOST: usize = 6;
const ATTEMPTS: u32 = 3;

pub(crate) struct Fetched {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

struct Fetcher {
    runtime: tokio::runtime::Runtime,
    client: reqwest::Client,
    hosts: Mutex<HashMap<String, Arc<Semaphore>>>,
}

fn fetcher() -> Option<&'static Fetcher> {
    static FETCHER: OnceLock<Option<Fetcher>> = OnceLock::new();
    FETCHER
        .get_or_init(|| {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("servo-fetch")
                .enable_all()
                .build()
                .map_err(|e| log::warn!("servo: no download threads: {e}"))
                .ok()?;
            let client = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(15))
                .read_timeout(Duration::from_secs(30))
                .build()
                .map_err(|e| log::warn!("servo: no download client: {e}"))
                .ok()?;
            Some(Fetcher { runtime, client, hosts: Mutex::default() })
        })
        .as_ref()
}

/// Whether this load goes through [`fetch`]: plain downloads of static files, nothing that
/// needs Servo's cookies or carries credentials of its own.
pub(crate) fn wanted(request: &WebResourceRequest) -> bool {
    request.method == Method::GET
        && request.url.scheme() == "https"
        && !request.is_for_main_frame
        && !request.is_redirect
        && matches!(request.destination, Destination::Script | Destination::Style | Destination::Font)
        && !request.headers.contains_key(header::AUTHORIZATION)
        && !request.headers.contains_key(header::RANGE)
}

/// Download `request` in the background; `done` gets the whole response, or `None` when it
/// couldn't be downloaded (the caller then lets Servo try).
pub(crate) fn fetch(request: &WebResourceRequest, done: impl FnOnce(Option<Fetched>) + Send + 'static) {
    let Some(f) = fetcher() else { return done(None) };
    let url = request.url.clone().into_url();
    let host = url.host_str().unwrap_or("").to_string();
    let mut headers = HeaderMap::new();
    for (name, value) in request.headers.iter() {
        // reqwest sets these itself (and decompresses what it asked for)
        if matches!(*name, header::HOST | header::ACCEPT_ENCODING | header::CONNECTION | header::CONTENT_LENGTH) {
            continue;
        }
        headers.append(name, value.clone());
    }
    if !headers.contains_key(header::REFERER) {
        if let Some(r) = request.referrer_url.as_ref().and_then(|r| header::HeaderValue::from_str(r.as_str()).ok()) {
            headers.insert(header::REFERER, r);
        }
    }
    let slots = f
        .hosts
        .lock()
        .map(|mut h| h.entry(host).or_insert_with(|| Arc::new(Semaphore::new(PER_HOST))).clone())
        .ok();
    f.runtime.spawn(async move {
        let _slot = match &slots {
            Some(s) => s.acquire().await.ok(),
            None => None,
        };
        for attempt in 1..=ATTEMPTS {
            match get(&f.client, &url, &headers).await {
                Ok(fetched) => return done(Some(fetched)),
                Err(e) => log::warn!("servo: {url}: attempt {attempt} of {ATTEMPTS} failed: {e}"),
            }
        }
        done(None)
    });
}

async fn get(client: &reqwest::Client, url: &url::Url, headers: &HeaderMap) -> Result<Fetched, reqwest::Error> {
    let response = client.get(url.as_str()).headers(headers.clone()).send().await?;
    let status = response.status();
    let mut headers = response.headers().clone();
    // the body below is whole and decompressed
    for name in [header::CONTENT_ENCODING, header::CONTENT_LENGTH, header::TRANSFER_ENCODING] {
        headers.remove(name);
    }
    // an error here (connection gone mid-body) is what Servo would have taken for the end
    let body = response.bytes().await?.to_vec();
    Ok(Fetched { status, headers, body })
}
