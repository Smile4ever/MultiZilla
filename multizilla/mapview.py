"""Friends map: contacts with an address on an OpenStreetMap map (Leaflet in WebView2).

The page comes from a tiny web server on 127.0.0.1, so that the map tiles of
openstreetmap.org get a valid Referer (required by their usage policy)."""
import functools
import html
import http.server
import json
import os
import threading

import wx
from wx.lib.buttons import GenButton

from .osutil import CSS_FONTS
from .i18n import _

WEBDIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "web")

PAGE = """<!doctype html><html><head><meta charset="utf-8">
<link rel="stylesheet" href="/leaflet/leaflet.css">
<script src="/leaflet/leaflet.js"></script>
<style>
html,body,#map{margin:0;height:100%;font:13px {CSS}}
.leaflet-popup-content{margin:10px 12px;line-height:1.45}
.leaflet-popup-content b{font-size:14px}
.leaflet-popup-content .addr{color:#555}
.leaflet-popup-content a{cursor:pointer}
</style></head><body><div id="map"></div><script>
const map = L.map('map', {zoomControl: true}).setView([50.85, 4.35], 7);
L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', {
  maxZoom: 19,
  attribution: '&copy; ' + @@OSM@@
}).addTo(map);
const layer = L.layerGroup().addTo(map);
const marks = {};
function esc(s) { const d = document.createElement('div'); d.textContent = s || ''; return d.innerHTML; }
function setPoints(pts, fit) {
  layer.clearLayers();
  const b = [];
  for (const p of pts) {
    const tg = p.people.some(x => x.chat);
    const m = L.circleMarker([p.lat, p.lon], {radius: p.people.length > 1 ? 10 : 8, color: '#fff', weight: 2,
      fillColor: tg ? '#3a6ad0' : '#8a8f98', fillOpacity: 0.95}).addTo(layer);
    m.bindTooltip(esc(p.people.map(x => x.name).join(', ')));
    m.bindPopup(p.people.map(x =>
      '<b>' + esc(x.name) + '</b>' + (x.label ? ' <small>(' + esc(x.label) + ')</small>' : '') +
      '<br><span class="addr">' + esc(x.address).replace(/\\n/g, '<br>') + '</span>' +
      (x.phone ? '<br>' + esc(x.phone) : '') +
      (x.birthday ? '<br>' + @@BIRTHDAY@@ + ' ' + esc(x.birthday) : '') +
      (x.chat ? '<br><a data-chat="' + x.chat + '">' + @@OPEN@@ + '</a>' : '')).join('<hr>'));
    for (const x of p.people) if (x.chat) marks[x.chat] = m;
    b.push([p.lat, p.lon]);
  }
  if (fit && b.length) map.fitBounds(b, {padding: [40, 40], maxZoom: 13});
}
function focusChat(id) {
  const m = marks[id];
  if (m) { map.setView(m.getLatLng(), Math.max(map.getZoom(), 14)); m.openPopup(); }
}
document.addEventListener('click', e => {
  const a = e.target.closest('a[data-chat]');
  if (a) { e.preventDefault(); try { window.tz.postMessage('chat:' + a.dataset.chat); } catch (x) {} }
});
try { window.tz.postMessage('ready'); } catch (x) {}
</script></body></html>"""
PAGE = PAGE.replace("{CSS}", CSS_FONTS)


def page():
    """The map page in the chosen language."""
    osm = '<a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a>'
    return (PAGE.replace("@@OSM@@", json.dumps(_("{osm} contributors").format(osm=osm)))
            .replace("@@BIRTHDAY@@", json.dumps(html.escape(_("Birthday:"))))
            .replace("@@OPEN@@", json.dumps(html.escape(_("Open chat")))))


