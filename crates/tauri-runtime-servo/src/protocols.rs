//! Tauri's URI schemes (`tauri:`, `ipc:`, `asset:`, those of plugins) on top of Servo.
//!
//! Two ways in:
//! - `scheme://localhost/...` (Linux, macOS; and IPC everywhere): a Servo [`ProtocolHandler`]
//!   per scheme, which sees the whole request including its body;
//! - `http(s)://scheme.localhost/...` (what Tauri uses on Windows and Android): Servo hands
//!   these to [`intercept`] through the webview delegate, without the request body. That is
//!   enough for pages and files; IPC, which posts a body, goes to `ipc://localhost` instead
//!   (the initialization script rewrites the address, see `init.js`).

use std::borrow::Cow;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use ipc_channel::ipc;
use servo::protocol_handler::{
    DoneChannel, FetchContext, HttpStatus, NetworkError, ProtocolHandler, ProtocolRegistry, Request,
    ResourceFetchTiming, Response, ResponseBody,
};
use servo::{WebResourceLoad, WebResourceResponse};
use net_traits::request::{BodyChunkRequest, BodyChunkResponse, Origin};
use tauri_runtime::UserEvent;
use winit::event_loop::EventLoopProxy;

use crate::{Message, Shared};

/// The scheme of `window.ipc.postMessage` (see `init.js`).
pub(crate) const POST_MESSAGE_SCHEME: &str = "servo-ipc";

/// Tauri's own schemes, registered with Servo up front (Servo's registry can't grow later);
/// other schemes a webview brings are added when Servo starts, from the first webview.
const KNOWN_SCHEMES: &[&str] = &["tauri", "ipc", "asset"];

