"""Media sidebar on the right: images, videos and PDFs in an Edge WebView2."""
import html
import json
import os
import pathlib
import time

import wx
from wx.lib.buttons import GenButton

from .config import CACHEDIR
from .mediautil import duration_str, size_str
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


# The webview gets the keys itself (not the main window): Esc closes, ← and → browse,
# also with a video (as in Telegram; the player's own seeking with arrows is skipped).
KEYS_JS = """
if (!window.__mzKeys) {
  window.__mzKeys = true;
  document.addEventListener('keydown', e => {
    const send = m => { try { window.tz.postMessage(m); } catch (x) {} };
    if (document.fullscreenElement) return;        // Esc leaves full screen first
    if (e.key === 'Escape') { e.preventDefault(); send('close'); }
    else if ((e.key === 'ArrowLeft' || e.key === 'ArrowRight') && !e.altKey && !e.ctrlKey
             && !e.shiftKey && !e.metaKey) {
      e.preventDefault(); e.stopPropagation();
      send(e.key === 'ArrowLeft' ? 'prev' : 'next');
    }
  }, true);
}"""
KEYS_TAG = f"<script>{KEYS_JS}</script>"


# While a file downloads: the preview (blurred) behind a card with progress, size, speed and
# time left. prog() is called from MediaPanel.progress; with a streaming video only the small
# pill at the top shows (the video already plays).
LOAD_CSS = """<style>
#bg{position:fixed;inset:-40px;background:center/cover no-repeat;filter:blur(22px) brightness(.45);transform:scale(1.1)}
#card{position:relative;width:min(340px,80%);padding:22px 24px;border-radius:14px;background:#000a;color:#eee;
 box-shadow:0 8px 30px #0008;text-align:center;-webkit-user-select:none;user-select:none}
#card .t{font-size:15px;font-weight:600;margin:12px 0 14px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.track{height:6px;border-radius:3px;background:#ffffff26;overflow:hidden}
.track i{display:block;height:100%;width:0;border-radius:3px;background:#4ea1ff;transition:width .25s linear}
.track.wait i{width:30%;animation:slide 1.2s ease-in-out infinite}
@keyframes slide{from{transform:translateX(-100%)}to{transform:translateX(340%)}}
#pt{margin-top:10px;font-size:13px;color:#bbb;font-variant-numeric:tabular-nums;min-height:1.3em}
.spin{width:34px;height:34px;margin:0 auto;border-radius:50%;border:3px solid #ffffff2e;border-top-color:#4ea1ff;
 animation:spin .9s linear infinite}
@keyframes spin{to{transform:rotate(360deg)}}
#dl{position:fixed;top:10px;right:12px;display:flex;align-items:center;gap:8px;padding:5px 12px;border-radius:14px;
 background:#000b;color:#ddd;font-size:12px;font-variant-numeric:tabular-nums;transition:opacity .4s;pointer-events:none}
#dl .track{width:90px;height:4px}
#dl.done{opacity:0}
</style>
<script>
function prog(d, t, text) {
  for (const tr of document.querySelectorAll('.track')) {
    tr.classList.remove('wait');
    tr.firstElementChild.style.width = (t ? Math.min(100, d * 100 / t) : 0) + '%';
  }
  for (const el of document.querySelectorAll('.ptext')) el.textContent = text;
  const dl = document.getElementById('dl');
  if (dl && t && d >= t) dl.classList.add('done');
}
</script>"""


class MediaPanel(wx.Panel):
    def __init__(self, parent, frame):
        super().__init__(parent)
        self.frame = frame
        self.web = None
        self.path = None
        self.streaming = False        # the video plays from streamer.py while it downloads
        self.stream_failed = False    # … but the player could not: show it when the download is done
        self.load_args = (None, None)  # (preview, size) of what loading() shows
        self.rate = None              # download speed (bytes/s, smoothed) and its last sample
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
        # autoplay with sound and the web engine's data folder: see webout.setup_webview_env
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

    def loading(self, title, thumb=None, size=None, stream=None):
        """The file is still downloading. stream: URL at which the video can already play
        (streamer.py); otherwise a card with the progress, over the blurred preview."""
        self.title.SetLabel(title)
        self.title.SetToolTip(title)
        self.path = None
        self.streaming, self.stream_failed = bool(stream), False
        self.rate = None
        self.load_args = (thumb, size)
        if not self.ensure_web():
            return
        start = html.escape(_("{done} of {total}").format(done="0 B", total=size_str(size))
                            if size else _("Starting download…"))
        poster = f' poster="{html.escape(uri(thumb))}"' if thumb and os.path.exists(thumb) else ""
        if stream:
            self._page(f'<video id="v" src="{html.escape(stream)}"{poster} controls autoplay></video>'
                       f'<div id="dl" title=""><span>⬇</span><span class="track wait"><i></i></span>'
                       f'<span class="ptext"></span></div>' + LOAD_CSS + video_js() + KEYS_TAG)
            return
        bg = f'<div id="bg" style="background-image:url(&quot;{html.escape(uri(thumb))}&quot;)"></div>' if poster else ""
        self._page(f'{bg}<div id="card"><div class="spin"></div><div class="t">{html.escape(_("Downloading…"))}</div>'
                   f'<div class="track wait"><i></i></div><div id="pt" class="ptext">{start}</div></div>'
                   + LOAD_CSS + KEYS_TAG)

    def progress(self, done, total):
        """Download progress of what is loading: bar, MB, speed and time left."""
        if self.web is None or self.path:
            return
        now = time.monotonic()
        if self.rate is None:
            self.rate = [0.0, done, now]
        else:
            speed, last, at = self.rate
            if now > at and done >= last:
                inst = (done - last) / (now - at)
                speed = inst if not speed else 0.7 * speed + 0.3 * inst
            self.rate = [speed, done, now]
        speed = self.rate[0]
        parts = [_("{done} of {total}").format(done=size_str(done) or "0 B", total=size_str(total))]
        if speed > 0:
            parts.append(_("{speed}/s").format(speed=size_str(speed)))
            if total > done:
                parts.append(_("{time} left").format(time=duration_str((total - done) / speed + 0.5)))
        text = f"{done * 100 // max(total, 1)} %  ·  " + "  ·  ".join(parts)
        if self.streaming and not self.stream_failed:
            text = f"{done * 100 // max(total, 1)} %"
        try:
            self.web.RunScriptAsync(f"prog({done},{total},{json.dumps(text)})")
        except Exception:
            pass

    def downloaded(self, path, title, gif=False):
        """The download that loading() waited for is done."""
        if self.streaming and not self.stream_failed:
            self.path = path                    # keeps playing; External and Save… now work
            self.title.SetToolTip(path)
            try:
                self.web.RunScriptAsync("prog(1,1,'')")
            except Exception:
                pass
        else:
            self.show(path, title, gif)

    def show(self, path, title, gif=False):
        self.title.SetLabel(title)
        self.title.SetToolTip(path)
        self.path = path
        self.streaming = False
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
        elif e.GetString() == "video-error" and self.streaming and not self.path:
            self.stream_failed = True           # can't stream it: wait for the whole file
            self.loading(self.title.GetLabel(), *self.load_args)
            self.stream_failed = True
        elif e.GetString() == "video-error" and self.path:
            self.frame.SetStatusText(_("This video format doesn't play in MultiZilla; opened in your default player."), 0)
            open_path(self.path)

    def focus(self):
        """Keys to the page (← → Esc), otherwise to the panel (the main window handles them)."""
        (self.web or self).SetFocus()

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
