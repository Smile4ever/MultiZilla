"""Media sidebar on the right: images, videos and PDFs in an Edge WebView2."""
import html
import json
import os
import pathlib
import time

import wx
from wx.lib.buttons import GenButton

from .config import CACHEDIR
from .osutil import CSS_FONTS, open_path
from .i18n import _

IMAGE_EXT = (".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp")
VIDEO_EXT = (".mp4", ".webm", ".mov", ".m4v", ".mkv", ".ogv")
PDF_EXT = (".pdf",)


def kind_of(name):
    ext = os.path.splitext(name or "")[1].lower()
    if ext in IMAGE_EXT:
        return "image"
    if ext in VIDEO_EXT:
        return "video"
    if ext in PDF_EXT:
        return "pdf"
    return None


def uri(path):
    return pathlib.Path(os.path.abspath(path)).as_uri()


PAGE = """<!doctype html><html><head><meta charset="utf-8"><style>
html,body{{margin:0;height:100%;background:{bg};color:#aaa;font:14px 'Segoe UI',sans-serif}}
body{{display:flex;align-items:center;justify-content:center;overflow:auto}}
img,video{{max-width:100%;max-height:100%;object-fit:contain;outline:none}}
body.full{{display:block}} body.full img{{max-width:none;max-height:none}}
img{{cursor:pointer}}
</style></head><body>{body}</body></html>"""
PAGE = PAGE.replace("'Segoe UI',sans-serif", CSS_FONTS)


# Force playback: if it fails with sound (autoplay policy), then muted + a button for sound.
# If the player can't handle the format (e.g. HEVC), the page reports that to MultiZilla.
VIDEO_JS = """
<div id="snd" style="display:none;position:fixed;top:12px;left:50%;transform:translateX(-50%);
 background:#000c;color:#fff;padding:8px 16px;border-radius:18px;cursor:pointer;font-size:15px">
 @@SOUND@@</div>
<script>
const v = document.getElementById('v'), s = document.getElementById('snd');
function go() {
  if (!v.paused) return;
  const p = v.play();
  if (p) p.catch(() => { v.muted = true; v.play(); s.style.display = 'block'; });
}
v.addEventListener('loadeddata', go);
go();
s.onclick = () => { v.muted = false; s.style.display = 'none'; };
v.addEventListener('volumechange', () => { if (!v.muted) s.style.display = 'none'; });
v.addEventListener('error', () => {
  try { window.tz.postMessage('video-error'); } catch (e) {}
  document.body.innerHTML = '<p>' + @@NOPLAY@@ + '</p>';
});
</script>"""


def video_js():
    return VIDEO_JS.replace("@@SOUND@@", html.escape(_("🔇 Click for sound"))).replace(
        "@@NOPLAY@@", json.dumps(html.escape(_("The built-in player can't play this video format;\n"
                                               "it will be opened in your default player.")).replace("\n", "<br>")))


# One click (on the image or next to it) closes the viewer; double-click toggles between fit and 100%.
IMAGE_JS = """
<script>
let t = null;
document.addEventListener('click', e => {
  if (e.detail > 1) return;
  t = setTimeout(() => { try { window.tz.postMessage('close'); } catch (x) {} }, 250);
});
document.addEventListener('dblclick', () => {
  clearTimeout(t);
  document.body.classList.toggle('full');
});
</script>"""


# The webview gets the keys itself (not the main window): Esc closes, ← and → browse.
# With a video ← and → stay with the player (seeking).
KEYS_JS = """
if (!window.__mzKeys) {
  window.__mzKeys = true;
  document.addEventListener('keydown', e => {
    const send = m => { try { window.tz.postMessage(m); } catch (x) {} };
    if (document.fullscreenElement) return;        // Esc leaves full screen first
    if (e.key === 'Escape') { e.preventDefault(); send('close'); }
    else if (!document.querySelector('video') && e.key === 'ArrowLeft') send('prev');
    else if (!document.querySelector('video') && e.key === 'ArrowRight') send('next');
  }, true);
}"""
KEYS_TAG = f"<script>{KEYS_JS}</script>"