/// Tauri's handler of one scheme (the same type as `tauri_runtime::webview`'s private alias).
pub(crate) type SchemeHandler = dyn Fn(&str, http::Request<Vec<u8>>, Box<dyn FnOnce(http::Response<Cow<'static, [u8]>>) + Send>)
    + Send
    + Sync
    + 'static;
pub(crate) type Protocols = HashMap<String, Box<SchemeHandler>>;

/// What the network threads need to know of a webview.
#[derive(Clone)]
pub(crate) struct WebviewEntry {
    pub label: String,
    pub webview_id: u32,
    pub protocols: Arc<Protocols>,
}

/// Servo's protocol registry with a handler for each scheme.
pub(crate) fn registry<T: UserEvent>(
    extra: impl IntoIterator<Item = String>,
    shared: Arc<Shared>,
    proxy: EventLoopProxy<Message<T>>,
) -> ProtocolRegistry {
    let mut schemes: Vec<String> = KNOWN_SCHEMES.iter().map(|s| s.to_string()).collect();
    schemes.push(POST_MESSAGE_SCHEME.into());
    for s in extra {
        if !schemes.contains(&s) {
            schemes.push(s);
        }
    }
    let proxy = Arc::new(Mutex::new(proxy));
    let mut registry = ProtocolRegistry::default();
    for scheme in schemes {
        let handler = Scheme { scheme: scheme.clone(), shared: shared.clone(), proxy: proxy.clone() };
        if let Err(e) = registry.register(&scheme, handler) {
            log::warn!("tauri-runtime-servo: scheme {scheme} not registered: {e:?}");
        }
    }
    registry
}

struct Scheme<T: UserEvent> {
    scheme: String,
    shared: Arc<Shared>,
    proxy: Arc<Mutex<EventLoopProxy<Message<T>>>>,
}

type FutureResponse<'a> = Pin<Box<dyn Future<Output = Response> + Send + 'a>>;

fn error(message: impl Into<String>) -> Response {
    Response::network_error(NetworkError::ResourceLoadError(message.into()))
}

impl<T: UserEvent> ProtocolHandler for Scheme<T> {
    fn load<'a>(&'a self, request: &'a mut Request, _done_chan: &mut DoneChannel, _context: &FetchContext) -> FutureResponse<'a> {
        let url = request.current_url();
        let timing = ResourceFetchTiming::new(request.timing_type());
        let entry = request
            .target_webview_id
            .and_then(|id| self.shared.webviews.lock().ok()?.get(&id).cloned());
        log::debug!("servo: {} {url}", request.method);
        let Some(entry) = entry else {
            log::warn!("servo: {url}: no webview ({:?})", request.target_webview_id);
            return Box::pin(std::future::ready(error(format!("{url}: no webview"))));
        };
        let body = read_body(request);
        if self.scheme == POST_MESSAGE_SCHEME {
            let message = String::from_utf8_lossy(&body).into_owned();
            let sent = self.proxy.lock().map(|p| p.send_event(Message::Ipc(entry.webview_id, message)).is_ok());
            let mut response = Response::new(url, timing);
            response.status = HttpStatus::new_raw(if matches!(sent, Ok(true)) { 200 } else { 500 }, vec![]);
            response.headers.insert(http::header::ACCESS_CONTROL_ALLOW_ORIGIN, http::HeaderValue::from_static("*"));
            *response.body.lock() = ResponseBody::Done(Vec::new());
            return Box::pin(std::future::ready(response));
        }
        let Some(handler) = entry.protocols.get(&self.scheme) else {
            return Box::pin(std::future::ready(error(format!("{url}: no handler for {}", self.scheme))));
        };
        let mut builder = http::Request::builder().method(request.method.clone()).uri(url.as_str());
        for (name, value) in request.headers.iter() {
            builder = builder.header(name, value);
        }
        // Tauri's IPC takes the page's address from Origin
        if !request.headers.contains_key(http::header::ORIGIN) {
            if let Origin::Origin(origin) = &request.origin {
                builder = builder.header(http::header::ORIGIN, origin.ascii_serialization().into_owned());
            }
        }
        let http_request = match builder.body(body) {
            Ok(r) => r,
            Err(e) => return Box::pin(std::future::ready(error(format!("{url}: {e}")))),
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        handler(&entry.label, http_request, Box::new(move |response| {
            let _ = tx.send(response);
        }));
        Box::pin(async move {
            match rx.await {
                Ok(r) => {
                    log::debug!("servo: {url} -> {} ({} bytes)", r.status(), r.body().len());
                    to_servo(r, url, timing)
                }
                Err(_) => {
                    log::warn!("servo: {url}: no response");
                    error("no response")
                }
            }
        })
    }

    fn is_fetchable(&self) -> bool {
        true
    }

    fn is_secure(&self) -> bool {
        true
    }
}

fn to_servo(r: http::Response<Cow<'static, [u8]>>, url: servo::ServoUrl, timing: ResourceFetchTiming) -> Response {
    let mut response = Response::new(url, timing);
    let status = r.status();
    response.status = HttpStatus::new(status, status.canonical_reason().unwrap_or("").as_bytes().to_vec());
    response.headers = r.headers().clone();
    *response.body.lock() = ResponseBody::Done(r.into_body().into_owned());
    response
}

/// The whole body of a request, as Servo streams it from the page.
fn read_body(request: &mut Request) -> Vec<u8> {
    let Some(body) = request.body.as_ref() else { return Vec::new() };
    let stream = body.clone_stream();
    let mut stream = stream.lock();
    let Some(chunks) = stream.as_mut() else { return Vec::new() };
    let Ok((tx, rx)) = ipc::channel::<BodyChunkResponse>() else { return Vec::new() };
    if chunks.send(BodyChunkRequest::Connect(tx)).is_err() || chunks.send(BodyChunkRequest::Chunk).is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    while let Ok(BodyChunkResponse::Chunk(bytes)) = rx.recv() {
        out.extend_from_slice(&bytes);
        if chunks.send(BodyChunkRequest::Chunk).is_err() {
            break;
        }
    }
    out
}

thread_local! {
    /// Loads waiting for Tauri's answer (a `WebResourceLoad` stays on the main thread).
    static LOADS: std::cell::RefCell<HashMap<u64, WebResourceLoad>> = std::cell::RefCell::default();
    static NEXT_LOAD: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// `http(s)://scheme.localhost/...` for one of the webview's schemes: answer it with Tauri's
/// handler (the answer comes back to the main thread). Gives the load back when it isn't ours.
pub(crate) fn intercept<T: UserEvent>(
    load: WebResourceLoad,
    label: &str,
    protocols: &Protocols,
    proxy: &EventLoopProxy<Message<T>>,
) -> Option<WebResourceLoad> {
    let request = load.request();
    let url = request.url.clone().into_url();
    let scheme = url.host_str().and_then(|h| h.strip_suffix(".localhost")).unwrap_or("").to_string();
    let Some(handler) = protocols.get(&scheme)
    else {
        if crate::fetcher::wanted(request) {
            log::debug!("servo: {} {url} (fetcher)", request.method);
            return fetch(load, proxy);
        }
        log::debug!("servo: {} {url} (network)", request.method);
        return Some(load);
    };
    log::debug!("servo: {} {url} (intercepted)", request.method);
    // Tauri's handlers expect `scheme://localhost/path` whatever the page used (wry rewrites
    // the address the same way)
    let mut uri = format!("{scheme}://localhost{}", url.path());
    if let Some(q) = url.query() {
        uri.push('?');
        uri.push_str(q);
    }
    let mut builder = http::Request::builder().method(request.method.clone()).uri(uri);
    for (name, value) in request.headers.iter() {
        builder = builder.header(name, value);
    }
    let Ok(http_request) = builder.body(Vec::new()) else { return Some(load) };
    let id = keep(load);
    let proxy = Mutex::new(proxy.clone());
    handler(label, http_request, Box::new(move |r| {
        let task = move |_: &crate::context::Context<T>, _: Option<&winit::event_loop::ActiveEventLoop>| {
            let Some(load) = LOADS.with(|l| l.borrow_mut().remove(&id)) else { return };
            log::debug!("servo: {url} -> {} ({} bytes)", r.status(), r.body().len());
            let response = WebResourceResponse::new(url).headers(r.headers().clone()).status_code(r.status());
            let mut load = load.intercept(response);
            load.send_body_data(r.into_body().into_owned());
            load.finish();
        };
        if let Ok(p) = proxy.lock() {
            let _ = p.send_event(Message::Task(Box::new(task)));
        }
    }));
    None
}

/// Keep a load on the main thread until its answer comes; the id finds it again.
fn keep(load: WebResourceLoad) -> u64 {
    let id = NEXT_LOAD.with(|n| {
        n.set(n.get() + 1);
        n.get()
    });
    LOADS.with(|l| l.borrow_mut().insert(id, load));
    id
}

/// Download the load with [`crate::fetcher`] and answer it on the main thread; when the
/// download fails, the load goes back to Servo's own network code.
fn fetch<T: UserEvent>(load: WebResourceLoad, proxy: &EventLoopProxy<Message<T>>) -> Option<WebResourceLoad> {
    let request = load.request().clone();
    let url = request.url.clone().into_url();
    let id = keep(load);
    let proxy = Mutex::new(proxy.clone());
    crate::fetcher::fetch(&request, move |fetched| {
        let task = move |_: &crate::context::Context<T>, _: Option<&winit::event_loop::ActiveEventLoop>| {
            // dropped without an answer, a load goes to the network
            let Some(load) = LOADS.with(|l| l.borrow_mut().remove(&id)) else { return };
            let Some(f) = fetched else { return };
            log::debug!("servo: {url} -> {} ({} bytes, fetcher)", f.status, f.body.len());
            let response = WebResourceResponse::new(url).headers(f.headers).status_code(f.status);
            let mut load = load.intercept(response);
            load.send_body_data(f.body);
            load.finish();
        };
        if let Ok(p) = proxy.lock() {
            let _ = p.send_event(Message::Task(Box::new(task)));
        }
    });
    None
}
