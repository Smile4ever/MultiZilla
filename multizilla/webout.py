"""The message window: a WebView (Edge WebView2 on Windows, WKWebView on macOS,
WebKitGTK on Linux) with the HTML from render.py.

The page is a fixed shell (SHELL) that is loaded once; every render replaces its
content via JavaScript. Everything the user does in the page (links, the reaction bar,
right-click, clicking a name, scrolling, keys) comes back as a JSON message."""
import hashlib
import html
import json
import os
import pathlib

import wx
import wx.html2

from .config import CACHEDIR
from .i18n import _
from .mediautil import emojify
from .render import file_url, mix

SHELL = r"""<!DOCTYPE html>
<html><head><meta charset="utf-8">
<style>
:root { --bg:#fff; --fg:#000; --link:#0645ad; --bar:#dde2ea; --sep:#c5cad2; --tab:#e4e7ec;
        --att:#f3c54a; --face:sans-serif; --size:10pt; }
html { color-scheme:var(--cs, light); }
html, body { margin:0; padding:0; height:100%; background:var(--bg); color:var(--fg); }
body { font-family:var(--face); font-size:var(--size); overflow:hidden; overflow-wrap:anywhere;
       display:flex; flex-direction:column; -webkit-user-select:text; user-select:text; }
#s { flex:1; min-height:0; overflow-y:auto; overflow-x:hidden; }
#h { flex:none; display:none; position:relative; z-index:5; padding:8px 12px 8px 10px;
     background:var(--hbg); border-bottom:1px solid var(--sep); box-shadow:0 1px 4px rgba(0,0,0,.08);
     -webkit-user-select:none; user-select:none; }
#h .top { display:flex; align-items:center; gap:12px; }
#h .av { flex:none; border-radius:50%; display:block; }
#h .who { flex:1; min-width:0; }
#h .ttl { font-size:1.3em; font-weight:600; line-height:1.2; white-space:nowrap; overflow:hidden;
          text-overflow:ellipsis; }
#h .kind { font-weight:normal; font-size:.72em; color:var(--hlab); margin-left:.5em; }
#h .facts { display:flex; flex-wrap:wrap; gap:1px 14px; margin-top:2px; font-size:.88em; color:var(--hlab); }
#h .fact b { color:var(--fg); font-weight:600; margin-left:.3em; }
#h .fact a { text-decoration:none; }
#h .fact a:hover { text-decoration:underline; }
#h .acts { flex:none; display:flex; flex-wrap:wrap; justify-content:flex-end; gap:6px; max-width:50%; }
#h .act { padding:3px 11px; border-radius:999px; background:var(--tab); color:var(--link);
          border:1px solid var(--sep); text-decoration:none; white-space:nowrap; font-size:.9em; }
#h .act:hover { background:var(--hov); border-color:var(--link); }
#h .pin { display:flex; align-items:center; gap:8px; margin-top:7px; padding:4px 10px; text-decoration:none;
          color:var(--fg); background:var(--qbg); border-left:3px solid var(--link); border-radius:0 6px 6px 0; }
#h .pin b { color:var(--link); font-weight:600; flex:none; }
#h .pin span { white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
#h .pin:hover { background:var(--hov); }
#h .about { margin-top:6px; font-size:.9em; color:var(--quote); cursor:pointer; -webkit-user-select:text;
            user-select:text; display:-webkit-box; -webkit-line-clamp:2; -webkit-box-orient:vertical;
            overflow:hidden; }
#h .about.open { display:block; }
#h .about b { color:var(--hlab); font-weight:600; margin-right:.4em; }
#h .more { display:flex; flex-wrap:wrap; gap:1px 14px; margin-top:6px; font-size:.88em; color:var(--hlab); }
#c { padding:0 2px 4px 2px; }
a { color:var(--link); }
img { vertical-align:baseline; }
img[align="absmiddle"] { vertical-align:middle; }
font[size="-1"] { font-size:.85em; }
font[size="-2"] { font-size:.7em; }
font[size="+1"] { font-size:1.2em; }
font[size="+2"] { font-size:1.45em; }
span.e, #bar a { font-family:'Segoe UI Emoji', 'Apple Color Emoji', 'Noto Color Emoji', var(--face); }
span.e { line-height:1; vertical-align:-0.1em; }
td.nick.click { cursor:pointer; }
td.time a { text-decoration:none; }
td.time a:hover { text-decoration:underline; }
tr.msg > td { transition:background-color .08s; }
tr.msg:not(.hl):hover > td.body, tr.msg:not(.hl):hover > td.time { background:var(--hov); }
tr.day > td { padding:8px 6px 4px; }
tr.day span { display:flex; align-items:center; gap:10px; color:var(--info); font-size:.85em; }
tr.day span::before, tr.day span::after { content:""; flex:1; height:1px; background:var(--sep); }
tr.day.new span { color:var(--act); font-weight:bold; }
tr.day.new span::before, tr.day.new span::after { background:var(--act); opacity:.6; }
a.quote { display:block; max-width:36em; margin:1px 0 3px; padding:2px 8px; text-decoration:none;
          border-left:3px solid; border-radius:0 6px 6px 0; background:var(--qbg); font-size:.9em; }
a.quote b, a.quote span { display:block; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; }
a.quote:hover { filter:brightness(.96); }
img.media { border-radius:8px; display:block; margin:2px 0; }
img.media.sticker { border-radius:0; }
img.media.round { border-radius:50%; }
a:has(> img.media) { display:inline-block; }
span.ph { display:flex; align-items:center; justify-content:center; margin:2px 0; border-radius:8px;
          background:var(--qbg); color:var(--info); font-size:.85em; }
div.chips { display:flex; flex-wrap:wrap; gap:4px; margin:3px 0 1px; }
.chip { display:inline-flex; align-items:center; gap:4px; padding:1px 8px 1px 5px; border-radius:999px;
        background:var(--tab); color:var(--quote); text-decoration:none; border:1px solid transparent;
        line-height:1.35; }
a.chip:hover { border-color:var(--sep); }
.chip.mine { background:var(--chipmine); color:var(--fg); border-color:var(--link); }
.chip img { vertical-align:middle; }
div.btnrow { display:flex; flex-wrap:wrap; gap:4px; margin-top:4px; max-width:40em; }
a.btn { flex:1 1 auto; text-align:center; padding:3px 10px; border-radius:6px; text-decoration:none;
        background:var(--tab); color:var(--link); border:1px solid var(--sep); }
a.btn:hover { background:var(--hov); }
font.meta { margin-left:.6em; }
div.poll { display:flex; flex-direction:column; gap:3px; margin:4px 0 3px; max-width:28em; }
.opt { position:relative; display:flex; align-items:center; gap:8px; padding:3px 10px; border-radius:6px;
       background:var(--tab); color:var(--fg); text-decoration:none; border:1px solid transparent;
       overflow:hidden; }
a.opt:hover { border-color:var(--link); }
.opt.on { border-color:var(--link); }
.opt.res::before { content:""; position:absolute; left:0; top:0; bottom:0; width:var(--pct);
                   background:var(--chipmine); }
.opt > span { position:relative; }
.opt .txt { flex:1; }
.opt .mark { color:var(--link); }
.opt .pct { font-size:.85em; color:var(--quote); }
.opt .ok { font-size:.85em; color:var(--join); }
::selection { background:var(--sel); }
#bar { position:fixed; display:none; z-index:10; white-space:nowrap; padding:1px;
       background:var(--bar); border:1px solid var(--sep); border-radius:5px;
       box-shadow:0 2px 6px rgba(0,0,0,.25); -webkit-user-select:none; user-select:none; }
#bar a { display:inline-block; min-width:1.6em; padding:2px 5px; text-align:center;
         text-decoration:none; color:var(--fg); border-radius:4px; font-size:1.35em; line-height:1.25; }
#bar a:hover { background:var(--tab); }
#bar a.mine { background:var(--att); }
#bar a.sym { font-weight:bold; }
#bar i { display:inline-block; width:1px; height:1.5em; margin:0 3px; background:var(--sep);
         vertical-align:middle; }
</style></head>
<body><div id="h"></div><div id="s"><div id="c"></div></div><div id="bar"></div>
<script>
"use strict";
const C = document.getElementById('c'), BAR = document.getElementById('bar');
const H = document.getElementById('h'), S = document.getElementById('s');
const SE = () => S;                          // the messages scroll; the header stays
let stick = true, hoverHref = null, barHref = null, lastReport = '';
const post = o => { try { window.mz.postMessage(JSON.stringify(o)); } catch (e) {} };

function atBottom() { const s = SE(); return s.scrollTop + s.clientHeight >= s.scrollHeight - 6; }
function toBottom() { const s = SE(); s.scrollTop = s.scrollHeight; }
function report() {
  const s = SE();
  const r = [Math.round(s.scrollTop), s.clientHeight, s.scrollHeight, atBottom()].join(',');
  if (r !== lastReport) { lastReport = r; post({t:'scroll', top:s.scrollTop, ch:s.clientHeight,
                                                sh:s.scrollHeight, bottom:atBottom()}); }
}
let scrollQueued = false;
S.addEventListener('scroll', () => {
  stick = atBottom();
  if (!scrollQueued) { scrollQueued = true; requestAnimationFrame(() => { scrollQueued = false; report(); }); }
  if (barHref) placeBar();
}, {passive:true});
// images that load later, the window that gets smaller, …: stay at the bottom
new ResizeObserver(() => { if (stick) toBottom(); report(); }).observe(C);
window.addEventListener('resize', () => { if (stick) toBottom(); report(); });

function rowOf(el) {
  for (let tr = el && el.closest ? el.closest('tr') : null; tr; tr = tr.parentElement.closest('tr'))
    if (tr.dataset.m) return tr;
  return null;
}
function markRows() {
  for (const tr of C.querySelectorAll('tr')) {
    if (!tr.cells.length || tr.cells.length < 4) continue;
    const a = tr.cells[0].querySelector('a[href^="m:"]');
    if (!a) continue;
    tr.dataset.m = a.getAttribute('href');
    tr.cells[1].classList.add('nick');
  }
}
function setContent(o) {
  try { fill(o); }
  catch (e) {                                // never an empty window: show the HTML as it is
    post({t:'jserr', msg:'setContent: ' + e, stack:String(e.stack || '')});
    try { C.innerHTML = o.html; markRows(); toBottom(); } catch (e2) {}
    post({t:'shown', seq:o.seq || 0});
  }
}
function fill(o) {
  const doc = new DOMParser().parseFromString(o.html, 'text/html');
  const b = doc.body, st = document.documentElement.style;
  for (const [attr, v] of [['bgcolor', '--bg'], ['text', '--fg'], ['link', '--link']])
    if (b.getAttribute(attr)) st.setProperty(v, b.getAttribute(attr));
  for (const k in (o.vars || {})) st.setProperty(k, o.vars[k]);
  const top = SE().scrollTop;
  C.replaceChildren(...Array.from(b.childNodes));
  markRows();
  for (const td of C.querySelectorAll('td.nick')) {
    const tip = (o.nicktips || {})[td.parentElement.dataset.m];
    if (tip) { td.title = tip; td.classList.add('click'); }
  }
  if (o.mode === 'bottom') { stick = true; toBottom(); }
  else if (o.mode === 'anchor') {
    const a = document.getElementsByName(o.anchor)[0];
    const el = a ? (a.closest('tr') || a) : null;
    if (el) { el.scrollIntoView({block:'start'}); }
    stick = atBottom();
  } else { SE().scrollTop = (o.restore_top != null ? o.restore_top : top); stick = atBottom(); }
  if (barHref) { if (!findRow(barHref)) hideBar(); else placeBar(); }
  lastReport = ''; report();
  post({t:'shown', seq:o.seq || 0});
}
function setHeader(o) {
  const st = document.documentElement.style;
  for (const k in (o.vars || {})) st.setProperty(k, o.vars[k]);
  const keep = stick;
  H.innerHTML = o.html || '';
  H.style.display = o.html ? 'block' : 'none';
  if (keep) toBottom();
  report();
}
H.addEventListener('click', e => {           // description / bio: fold open and closed
  const ab = e.target.closest('.about');
  if (ab && !e.target.closest('a') && !String(window.getSelection())) ab.classList.toggle('open');
});
function findRow(href) {
  for (const tr of C.querySelectorAll('tr')) if (tr.dataset.m === href) return tr;
  return null;
}
function showBar(href, html) {
  if (href !== hoverHref) return;            // mouse already elsewhere
  BAR.innerHTML = html; barHref = href; BAR.style.display = 'block'; placeBar();
}
function placeBar() {
  const tr = findRow(barHref);
  if (!tr) { hideBar(); return; }
  const body = tr.cells[tr.cells.length - 1].getBoundingClientRect(), r = tr.getBoundingClientRect();
  const w = BAR.offsetWidth, h = BAR.offsetHeight, area = S.getBoundingClientRect();
  const right = area.left + S.clientWidth;
  // top right of the message, half over the line above it (it covers no text of the next one)
  let x = Math.max(body.left, Math.min(body.right, right) - w - 10);
  let y = r.top - Math.round(h * 0.55);
  y = Math.max(area.top + 2, Math.min(y, area.bottom - h - 2));
  BAR.style.left = x + 'px'; BAR.style.top = y + 'px';
}
function hideBar() { BAR.style.display = 'none'; barHref = null; }

let hoverTimer = null;
document.addEventListener('mousemove', e => {
  if (BAR.contains(e.target)) return;
  const tr = rowOf(e.target), href = tr ? tr.dataset.m : null;
  if (href === hoverHref) return;
  hoverHref = href;
  clearTimeout(hoverTimer);
  hoverTimer = setTimeout(() => {
    if (!hoverHref) hideBar();
    post({t:'hover', href:hoverHref});
  }, 60);
});
document.addEventListener('mouseleave', () => {
  hoverHref = null;
  setTimeout(() => { if (!hoverHref) { hideBar(); post({t:'hover', href:null}); } }, 200);
});
document.addEventListener('click', e => {
  const a = e.target.closest('a[href]');
  if (a) { e.preventDefault(); post({t:'link', href:a.getAttribute('href')}); return; }
  const td = e.target.closest('td.nick.click');
  if (td && !String(window.getSelection())) { post({t:'nick', href:td.parentElement.dataset.m}); }
});
document.addEventListener('auxclick', e => {
  const a = e.target.closest('a[href]');
  if (a) { e.preventDefault(); if (e.button === 1) post({t:'link', href:a.getAttribute('href'), middle:true}); }
});
document.addEventListener('mouseup', e => {
  if (e.button !== 0) return;
  setTimeout(() => {
    if (!String(window.getSelection()) && !e.target.closest('a[href]')) post({t:'focus'});
  }, 0);
});
document.addEventListener('contextmenu', e => {
  e.preventDefault();
  const tr = rowOf(e.target);
  post({t:'menu', href:tr ? tr.dataset.m : null, sel:String(window.getSelection())});
});
let selTimer = null;
document.addEventListener('selectionchange', () => {
  clearTimeout(selTimer);
  selTimer = setTimeout(() => post({t:'sel', text:String(window.getSelection())}), 120);
});
let wheelAcc = {};
document.addEventListener('wheel', e => {
  if (!(e.ctrlKey || e.shiftKey) || (e.ctrlKey && e.shiftKey)) return;
  e.preventDefault();                       // no browser zoom; Ctrl = text size, Shift = tabs
  const mod = e.ctrlKey ? 'ctrl' : 'shift';
  const d = e.deltaY || e.deltaX;
  wheelAcc[mod] = (wheelAcc[mod] || 0) + d;
  const steps = Math.trunc(wheelAcc[mod] / 100);
  if (steps) { wheelAcc[mod] -= steps * 100; post({t:'wheel', mod:mod, steps:-steps}); }
}, {passive:false});
document.addEventListener('keydown', e => {
  const k = e.key, ctrl = e.ctrlKey || e.metaKey;
  if (ctrl && !e.altKey && (k === 'c' || k === 'C' || k === 'a' || k === 'A' || k === 'Insert')) return;
  if (!ctrl && !e.altKey && ['PageUp', 'PageDown', 'Home', 'End', 'ArrowUp', 'ArrowDown', 'Shift',
                             'Control', 'Alt', 'Meta'].includes(k)) return;
  e.preventDefault();                       // everything else belongs to the input line / the menus
  post({t:'key', key:k, code:e.keyCode, ctrl:ctrl, shift:e.shiftKey, alt:e.altKey});
});
function scrollPages(n) { SE().scrollBy(0, n * SE().clientHeight * 0.9); }
function selectAll() { const r = document.createRange(); r.selectNodeContents(C);
                       const s = window.getSelection(); s.removeAllRanges(); s.addRange(r); }
window.addEventListener('error', e => post({t:'jserr', msg:String(e.message), line:e.lineno}));
window.addEventListener('unhandledrejection', e => post({t:'jserr', msg:'promise: ' + e.reason}));
post({t:'ready'});
</script></body></html>"""