class MediaPanel(wx.Panel):
    def __init__(self, parent, frame):
        super().__init__(parent)
        self.frame = frame
        self.web = None
        self.path = None
        self.bar = wx.Panel(self)
        self.title = wx.StaticText(self.bar, style=wx.ST_ELLIPSIZE_END)
        tf = self.title.GetFont()
        tf.MakeBold()
        self.title.SetFont(tf)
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
        self.prev_btn = btn("◀", _("Previous image/video in this chat"), lambda: frame.viewer_step(-1), 30)
        self.next_btn = btn("▶", _("Next image/video in this chat"), lambda: frame.viewer_step(1), 30)
        ext = btn(_("External"), _("Open with the default program"), self.open_external)
        save = btn(_("Save…"), _("Save file as…"), self.save_as)
        close = btn("✕", _("Close (Esc)"), frame.close_viewer, 30)
        bs = wx.BoxSizer(wx.HORIZONTAL)
        bs.Add(self.title, 1, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, frame.FromDIP(8))
        for b in (self.prev_btn, self.next_btn, ext, save, close):
            bs.Add(b, 0, wx.ALL, frame.FromDIP(2))
        self.bar.SetSizer(bs)
        self.body = wx.BoxSizer(wx.VERTICAL)
        self.placeholder = wx.StaticText(self, label="")
        self.body.Add(self.placeholder, 1, wx.EXPAND | wx.ALL, frame.FromDIP(12))
        s = wx.BoxSizer(wx.VERTICAL)
        s.Add(self.bar, 0, wx.EXPAND)
        s.Add(self.body, 1, wx.EXPAND)
        self.SetSizer(s)

    # ---------------------------------------------------------------- web
    def ensure_web(self):
        if self.web is not None:
            return True
        # start videos with sound right away (the click happens in the chat, not in the webview)
        args = os.environ.get("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "")
        if "autoplay-policy" not in args:
            os.environ["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = (args + " --autoplay-policy=no-user-gesture-required").strip()
        import wx.html2
        backend = (wx.html2.WebViewBackendEdge
                   if wx.html2.WebView.IsBackendAvailable(wx.html2.WebViewBackendEdge)
                   else wx.html2.WebViewBackendDefault)
        try:
            self.web = wx.html2.WebView.New(self, backend=backend)
        except Exception as e:      # no WebView2 runtime
            self.placeholder.SetLabel(_("The built-in viewer is not available ({error}).\n"
                                        "Use ‘External’ to open the file.").format(error=e))
            return False
        self.web.EnableContextMenu(True)
        try:      # page → Python: video format not supported, close, previous/next
            self.web.AddScriptMessageHandler("tz")
            self.web.Bind(wx.html2.EVT_WEBVIEW_SCRIPT_MESSAGE_RECEIVED, self.on_script_message)
            self.web.AddUserScript(KEYS_JS)          # also in PDFs and other pages
        except Exception:
            pass
        self.body.Clear(delete_windows=True)
        self.placeholder = None
        self.body.Add(self.web, 1, wx.EXPAND)
        self.Layout()
        return True

    def _page(self, body):
        s = self.frame.scheme
        bg = "#111" if s["dark"] else "#2b2b2b"
        path = os.path.join(CACHEDIR, "viewer.html")
        with open(path, "w", encoding="utf-8") as f:
            f.write(PAGE.format(bg=bg, body=body))
        self.web.LoadURL(uri(path) + f"?t={time.time()}")

    def apply_scheme(self, s):
        self.bar.SetBackgroundColour(s["header_bg"])
        self.title.SetForegroundColour(s["header_lab"])
        self.SetBackgroundColour(s["bg"])
        for b in self.buttons:
            b.SetBackgroundColour(s["tab"])
            b.SetForegroundColour(s["tab_fg"])
            b.Refresh()

    # ------------------------------------------------------------ showing
    def set_nav(self, has_prev, has_next):
        self.prev_btn.Enable(has_prev)
        self.next_btn.Enable(has_next)

    def loading(self, title):
        self.title.SetLabel(title)
        self.path = None
        if self.ensure_web():
            self._page("<p>" + html.escape(_("Loading…")) + "</p>")

    def show(self, path, title, gif=False):
        self.title.SetLabel(title)
        self.title.SetToolTip(path)
        self.path = path
        if not self.ensure_web():
            return
        kind = kind_of(path)
        src = html.escape(uri(path))
        if kind == "pdf":
            self.web.LoadURL(uri(path))
        elif kind == "video":
            loop = " loop muted" if gif else ""
            self._page(f'<video id="v" src="{src}" controls autoplay{loop}></video>' + video_js() + KEYS_TAG)
        else:
            self._page(f'<img src="{src}" title="{html.escape(_("Click to close · double-click for 100%"))}">' + IMAGE_JS + KEYS_TAG)

    def on_script_message(self, e):
        if e.GetString() == "close":
            wx.CallAfter(self.frame.close_viewer)
        elif e.GetString() in ("prev", "next"):
            wx.CallAfter(self.frame.viewer_step, -1 if e.GetString() == "prev" else 1)
        elif e.GetString() == "video-error" and self.path:
            self.frame.SetStatusText(_("This video format doesn't play in MultiZilla; opened in your default player."), 0)
            open_path(self.path)

    def stop(self):
        if self.web is not None:
            self.web.LoadURL("about:blank")     # video stops at once

    def open_external(self):
        if self.path and os.path.exists(self.path):
            open_path(self.path)

    def save_as(self):
        if not (self.path and os.path.exists(self.path)):
            return
        with wx.FileDialog(self, _("Save as"), defaultFile=os.path.basename(self.path),
                           style=wx.FD_SAVE | wx.FD_OVERWRITE_PROMPT) as dlg:
            if dlg.ShowModal() == wx.ID_OK:
                import shutil
                shutil.copyfile(self.path, dlg.GetPath())
                self.frame.SetStatusText(_("Saved: {path}").format(path=dlg.GetPath()), 0)