class _Handler(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path.split("?")[0] in ("/", "/map.html"):
            data = page().encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        elif self.path.startswith("/leaflet/"):
            super().do_GET()
        else:
            self.send_error(404)

    def log_message(self, *args):
        pass


_server = None


def server_url():
    """Starts the local server (once), only reachable from this computer."""
    global _server
    if _server is None:
        handler = functools.partial(_Handler, directory=WEBDIR)
        _server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        threading.Thread(target=_server.serve_forever, name="kaartserver", daemon=True).start()
    return f"http://127.0.0.1:{_server.server_address[1]}/map.html"


class MapPanel(wx.Panel):
    def __init__(self, parent, frame):
        super().__init__(parent)
        self.frame = frame
        self.web = None
        self.ready = False
        self.pending = None           # (points, zoom) while the page loads
        self.pending_focus = None
        self.bar = wx.Panel(self)
        self.title = wx.StaticText(self.bar, label=_("Friends map"))
        tf = self.title.GetFont()
        tf.MakeBold()
        self.title.SetFont(tf)
        self.only_tg = wx.CheckBox(self.bar, label=_("Only Telegram friends"))
        self.only_tg.SetValue(frame.cfg["map_only_telegram"])
        self.only_tg.Bind(wx.EVT_CHECKBOX, lambda e: frame.map_filter_changed(e.IsChecked()))
        self.status = wx.StaticText(self.bar, label="", style=wx.ST_ELLIPSIZE_END)
        self.buttons = []

        def btn(label, tip, fn, w=None):
            size = frame.FromDIP(wx.Size(w, 26)) if w else wx.DefaultSize
            b = GenButton(self.bar, label=label, size=size, style=wx.BORDER_NONE)
            b.SetBezelWidth(1)
            b.SetUseFocusIndicator(False)
            b.SetToolTip(tip)
            b.Bind(wx.EVT_BUTTON, lambda e: fn())
            self.buttons.append(b)
            return b
        imp = btn(_("Import contacts…"), _("Import Google Contacts (CSV or vCard export)"),
                  frame.import_contacts)
        close = btn("✕", _("Close (Esc)"), frame.close_viewer, 30)
        bs = wx.BoxSizer(wx.HORIZONTAL)
        bs.Add(self.title, 0, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, frame.FromDIP(8))
        bs.Add(self.only_tg, 0, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, frame.FromDIP(16))
        bs.Add(self.status, 1, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, frame.FromDIP(16))
        for b in (imp, close):
            bs.Add(b, 0, wx.ALL, frame.FromDIP(2))
        self.bar.SetSizer(bs)
        self.body = wx.BoxSizer(wx.VERTICAL)
        self.placeholder = wx.StaticText(self, label="")
        self.body.Add(self.placeholder, 1, wx.EXPAND | wx.ALL, frame.FromDIP(12))
        s = wx.BoxSizer(wx.VERTICAL)
        s.Add(self.bar, 0, wx.EXPAND)
        s.Add(self.body, 1, wx.EXPAND)
        self.SetSizer(s)

    def apply_scheme(self, s):
        self.bar.SetBackgroundColour(s["header_bg"])
        for w in (self.title, self.status, self.only_tg):
            w.SetForegroundColour(s["header_lab"])
        self.SetBackgroundColour(s["bg"])
        for b in self.buttons:
            b.SetBackgroundColour(s["tab"])
            b.SetForegroundColour(s["tab_fg"])
            b.Refresh()

    def ensure_web(self):
        if self.web is not None:
            return True
        import wx.html2
        backend = (wx.html2.WebViewBackendEdge
                   if wx.html2.WebView.IsBackendAvailable(wx.html2.WebViewBackendEdge)
                   else wx.html2.WebViewBackendDefault)
        try:
            self.web = wx.html2.WebView.New(self, backend=backend)
            self.web.AddScriptMessageHandler("tz")
        except Exception as e:      # no WebView2 runtime
            self.web = None
            self.placeholder.SetLabel(_("The map is not available ({error}).").format(error=e))
            return False
        self.web.Bind(wx.html2.EVT_WEBVIEW_SCRIPT_MESSAGE_RECEIVED, self.on_script_message)
        self.web.Bind(wx.html2.EVT_WEBVIEW_NEWWINDOW, self.on_new_window)
        self.web.Bind(wx.html2.EVT_WEBVIEW_NAVIGATING, self.on_navigating)
        self.body.Clear(delete_windows=True)
        self.placeholder = None
        self.body.Add(self.web, 1, wx.EXPAND)
        self.Layout()
        self.web.LoadURL(server_url())
        return True

    def on_new_window(self, e):           # e.g. a link to openstreetmap.org/copyright
        import webbrowser
        webbrowser.open(e.GetURL())

    def on_navigating(self, e):           # external links: open them in the normal browser
        url = e.GetURL()
        if not url.startswith("http://127.0.0.1:") and url.startswith(("http:", "https:")):
            e.Veto()
            import webbrowser
            webbrowser.open(url)

    def on_script_message(self, e):
        msg = e.GetString()
        if msg == "ready":
            self.ready = True
            if self.pending:
                self.set_points(*self.pending)
            if self.pending_focus:
                self.focus_chat(self.pending_focus)
        elif msg.startswith("chat:"):
            wx.CallAfter(self.frame.open_chat_by_id, int(msg[5:]))

    def set_points(self, points, fit=False):
        if not self.ensure_web():
            return
        if not self.ready:
            self.pending = (points, fit or (self.pending[1] if self.pending else False))
            return
        self.pending = None
        self.web.RunScript(f"setPoints({json.dumps(points, ensure_ascii=False)}, {'true' if fit else 'false'})")

    def focus_chat(self, chat_id):
        if not self.ready:
            self.pending_focus = chat_id
            return
        self.pending_focus = None
        self.web.RunScript(f"focusChat({int(chat_id)})")

    def set_status(self, text):
        self.status.SetLabel(text)