def setup_webview_env(demo=False):
    """Before the first webview: settings of the web engine (WebView2) for this process.

    Every MultiZilla process gets its own data folder. Programs that share a folder share
    one browser process: a new MultiZilla started while the previous one (or the demo) was
    still closing attached itself to that dying browser and never got a working message
    window. Folders of processes that are gone are removed (in use = locked = skipped)."""
    import shutil
    if os.name == "nt":
        # wx looks for WebView2Loader.dll by name only. Started via the Python Install Manager's
        # launcher (Python/bin/python.exe, e.g. a double-click on MultiZilla.pyw) Windows does not
        # find it next to wx: then Edge seemed unavailable and the ancient IE engine was used,
        # which cannot run the page. Loaded once by full path, every later lookup finds it.
        try:
            import ctypes
            ctypes.WinDLL(os.path.join(os.path.dirname(wx.__file__), "WebView2Loader.dll"))
        except OSError as e:
            print(f"web: WebView2Loader.dll could not be loaded: {e}")
    base = os.path.join(os.path.dirname(CACHEDIR), "webview-demo" if demo else "webview")
    mine = os.path.join(base, str(os.getpid()))
    try:
        for name in os.listdir(base) if os.path.isdir(base) else ():
            path = os.path.join(base, name)
            if path != mine:
                shutil.rmtree(path, ignore_errors=True)
    except OSError:
        pass
    shutil.rmtree(os.path.join(os.path.dirname(CACHEDIR), "EBWebView"), ignore_errors=True)  # before 0.3: shared
    os.makedirs(mine, exist_ok=True)
    os.environ["WEBVIEW2_USER_DATA_FOLDER"] = mine
    # read once, when the browser starts: videos in the viewer start with sound right away
    args = os.environ.get("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "")
    if "autoplay-policy" not in args:
        os.environ["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = (args + " --autoplay-policy=no-user-gesture-required").strip()


def _uri(path):
    return pathlib.Path(os.path.abspath(path)).as_uri()


class WebHover:
    """The reaction bar under the message under the mouse, drawn in the page.
    The same attributes as before (target, sig, hide, IsShown) for frame_messages.py."""

    def __init__(self, out):
        self.out = out
        self.target = None          # (View, Msg)
        self.sig = None
        self.shown = False

    def IsShown(self):
        return self.shown

    def hide(self):
        if self.shown:
            self.out.run("hideBar()")
        self.shown = False
        self.target = None

    def show(self, href, v, m, emojis, mine, can_reply, px):
        def btn(href_, label, tip, cls=""):
            c = f' class="{cls}"' if cls else ""
            return f'<a href="{html.escape(href_)}" title="{html.escape(tip)}"{c}>{label}</a>'

        parts = []
        for e in emojis:
            tip = _("Remove my reaction") if e == mine else _("React with {emoji}").format(emoji=e)
            label = emojify(html.escape(e), px, file_url)
            parts.append(btn("bar:react:" + e, label, tip, "mine" if e == mine else ""))
        if emojis:
            parts.append("<i></i>")
        if can_reply:
            parts.append(btn("bar:reply", "↳", _("Reply"), "sym"))
        parts.append(btn("bar:menu", "⋯", _("More (same as right-click)"), "sym"))
        self.target, self.shown = (v, m), True
        self.out.run(f"showBar({json.dumps(href)}, {json.dumps(''.join(parts))})")


class WebOutput(wx.Panel):
    def __init__(self, parent, frame):
        super().__init__(parent, style=wx.BORDER_NONE)
        self.frame = frame
        self.ready = False
        self.last = None             # last content (sent again after a reload)
        self.queued = None
        self.selection = ""
        self.top = self.client_h = self.scroll_h = 0
        self.at_bottom = True
        self.css_vars = {}
        self.header_html = ""
        self.hover = WebHover(self)
        self.seq = self.shown_seq = 0     # content sent / content the page confirmed (watchdog)
        self.restarts = 0
        self.web = None
        self.SetSizer(wx.BoxSizer(wx.VERTICAL))
        # same shell = same file; another version (demo, update) gets its own file
        digest = hashlib.md5(SHELL.encode()).hexdigest()[:10]
        self.shell = os.path.join(CACHEDIR, f"output_{digest}.html")
        os.makedirs(CACHEDIR, exist_ok=True)
        if not os.path.exists(self.shell):
            with open(self.shell, "w", encoding="utf-8") as f:
                f.write(SHELL)
        self.create_web()

    def create_web(self):
        """(Re)creates the webview: at the start, and when its browser process died."""
        s = self.GetSizer()
        if self.web is not None:
            self.web.Destroy()
            self.web = None
        s.Clear(delete_windows=True)
        self.ready = False
        edge = wx.html2.WebView.IsBackendAvailable(wx.html2.WebViewBackendEdge)
        backend = wx.html2.WebViewBackendEdge if edge else wx.html2.WebViewBackendDefault
        try:
            if os.name == "nt" and not edge:         # the default would be IE: it cannot run the page
                raise RuntimeError("Microsoft Edge WebView2 is not available")
            self.web = wx.html2.WebView.New(self, backend=backend, style=wx.BORDER_NONE)
        except Exception as e:                   # noqa: BLE001 - no WebView2 / WebKitGTK
            self.web = None
            msg = wx.StaticText(self, label=_("The message window needs a web engine (WebView2 on Windows, "
                                              "WebKitGTK on Linux), which is not available: {error}").format(error=e))
            s.Add(msg, 1, wx.EXPAND | wx.ALL, self.FromDIP(12))
            self.Layout()
            return
        self.web.EnableContextMenu(False)
        try:
            self.web.EnableAccessToDevTools(False)
        except Exception:
            pass
        self.web.AddScriptMessageHandler("mz")
        self.web.Bind(wx.html2.EVT_WEBVIEW_SCRIPT_MESSAGE_RECEIVED, self.on_message)
        self.web.Bind(wx.html2.EVT_WEBVIEW_NAVIGATING, self.on_navigating)
        self.web.Bind(wx.html2.EVT_WEBVIEW_NEWWINDOW, self.on_new_window)
        self.web.Bind(wx.html2.EVT_WEBVIEW_SCRIPT_RESULT, self.on_script_result)
        self.web.Bind(wx.html2.EVT_WEBVIEW_ERROR, lambda e: print(f"web: load error {e.GetString()} {e.GetURL()}"))
        self.web.Bind(wx.html2.EVT_WEBVIEW_LOADED, self.on_loaded)
        print(f"web: creating ({'Edge' if backend == wx.html2.WebViewBackendEdge else 'default'} backend, "
              f"data {os.environ.get('WEBVIEW2_USER_DATA_FOLDER', '-')})")
        s.Add(self.web, 1, wx.EXPAND)
        self.Layout()
        self.web.LoadURL(_uri(self.shell))
        wx.CallLater(15000, self.check_alive, self.seq, True)

    # ------------------------------------------------------------- to the page
    def run(self, js):
        if self.web is None or not self.ready:
            return
        try:
            self.web.RunScriptAsync(js)
        except AttributeError:                   # older wxPython
            self.web.RunScript(js)

    def set_content(self, page, mode="keep", anchor=None, nicktips=None, restore_top=None):
        """mode: bottom (go to the end and stay there), anchor (that <a name> at the top)
        or keep (same scroll position, or restore_top if given)."""
        self.seq += 1
        data = dict(html=page, mode=mode, anchor=anchor, vars=self.css_vars, nicktips=nicktips or {},
                    seq=self.seq)
        if restore_top is not None:
            data["restore_top"] = restore_top
        self.last = dict(data, mode="bottom" if self.at_bottom else "keep")
        if not self.ready:
            self.queued = data
            return
        self.run(f"setContent({json.dumps(data)})")
        self.last.pop("restore_top", None)
        wx.CallLater(6000, self.check_alive, self.seq)

    def check_alive(self, seq, loading=False):
        """Watchdog: the page has not confirmed content `seq` (or never got ready). Then its
        browser process is gone (crash, or a WebView2 process shared with another program
        that closed): make a new webview and show the last content again."""
        if not self or self.web is None:
            return
        if (self.ready if loading else self.shown_seq >= seq):
            return
        if self.restarts >= 5:
            if self.restarts == 5:
                print("web: the message window keeps failing; not restarting it any more")
                self.restarts += 1
            return
        try:
            state = f"url={self.web.GetCurrentURL()!r} busy={self.web.IsBusy()}"
        except Exception as e:                   # noqa: BLE001
            state = f"state unknown: {e}"
        print(f"web: no answer from the page ({state})")
        self.restarts += 1
        if self.last:                            # the new page: same place as the old one
            self.last["restore_top"] = None if self.at_bottom else self.top
        print(f"web: page not responding ({'loading' if loading else 'content ' + str(seq)}); recreating it")
        self.create_web()

    def set_header(self, page):
        """The chat header above the messages (render.render_header); "" = none."""
        self.header_html = page
        self.run(f"setHeader({json.dumps(dict(html=page, vars=self.css_vars))})")

    def SetStandardFonts(self, size, face, mono=None):
        self.css_vars["--size"] = f"{size}pt"
        self.css_vars["--face"] = f"'{face}', sans-serif" if face else "sans-serif"

    def set_scheme(self, s):
        self.css_vars.update({"--bar": s["header_bg"], "--sep": s["sep"], "--tab": s["tab"],
                              "--att": s["attention"], "--bg": s["bg"], "--hbg": s["header_bg"], "--hlab": s["header_lab"], "--fg": s["fg"], "--link": s["link"],
                              "--cs": "dark" if s["dark"] else "light",
                              "--hov": mix(s["bg"], s["link"], 0.10 if s["dark"] else 0.05),
                              "--chipmine": mix(s["bg"], s["link"], 0.25 if s["dark"] else 0.16),
                              "--qbg": s["nickcol"], "--info": s["info"], "--join": s["join"], "--act": s["activity"],
                              "--quote": s["quote"], "--sel": mix(s["bg"], s["link"], 0.35 if s["dark"] else 0.25)})
        self.SetBackgroundColour(s["bg"])

    def ScrollPages(self, n):
        self.run(f"scrollPages({int(n)})")

    def scroll_bottom(self):
        self.run("stick = true; toBottom();")

    def SelectAll(self):
        self.run("selectAll()")

    def SelectionToText(self):
        return self.selection

    def SetDropTarget(self, target):
        self.dropper = target                    # files dropped on the page: see on_navigating

    # ------------------------------------------------------------ from the page
    def on_loaded(self, e):
        if not self.ready:
            print(f"web: page loaded, waiting for its script ({e.GetURL()})")

    def on_script_result(self, e):
        if e.IsError():
            print(f"web: script failed: {e.GetString()[:300]}")

    def on_navigating(self, e):
        url = e.GetURL()
        if url.split("?")[0] == _uri(self.shell) or url.startswith(("about:", "data:")):
            return
        e.Veto()
        if url.startswith("file:") and getattr(self, "dropper", None):     # file dropped on the page
            path = os.path.normpath(wx.FileSystem.URLToFileName(url).GetFullPath())
            if os.path.exists(path):
                self.dropper.OnDropFiles(0, 0, [path])
                return
        wx.CallAfter(self.frame.on_link, url)

    def on_new_window(self, e):
        wx.CallAfter(self.frame.on_link, e.GetURL())

    def on_message(self, e):
        try:
            msg = json.loads(e.GetString())
        except ValueError:
            return
        t, f = msg.get("t"), self.frame
        if t == "ready":
            if self.ready:
                print("web: page loaded again")
            self.ready = True
            if self.header_html:
                self.set_header(self.header_html)
            data, self.queued = self.queued or self.last, None
            if data:
                self.run(f"setContent({json.dumps(data)})")
                wx.CallLater(6000, self.check_alive, data.get("seq", 0))
        elif t == "shown":
            self.shown_seq = max(self.shown_seq, int(msg.get("seq") or 0))
            self.restarts = 0
        elif t == "jserr":
            print(f"web: script error: {msg.get('msg')} (line {msg.get('line')}) {msg.get('stack') or ''}".rstrip())
        elif t == "link":
            href = msg.get("href") or ""
            if href.startswith("bar:"):
                kind, _sep, rest = href[4:].partition(":")
                wx.CallAfter(f.hover_react, rest) if kind == "react" else wx.CallAfter(f.hover_action, kind)
            else:
                wx.CallAfter(f.on_link, href)
        elif t == "hover":
            wx.CallAfter(f.on_web_hover, msg.get("href"))
        elif t == "menu":
            wx.CallAfter(f.on_web_menu, msg.get("href"), msg.get("sel") or "")
        elif t == "nick":
            m = f.nick_target(msg.get("href"))
            if m is not None:
                wx.CallAfter(f.user_private_id, m.sender_id)
        elif t == "scroll":
            self.top, self.client_h, self.scroll_h = msg["top"], msg["ch"], msg["sh"]
            self.at_bottom = bool(msg["bottom"])
            if self.last:
                self.last["mode"] = "bottom" if self.at_bottom else "keep"
            wx.CallAfter(f.on_web_scroll)
        elif t == "sel":
            self.selection = msg.get("text") or ""
        elif t == "focus":
            wx.CallAfter(f.input.SetFocus)
        elif t == "wheel":
            wx.CallAfter(f.on_web_wheel, msg["mod"], int(msg["steps"]))
        elif t == "key":
            wx.CallAfter(self.forward_key, msg)

    def forward_key(self, msg):
        """A key pressed in the page: to the input line (typing) or to the menus (Ctrl+…)."""
        f = self.frame
        f.input.SetFocus()
        key = msg.get("key") or ""
        if key == "Escape":
            return
        if len(key) == 1 and not (msg.get("ctrl") or msg.get("alt")):
            f.input.WriteText(key)
            return
        code = int(msg.get("code") or 0)
        if 112 <= code <= 123:                    # F1…F12
            code = wx.WXK_F1 + code - 112
        else:
            code = {8: wx.WXK_BACK, 9: wx.WXK_TAB, 13: wx.WXK_RETURN, 33: wx.WXK_PAGEUP,
                    34: wx.WXK_PAGEDOWN, 35: wx.WXK_END, 36: wx.WXK_HOME, 37: wx.WXK_LEFT,
                    38: wx.WXK_UP, 39: wx.WXK_RIGHT, 40: wx.WXK_DOWN, 45: wx.WXK_INSERT,
                    46: wx.WXK_DELETE}.get(code, code)
        if not code:
            return
        mods = ((wx.MOD_CONTROL if msg.get("ctrl") else 0) | (wx.MOD_SHIFT if msg.get("shift") else 0)
                | (wx.MOD_ALT if msg.get("alt") else 0))
        wx.CallAfter(wx.UIActionSimulator().Char, code, mods)
