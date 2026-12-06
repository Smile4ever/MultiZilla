"""Extra dialogs: profile, new group or channel, privacy, emoji/stickers/GIFs."""
import html
import json
import os
import pathlib
import time

import wx

from .config import APP, CACHEDIR
from .i18n import _, N_, ngettext


def _grid(parent, rows):
    grid = wx.FlexGridSizer(len(rows), 2, 6, 8)
    grid.AddGrowableCol(1)
    for label, ctrl in rows:
        grid.Add(wx.StaticText(parent, label=label), 0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(ctrl, 1, wx.EXPAND)
    return grid


class ProfileDialog(wx.Dialog):
    """Change name, username, bio and profile photo."""

    def __init__(self, parent, first, last, username, bio):
        super().__init__(parent, title=_("{app} – edit profile").format(app=APP), style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self.photo = None                       # None = don't change, "" = remove, path = new photo
        self.first = wx.TextCtrl(self, value=first)
        self.last = wx.TextCtrl(self, value=last)
        self.username = wx.TextCtrl(self, value=username)
        self.username.SetHint(_("without @, at least 5 characters (empty = none)"))
        self.bio = wx.TextCtrl(self, value=bio)
        self.bio.SetMaxLength(70)
        self.bio.SetHint(_("at most 70 characters"))
        self.photo_lab = wx.StaticText(self, label=_("unchanged"))
        pick = wx.Button(self, label=_("&Choose…"))
        drop = wx.Button(self, label=_("&Remove"))
        pick.Bind(wx.EVT_BUTTON, self.on_pick)
        drop.Bind(wx.EVT_BUTTON, self.on_drop)
        prow = wx.BoxSizer(wx.HORIZONTAL)
        prow.Add(self.photo_lab, 1, wx.ALIGN_CENTER_VERTICAL)
        prow.Add(pick, 0, wx.LEFT, 6)
        prow.Add(drop, 0, wx.LEFT, 6)
        grid = _grid(self, [(_("&First name:"), self.first), (_("&Last name:"), self.last),
                            (_("&Username:"), self.username), (_("&Bio:"), self.bio)])
        grid.Add(wx.StaticText(self, label=_("Profile photo:")), 0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(prow, 1, wx.EXPAND)
        note = wx.StaticText(self, label=_("Everyone who can see your profile sees these details."))
        note.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
        s = wx.BoxSizer(wx.VERTICAL)
        s.Add(grid, 0, wx.EXPAND | wx.ALL, 12)
        s.Add(note, 0, wx.LEFT | wx.RIGHT, 12)
        s.Add(self.CreateStdDialogButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 12)
        self.SetSizerAndFit(s)
        self.SetSize(self.FromDIP(wx.Size(460, -1)).width, self.GetSize().height)
        self.Bind(wx.EVT_BUTTON, self.on_ok, id=wx.ID_OK)
        self.CentreOnParent()

    def on_pick(self, _evt):
        with wx.FileDialog(self, _("New profile photo"), wildcard=_("Images") + "|*.jpg;*.jpeg;*.png;*.webp|" + _("All files") + "|*.*",
                           style=wx.FD_OPEN | wx.FD_FILE_MUST_EXIST) as dlg:
            if dlg.ShowModal() == wx.ID_OK:
                self.photo = dlg.GetPath()
                self.photo_lab.SetLabel(dlg.GetFilename())

    def on_drop(self, _evt):
        self.photo = ""
        self.photo_lab.SetLabel(_("will be removed"))

    def on_ok(self, _evt):
        if not self.first.GetValue().strip():
            wx.MessageBox(_("Your first name can't be empty."), APP, wx.ICON_WARNING, self)
            return
        un = self.username.GetValue().strip().lstrip("@")
        if un and (len(un) < 5 or not all(c.isalnum() or c == "_" for c in un)):
            wx.MessageBox(_("A username has at least 5 characters: letters, digits and _."), APP, wx.ICON_WARNING, self)
            return
        self.EndModal(wx.ID_OK)

    def values(self):
        return (self.first.GetValue().strip(), self.last.GetValue().strip(),
                self.username.GetValue().strip().lstrip("@"), self.bio.GetValue().strip(), self.photo)


class PeoplePicker(wx.Dialog):
    """Choose several people from your private chats (new group, add members)."""

    def __init__(self, parent, people, title, with_name=False, kind="group"):
        super().__init__(parent, title=title, size=parent.FromDIP(wx.Size(440, 560)),
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self.people = sorted(people, key=lambda c: c.title.lower())
        self.checked = set()
        s = wx.BoxSizer(wx.VERTICAL)
        self.name = self.about = None
        if with_name:
            self.name = wx.TextCtrl(self)
            self.name.SetHint(_("name of the channel") if kind == "channel" else _("name of the group"))
            self.about = wx.TextCtrl(self)
            self.about.SetHint(_("description (optional)"))
            s.Add(_grid(self, [(_("&Name:"), self.name), (_("&Description:"), self.about)]), 0, wx.EXPAND | wx.ALL, 8)
        self.search = wx.SearchCtrl(self)
        self.search.SetDescriptiveText(_("Search for someone…"))
        self.list = wx.CheckListBox(self)
        self.count = wx.StaticText(self, label="")
        self.search.Bind(wx.EVT_TEXT, lambda e: self.fill())
        self.list.Bind(wx.EVT_CHECKLISTBOX, self.on_check)
        s.Add(self.search, 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        s.Add(self.list, 1, wx.EXPAND | wx.ALL, 8)
        s.Add(self.count, 0, wx.LEFT | wx.RIGHT, 8)
        s.Add(self.CreateStdDialogButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(s)
        self.Bind(wx.EVT_BUTTON, self.on_ok, id=wx.ID_OK)
        self.fill()
        (self.name or self.search).SetFocus()
        self.CentreOnParent()

    def fill(self):
        q = self.search.GetValue().strip().lower()
        self.shown = [c for c in self.people if q in c.title.lower()]
        self.list.Set([c.title for c in self.shown])
        for i, c in enumerate(self.shown):
            self.list.Check(i, c.id in self.checked)
        self.count.SetLabel(_("{n} chosen").format(n=len(self.checked)))

    def on_check(self, e):
        c = self.shown[e.GetInt()]
        (self.checked.add if self.list.IsChecked(e.GetInt()) else self.checked.discard)(c.id)
        self.count.SetLabel(_("{n} chosen").format(n=len(self.checked)))

    def on_ok(self, _evt):
        if self.name is not None and not self.name.GetValue().strip():
            wx.MessageBox(_("Enter a name."), APP, wx.ICON_WARNING, self)
            return
        self.EndModal(wx.ID_OK)

    def values(self):
        name = self.name.GetValue().strip() if self.name else ""
        about = self.about.GetValue().strip() if self.about else ""
        return name, about, sorted(self.checked)


PRIVACY_CHOICES = [("all", N_("Everybody")), ("contacts", N_("My contacts")), ("nobody", N_("Nobody"))]


class PrivacyDialog(wx.Dialog):
    """Choose per item who may see or do it. Exceptions are kept."""

    def __init__(self, parent, keys, current):
        super().__init__(parent, title=_("{app} – privacy").format(app=APP), style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self.current = current
        self.ctrls = {}
        rows = []
        for key, label, _cls in keys:
            ch = wx.Choice(self, choices=[_(t) for _v, t in PRIVACY_CHOICES])
            base, extra = current.get(key, ("nobody", 0))
            ch.SetSelection([v for v, _t in PRIVACY_CHOICES].index(base))
            self.ctrls[key] = ch
            text = _(label) + ("  " + ngettext("(+{n} exception)", "(+{n} exceptions)", extra).format(n=extra)
                               if extra else "") + ":"
            rows.append((text, ch))
        note = wx.StaticText(self, label=_("Exceptions for certain people or groups are changed in the "
                                           "Telegram app; MultiZilla leaves them as they are."))
        note.Wrap(self.FromDIP(420))
        note.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
        s = wx.BoxSizer(wx.VERTICAL)
        s.Add(_grid(self, rows), 0, wx.EXPAND | wx.ALL, 12)
        s.Add(note, 0, wx.LEFT | wx.RIGHT, 12)
        s.Add(self.CreateStdDialogButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 12)
        self.SetSizerAndFit(s)
        self.CentreOnParent()

    def changes(self):
        out = {}
        for key, ch in self.ctrls.items():
            val = PRIVACY_CHOICES[ch.GetSelection()][0]
            if val != self.current.get(key, (None,))[0]:
                out[key] = val
        return out


EMOJI_SETS = [
    (N_("Smileys"), "😀😃😄😁😆😅😂🤣😊😇🙂🙃😉😌😍🥰😘😗😙😚😋😛😝😜🤪🤨🧐🤓😎🥳😏😒😞😔😟😕🙁😣😖😫😩🥺😢😭😤😠😡🤬🤯😳🥵🥶😱😨😰😥😓🤗🤔🤭🤫🤥😶😐😑😬🙄😯😦😧😮😲🥱😴🤤😪😵🤐🥴🤢🤮🤧😷🤒🤕"),
    (N_("Gestures"), "👍👎👌✌🤞🤟🤘🤙👈👉👆👇☝✋🤚🖐🖖👋🤝🙏💪👏🙌👐🤲✍💅🤳"),
    (N_("Hearts"), "❤🧡💛💚💙💜🖤🤍🤎💔❣💕💞💓💗💖💘💝💟"),
    (N_("Animals"), "🐶🐱🐭🐹🐰🦊🐻🐼🐨🐯🦁🐮🐷🐸🐵🐔🐧🐦🐤🦆🦅🦉🐴🦄🐝🐛🦋🐌🐞🐢🐍🐙🐬🐳🐟🦀🐘🦒🐄🐖🐑🐐🐕🐈"),
    (N_("Food"), "🍏🍎🍐🍊🍋🍌🍉🍇🍓🍒🍑🥭🍍🥥🥝🍅🥑🥦🥕🌽🥔🥐🥖🧀🥚🍳🥞🥓🍔🍟🍕🌭🥪🌮🍝🍜🍣🍰🎂🍦🍩🍪🍫🍬☕🍵🍺🍻🥂🍷"),
    (N_("Activities"), "⚽🏀🏈⚾🎾🏐🏉🎱🏓🏸🥅⛳🚴🏊🏃🎮🎲🎯🎳🎸🎹🎺🎻🥁🎤🎧🎬🎨🎉🎊🎁🎈🏆🥇🥈🥉"),
    (N_("Travel"), "🚗🚕🚙🚌🚎🏎🚓🚑🚒🚲🛴🚂✈🚀⛵🚤🏠🏡🏢🏰⛪🌍🌋🏔🏖🌅🌄🌇🌃🌉🌈☀⛅☁🌧⛈❄☃🔥💧🌊"),
    (N_("Symbols"), "✅❌❓❗💯🔔🔕📌📎✏📝📅⏰⌛💡🔑🔒🔓💰💳📞📱💻⌨🖨📷🎥📺📻⚠🚫♻✔➕➖➗✖💤"),
]


def file_uri(path):
    return pathlib.Path(os.path.abspath(path)).as_uri()


GIF_PAGE = """<!doctype html><html><head><meta charset="utf-8"><style>
html,body{margin:0;background:$BG}
html{overflow-y:scroll}
::-webkit-scrollbar{width:12px}
::-webkit-scrollbar-track{background:#8882}
::-webkit-scrollbar-thumb{background:#888a;border-radius:6px;border:2px solid transparent;background-clip:padding-box}
::-webkit-scrollbar-thumb:hover{background:$SEL;background-clip:padding-box}
body{display:flex;flex-wrap:wrap;gap:6px;padding:6px;align-content:flex-start}
.it{height:110px;min-width:80px;max-width:220px;border-radius:6px;overflow:hidden;cursor:pointer;
    background:#8882;outline:2px solid transparent;display:flex;align-items:center;justify-content:center}
.it:hover{outline-color:$SEL}
.it img,.it video{height:110px;max-width:220px;object-fit:cover;display:block}
.it img[src=""]{width:110px}
</style></head><body>$CELLS<script>
const post = m => { try { window.tz.postMessage(m); } catch (x) {} };
const cell = k => document.querySelector('.it[data-k="' + k + '"]');
// only download once the GIF is (almost) in view; out of view: pause (saves the processor)
const want = new IntersectionObserver(es => es.forEach(e => {
  if (e.isIntersecting) { want.unobserve(e.target); post('want:' + e.target.dataset.k); }
}), {rootMargin: '300px'});
const play = new IntersectionObserver(es => es.forEach(e => {
  const v = e.target.querySelector('video');
  if (v) { if (e.isIntersecting) v.play().catch(() => {}); else v.pause(); }
}));
document.querySelectorAll('.it').forEach(d => { want.observe(d); play.observe(d); });
document.addEventListener('click', e => { const d = e.target.closest('.it'); if (d) post('pick:' + d.dataset.k); });
document.addEventListener('keydown', e => { if (e.key === 'Escape') post('close'); });
function setThumb(k, u) { const d = cell(k); const i = d && d.querySelector('img'); if (i) i.src = u; }
function setVideo(k, u) {
  const d = cell(k); if (!d) return;
  if (/[.]gif$/i.test(u)) { const i = document.createElement('img'); i.onload = () => d.replaceChildren(i); i.src = u; return; }
  const v = document.createElement('video');
  v.muted = true; v.loop = true; v.autoplay = true; v.playsInline = true;
  v.addEventListener('loadeddata', () => { d.replaceChildren(v); v.play().catch(() => {}); }, {once: true});
  v.src = u;
}
</script></body></html>"""


class StickerPicker(wx.Dialog):
    """Choose emoji, stickers and GIFs. An emoji goes into the input field and the window closes
    (Shift+click: it stays open for more); a sticker or GIF is sent right away."""
    THUMB = 72

    def __init__(self, frame, start="emoji"):
        super().__init__(frame, title=_("Emoji, stickers and GIFs"), size=frame.FromDIP(wx.Size(640, 460)),
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self.frame = frame
        self.choice = None                    # key of the chosen sticker/GIF
        self.sources = [(f"emoji:{i}", "Emoji · " + _(name)) for i, (name, _chars) in enumerate(EMOJI_SETS)]
        self.list = wx.ListBox(self, choices=[t for _k, t in self.sources], size=self.FromDIP(wx.Size(180, -1)))
        self.grid = wx.ScrolledWindow(self, style=wx.VSCROLL | wx.ALWAYS_SHOW_SB)
        self.grid.SetScrollRate(0, self.FromDIP(20))
        self.grid.Bind(wx.EVT_SIZE, self.on_grid_size)
        self.wrap = wx.WrapSizer(wx.HORIZONTAL)
        self.grid.SetSizer(self.wrap)
        self.buttons = {}
        self.status = wx.StaticText(self, label="")
        row = wx.BoxSizer(wx.HORIZONTAL)
        row.Add(self.list, 0, wx.EXPAND | wx.ALL, 6)
        row.Add(self.grid, 1, wx.EXPAND | wx.TOP | wx.BOTTOM | wx.RIGHT, 6)
        s = wx.BoxSizer(wx.VERTICAL)
        s.Add(row, 1, wx.EXPAND)
        bottom = wx.BoxSizer(wx.HORIZONTAL)
        bottom.Add(self.status, 1, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, 8)
        bottom.Add(wx.Button(self, wx.ID_CANCEL, _("&Close")), 0, wx.ALL, 6)
        s.Add(bottom, 0, wx.EXPAND)
        self.SetSizer(s)
        self.list.Bind(wx.EVT_LISTBOX, lambda e: self.show(self.sources[e.GetSelection()][0]))
        self.placeholder = wx.Bitmap(self.FromDIP(self.THUMB), self.FromDIP(self.THUMB))
        self.web = None                       # GIFs: animated in a WebView2 (see gif_page)
        self.row = row
        self.Bind(wx.EVT_CHAR_HOOK, self.on_char_hook)
        if frame.backend and hasattr(frame.backend, "sticker_sources"):
            frame.backend.sticker_sources(self.got_sources)
        self.list.SetSelection(0)
        self.show("emoji:0")
        self.CentreOnParent()
        if start == "gifs":
            wx.CallLater(800, lambda: self and self.select("gifs"))

    def select(self, key):
        idx = next((i for i, (k, _t) in enumerate(self.sources) if k == key), None)
        if idx is not None:
            self.list.SetSelection(idx)
            self.show(key)

    def got_sources(self, sources):
        if not self:
            return
        for key, title, n in sources:
            self.sources.append((key, title + (f" ({n})" if n else "")))
            self.list.Append(self.sources[-1][1])

    def clear(self):
        self.wrap.Clear(True)
        self.buttons = {}

    def show(self, key):
        self.clear()
        self.use_web(False)
        if key.startswith("emoji:"):
            from .mediautil import emoji_png
            px = self.FromDIP(32)
            for ch in EMOJI_SETS[int(key[6:])][1]:
                path = emoji_png(ch, px)
                if path:
                    b = wx.BitmapButton(self.grid, bitmap=wx.Bitmap(path), style=wx.BORDER_NONE)
                else:
                    b = wx.Button(self.grid, label=ch, style=wx.BU_EXACTFIT)
                b.SetToolTip(ch)
                b.Bind(wx.EVT_BUTTON, lambda e, c=ch: self.insert(c, keep_open=wx.GetKeyState(wx.WXK_SHIFT)))
                self.wrap.Add(b, 0, wx.ALL, 2)
            self.status.SetLabel(_("Click to put an emoji in your message (Shift+click: choose more)."))
            self.relayout()
            return
        self.status.SetLabel(_("loading…"))
        self.frame.backend.sticker_items(key, lambda items, k=key: self.got_items(k, items), self.got_thumb)
        self.current = key

    def got_items(self, key, items):
        if not self or getattr(self, "current", None) != key:
            return
        self.clear()
        if key == "gifs" and items and self.use_web(True):
            self.gif_page(items)
            self.status.SetLabel(_("{n} — click to send").format(n=len(items)))
            return
        for k, path, alt in items:
            bmp = self.scaled(path) if os.path.exists(path) else self.placeholder
            b = wx.BitmapButton(self.grid, bitmap=bmp, style=wx.BORDER_NONE)
            b.SetToolTip(alt or _("send"))
            b.Bind(wx.EVT_BUTTON, lambda e, k=k: self.pick(k))
            self.buttons[k] = b
            self.wrap.Add(b, 0, wx.ALL, 3)
        self.status.SetLabel(_("{n} — click to send").format(n=len(items)) if items else _("Nothing found."))
        self.relayout()

    def scaled(self, path):
        img = wx.Image(path)
        n = self.FromDIP(self.THUMB)
        w, h = img.GetWidth(), img.GetHeight()
        k = min(n / max(w, 1), n / max(h, 1))
        return wx.Bitmap(img.Scale(max(1, int(w * k)), max(1, int(h * k)), wx.IMAGE_QUALITY_HIGH))

    def got_thumb(self, key, path):
        if not self:
            return
        if key in self.buttons:
            self.buttons[key].SetBitmap(self.scaled(path))
        elif self.web and self.web.IsShown():
            self.web.RunScript(f"setThumb({json.dumps(key)}, {json.dumps(file_uri(path))})")

    # ---- animated GIFs: wx can't show MP4, WebView2 can (like the media viewer)
    def use_web(self, on):
        """Show the WebView2 grid (on) or the plain button grid. False if WebView2 is missing."""
        if on and self.web is None:
            try:
                import wx.html2
                backend = (wx.html2.WebViewBackendEdge
                           if wx.html2.WebView.IsBackendAvailable(wx.html2.WebViewBackendEdge)
                           else wx.html2.WebViewBackendDefault)
                self.web = wx.html2.WebView.New(self, backend=backend)
                self.web.AddScriptMessageHandler("tz")
                self.web.Bind(wx.html2.EVT_WEBVIEW_SCRIPT_MESSAGE_RECEIVED, self.on_web_message)
                self.row.Add(self.web, 1, wx.EXPAND | wx.TOP | wx.BOTTOM | wx.RIGHT, 6)
            except Exception:
                self.web = False                      # no WebView2: still thumbnails
        if not self.web:
            return False
        self.web.Show(on)
        self.grid.Show(not on)
        self.Layout()
        return True

    def gif_page(self, items):
        s = self.frame.scheme
        cells = "".join(
            f'<div class="it" data-k="{html.escape(k)}" title="{html.escape(alt or _("send"))}">'
            f'<img src="{html.escape(file_uri(p)) if os.path.exists(p) else ""}"></div>'
            for k, p, alt in items)
        page = GIF_PAGE.replace("$BG", s["bg"]).replace("$SEL", s["link"]).replace("$CELLS", cells)
        path = os.path.join(CACHEDIR, "gifpicker.html")
        with open(path, "w", encoding="utf-8") as f:
            f.write(page)
        self.web.LoadURL(file_uri(path) + f"?t={time.time()}")

    def on_web_message(self, e):
        msg = e.GetString()
        if msg.startswith("want:"):                   # GIF comes into view: fetch the animated version
            key = msg[5:]
            self.frame.backend.picker_video(key, lambda path, k=key: self.got_video(k, path))
        elif msg.startswith("pick:"):
            self.pick(msg[5:])
        elif msg == "close":
            self.EndModal(wx.ID_CANCEL)

    def got_video(self, key, path):
        if self and self.web and self.web.IsShown() and path:
            self.web.RunScript(f"setVideo({json.dumps(key)}, {json.dumps(file_uri(path))})")

    def on_char_hook(self, e):
        if e.GetKeyCode() == wx.WXK_ESCAPE:
            self.EndModal(wx.ID_CANCEL)
        else:
            e.Skip()

    def relayout(self):
        self.fit_grid()
        self.grid.Scroll(0, 0)

    def fit_grid(self):
        """A WrapSizer in a ScrolledWindow doesn't know how high it gets (it doesn't know the width
        it wraps at), so there was no scrollbar: work out the height of the rows ourselves."""
        if not self:
            return
        w = self.grid.GetClientSize().width
        x = y = row = 0
        for it in self.wrap.GetChildren():
            if not it.IsShown():
                continue
            iw, ih = it.GetMinSize()               # + border (no GetMinSizeWithBorder in wxPython)
            b, f = it.GetBorder(), it.GetFlag()
            iw += b * (bool(f & wx.LEFT) + bool(f & wx.RIGHT))
            ih += b * (bool(f & wx.TOP) + bool(f & wx.BOTTOM))
            if x and x + iw > w:
                y, x, row = y + row, 0, 0
            x, row = x + iw, max(row, ih)
        self.wrap.SetMinSize((0, y + row))
        self.grid.FitInside()
        self.grid.Layout()

    def on_grid_size(self, e):
        e.Skip()
        wx.CallAfter(self.fit_grid)               # other width: other number of rows

    def insert(self, ch, keep_open=False):
        inp = self.frame.input
        inp.WriteText(ch) if hasattr(inp, "WriteText") else inp.SetValue(inp.GetValue() + ch)
        if not keep_open:
            self.EndModal(wx.ID_CANCEL)       # nothing to send: back to the input field

    def pick(self, key):
        self.choice = key
        self.EndModal(wx.ID_OK)
