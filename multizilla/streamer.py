"""Local HTTP server that streams videos to the viewer while they are still downloading.

<video src="http://127.0.0.1:PORT/v/TOKEN"> asks for byte ranges. Bytes that are already in
the (partial) file on disk come from there; a range further on (seeking, or the index at the
end of an mp4) is fetched separately from the network via the backend's fetch function.
Only reachable from this computer, and only with the random token of a registered video."""
import http.server
import os
import re
import secrets
import threading
import time

CHUNK = 256 * 1024
AHEAD = 4 * 1024 * 1024        # this close behind the download: wait for it instead of fetching
STALL = 3.0                    # seconds without growth: the download is not coming, fetch it

_streams = {}                  # token -> Stream
_by_key = {}                   # key -> token
_lock = threading.Lock()
_server = None


class Stream:
    def __init__(self, size, mime, locate, fetch=None):
        self.size = size
        self.mime = mime
        self.locate = locate   # () -> (path or None, bytes on disk)
        self.fetch = fetch     # (offset) -> bytes from offset (at least 1), or None


def _read(path, pos, n):
    try:
        with open(path, "rb") as f:        # opened per piece: the download may rename the file
            f.seek(pos)
            return f.read(n)
    except OSError:
        return b""


class _Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_HEAD(self):
        self.serve(body=False)

    def do_GET(self):
        self.serve(body=True)

    def serve(self, body):
        m = re.fullmatch(r"/v/([\w-]+)", self.path.split("?")[0])
        s = _streams.get(m.group(1)) if m else None
        if s is None:
            self.send_error(404)
            return
        start, end = 0, s.size - 1
        r = re.fullmatch(r"bytes=(\d*)-(\d*)", self.headers.get("Range", "").strip())
        if r and (r.group(1) or r.group(2)):
            if r.group(1):
                start = int(r.group(1))
                end = min(int(r.group(2)), end) if r.group(2) else end
            else:                                        # bytes=-N: the last N bytes
                start = max(0, s.size - int(r.group(2)))
        if start > end:
            self.send_response(416)
            self.send_header("Content-Range", f"bytes */{s.size}")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        self.send_response(206 if r else 200)
        self.send_header("Content-Type", s.mime)
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(end - start + 1))
        if r:
            self.send_header("Content-Range", f"bytes {start}-{end}/{s.size}")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        if body:
            try:
                self.send_range(s, start, end)
            except (ConnectionError, OSError, TimeoutError):
                pass                                     # the player stopped or seeks elsewhere

    def send_range(self, s, pos, end):
        seen, since = -1, time.monotonic()
        while pos <= end:
            path, have = s.locate()
            if path and have > pos:
                data = _read(path, pos, min(CHUNK, have - pos, end - pos + 1))
            elif s.fetch and (pos - have > AHEAD or time.monotonic() - since > STALL):
                data = s.fetch(pos)
                data = data[:end - pos + 1] if data else data
                if not data:
                    return
            else:                                        # the download is about to get here
                if have != seen:
                    seen, since = have, time.monotonic()
                elif time.monotonic() - since > 60:
                    return
                time.sleep(0.1)
                continue
            if data:
                self.wfile.write(data)
                pos += len(data)
                since = time.monotonic()

    def log_message(self, *args):
        pass


def register(key, size, mime, locate, fetch=None):
    """URL at which the video plays; the same key gives the same URL."""
    global _server
    with _lock:
        if _server is None:
            _server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), _Handler)
            _server.daemon_threads = True
            threading.Thread(target=_server.serve_forever, name="videostream", daemon=True).start()
        token = _by_key.get(key)
        if token is None:
            token = secrets.token_urlsafe(16)
            _by_key[key] = token
        _streams[token] = Stream(size, mime, locate, fetch)
        while len(_streams) > 50:                        # old ones out
            old = next(iter(_streams))
            del _streams[old]
            for k, t in list(_by_key.items()):
                if t == old:
                    del _by_key[k]
    return f"http://127.0.0.1:{_server.server_address[1]}/v/{token}"


def file_locator(path_fn):
    """locate() for a path that can change (partial file → final file)."""
    def locate():
        p = path_fn()
        try:
            return (p, os.path.getsize(p)) if p else (None, 0)
        except OSError:
            return None, 0
    return locate
