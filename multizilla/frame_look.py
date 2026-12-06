"""Look and drawing: colour scheme, text size, message window and header.

Part of MainFrame (see ui.py)."""
import contextlib
import time

import wx
from wx.lib.buttons import GenButton

from .mediautil import set_emoji_style, set_web_mode
from .render import render_header, render_shared, render_view
from . import render
from .osutil import FONT_FACES, MONO_FONT, SYMBOL_FONT, UI_FONT
from .widgets import scale_ui
from .i18n import _


class LookMixin:
    # ---------------------------------------------------------- display
    def apply_scheme(self):
        s = self.scheme
        self.root.SetBackgroundColour(s["panel"])
        self.right.SetBackgroundColour(s["bg"])
        self.header_line.SetBackgroundColour(s["sep"])
        hover = "#3a4250" if s["dark"] else "#b9c7dc"
        self.side_box.SetBackgroundColour(s["panel"])
        for sp in (self.splitter, self.side, self.inner):
            sp.set_colours(s["panel"], s["time"], hover)
        for cl in (self.friends, self.groups):
            cl.SetBackgroundColour(s["list_bg"])
            cl.list.SetBackgroundColour(s["list_bg"])
            cl.list.RefreshAll()
            cl.label.SetForegroundColour(s["header_lab"])
        self.input.SetBackgroundColour(s["input_bg"])
        self.input.SetForegroundColour(s["input_fg"])
        self.input_box.SetBackgroundColour(s["input_bg"])
        for b in (self.nick_btn, self.attach_btn):
            b.SetBackgroundColour(s["tab"])
            b.SetForegroundColour(s["tab_fg"])
            b.Refresh()
        for strip in (self.strip, self.playerbar):
            strip.SetBackgroundColour(s["strip"])
            strip.SetForegroundColour(s["fg"])
            for c in strip.GetChildren():
                c.SetForegroundColour(s["fg"])
                if isinstance(c, GenButton):
                    c.SetBackgroundColour(s["tab"])
        self.media.apply_scheme(s)
        self.output.set_scheme(s)
        self.mappanel.apply_scheme(s)
        for w in (self.output, self.header):
            w.SetStandardFonts(self.cfg["font_size"], self.font_face(), MONO_FONT)
        self.apply_ui_font()
        self.refresh_all()
        self.root.Refresh()

    def font_face(self):
        return FONT_FACES.get(self.cfg["font_face"], (None, UI_FONT))[1]

    def set_font_face(self, key):
        """View › Font: font of the message window and the header."""
        self.cfg["font_face"] = key
        for w in (self.output, self.header):
            w.SetStandardFonts(self.cfg["font_size"], self.font_face(), MONO_FONT)
        self.hover.sig = None
        self.refresh_all()

    def set_time_format(self, key):
        self.cfg["time_format"] = key
        if not self.cfg["show_time"]:                # choosing a format = showing timestamps
            self.cfg["show_time"] = True
            self.mi_time.Check(True)
        self.request_render()

    def ui_factor(self):
        """Text size 10 = normal; 15 = one and a half times as large (whole interface)."""
        return self.cfg["font_size"] / 10

    def apply_ui_font(self):
        factor = self.ui_factor()
        self.Freeze()
        try:
            scale_ui(self, factor)
            self.tabbar.SetMinSize(wx.Size(-1, self.tabbar.GetCharHeight() + self.FromDIP(10)))
            sb = self.GetStatusBar()
            if sb:
                f = wx.SystemSettings.GetFont(wx.SYS_DEFAULT_GUI_FONT)   # smaller: less prominent
                f.SetFractionalPointSize(f.GetFractionalPointSize() * 0.85)
                sb.SetFont(f)
                sb.SetMinHeight(sb.GetCharHeight() + self.FromDIP(6))
                self.SetStatusWidths([-1, self.FromDIP(round(300 * factor))])
                for i in range(sb.GetFieldsCount()):       # shorten again with the new font
                    sb.SetStatusText(sb.GetStatusText(i), i)
            self.request_sidebar()                # recalculate the row height of the lists
            self.hover.sig = None                   # rebuild the reaction bar
            self.root.Layout()
            self.SendSizeEvent()
        finally:
            self.Thaw()

    def scale_dialog(self, dlg):
        """Dialogs follow the same text size."""
        scale_ui(dlg, self.ui_factor())
        dlg.Layout()
        best, cur = dlg.GetBestSize(), dlg.GetSize()
        dlg.SetSize(wx.Size(max(best.width, cur.width), max(best.height, cur.height)))
        dlg.CentreOnParent()

    def set_scheme(self, name):
        if (name == "Donker") != (self.cfg["scheme"] == "Donker") and hasattr(wx.App, "MSWEnableDarkMode"):
            self.SetStatusText(_("Tip: restart MultiZilla for dark menus and scroll bars."), 0)
        self.cfg["scheme"] = name
        self.scheme_items[name].Check()
        self.apply_scheme()

    def set_emoji_style(self, style):
        self.cfg["emoji_style"] = style
        set_emoji_style(style)
        self.apply_scheme()

    def bind_wheel(self, win):
        """Shift+wheel switches tabs, Ctrl+wheel makes the text larger or smaller, anywhere in the
        window. Without those keys the wheel just scrolls (the handler then lets the event through)."""
        stack = [win]
        while stack:
            w = stack.pop()
            if type(w).__name__ == "WebView":          # a webview (viewer, map) handles its own wheel
                continue
            w.Bind(wx.EVT_MOUSEWHEEL, self.on_mod_wheel)
            stack.extend(w.GetChildren())

    def on_mod_wheel(self, e):
        mods = e.GetModifiers()
        if mods not in (wx.MOD_SHIFT, wx.MOD_CONTROL):
            e.Skip()
            return
        # touchpads send small steps: add them up to a full "click" of the wheel
        key = "_wheel_" + str(mods)
        acc = getattr(self, key, 0) + e.GetWheelRotation()
        delta = max(1, e.GetWheelDelta())
        steps = int(acc / delta)
        setattr(self, key, acc - steps * delta)
        if not steps:
            return
        if mods == wx.MOD_SHIFT:                     # wheel up = tab to the left
            for _ in range(abs(steps)):
                self.step_tab(-1 if steps > 0 else 1)
        else:                                        # wheel up = larger
            self.set_font(self.cfg["font_size"] + steps)

    def set_font(self, size):
        size = max(7, min(20, size))
        if size == self.cfg["font_size"]:
            return
        self.cfg["font_size"] = size
        self.apply_scheme()
        self.SetStatusText(_("Text size {size}").format(size=size), 0)

    def set_opt(self, key, val):
        self.cfg[key] = val
        if key == "show_users":
            self.render_sidebar()
        elif key == "show_header":
            self.fit_header()
        else:
            self.request_render()

    def refresh_all(self):
        self.do_render()
        self.render_header()
        self.render_sidebar()
        self.tabbar.Refresh()

    def request_render(self):
        """Redraw at most ~4 times per second: ten thumbnails = one redraw."""
        if self.render_pending:
            return
        self.render_pending = True
        wait = 0.25 - (time.monotonic() - self.last_render)
        if wait <= 0:
            wx.CallAfter(self.do_render)
        else:
            wx.CallLater(int(wait * 1000), self.do_render)

    def do_render(self):
        self.render_pending = False
        self.last_render = time.monotonic()
        if not self:
            return
        v, ow = self.view, self.output
        if self.force_bottom:
            v.stick_bottom = True
        if self.scroll_anchor:
            v.stick_bottom = False                 # jumped to a particular message
        self.force_bottom = False
        render.time_format = self.cfg["time_format"]
        render.stalk_re = self.stalk_re
        render.symbol_face = None                  # the browser falls back on other fonts itself
        with self.web_render():
            if v.shared_chat:
                page = render_shared(v, self.scheme, self.player.key, self.web_px())
                mode = "keep"
                self.scroll_check_later()          # screen not full yet? load more right away
            else:
                page = render_view(v, self.scheme, self.cfg["show_time"], self.player.key,
                                   self.web_px(), self.cfg["collapse_msgs"])
                mode = "bottom" if v.stick_bottom else "keep"
        if self.scroll_anchor:
            mode = "anchor"
        tips = {}
        if v.chat and not v.shared_chat:           # a click on a name: private conversation
            for m in v.msgs[-v.render_limit:] if v.render_limit else v.msgs:
                href = f"m:{v.id}:{m.id}"
                t = self.nick_target(href)
                if t is not None:
                    tips[href] = _("Click for a private conversation with {name}").format(name=t.nick)
        ow.set_content(page, mode, self.scroll_anchor, tips)
        self.scroll_anchor = None
        if self.hover.target and self.hover.target[0] is not v:
            self.hover.hide()

    @contextlib.contextmanager
    def web_render(self):
        """Render for the web page: CSS pixels, images at device pixels, emoji as text."""
        scale = self.GetDPIScaleFactor()
        render.img_scale = scale
        render.media_max_w, render.media_max_h = self.media_max_w(), self.media_max_h()
        set_web_mode(True, scale)
        try:
            yield
        finally:
            set_web_mode(False)
            render.img_scale = 1.0
            render.symbol_face = SYMBOL_FONT if self.cfg["font_face"] != "standaard" else None

    def emoji_px(self):
        return self.FromDIP(round(self.cfg["font_size"] * 1.8))

    def web_px(self):
        """emoji_px in CSS pixels (the page scales with the DPI itself)."""
        return round(self.cfg["font_size"] * 1.8)

    def media_max_w(self):
        """Widest an inline image may be (CSS pixels): the message column (window minus time and name)."""
        w = self.output.GetClientSize().width / self.GetDPIScaleFactor()
        return max(160, int(w) - 240)

    def media_max_h(self):
        """Highest an inline image may be (CSS pixels): so that it never fills the whole window."""
        return max(140, int(self.output.GetClientSize().height / self.GetDPIScaleFactor() * 0.72))

    def render_header(self):
        v, avatar = self.view, None
        if v.chat and not v.media_src and not v.shared_chat:      # profile photo on the left in the header
            size = self.FromDIP(40 if len(v.header) > 1 else 30)
            avatar = (self.avatars.png(self.chats.get(v.chat.id, v.chat), size), size)
        lines = v.header + self.contact_header(v) if v.header else v.header
        self.header.SetPage(render_header(v, self.scheme, lines, self.emoji_px(), avatar))
        wx.CallAfter(self.fit_header)

    def on_avatar(self, chat_id):
        """Profile photo arrived: redraw the sidebar and (if it is the current chat) the header."""
        if not self:
            return
        self.friends.list.RefreshAll()
        self.groups.list.RefreshAll()
        if self.view.chat and self.view.chat.id == chat_id and not self.view.media_src:
            self.render_header()

    def fit_header(self):
        if not self:
            return
        show = self.cfg["show_header"] and bool(self.view.header)
        self.header.Show(show)
        self.header_line.Show(show)
        if show:
            rep = self.header.GetInternalRepresentation()
            if rep:
                rep.Layout(max(50, self.right.GetClientSize().width))
            h = rep.GetHeight() + 2 if rep else 40
            if self.header.GetMinSize().height != h:
                self.header.SetMinSize((-1, h))
        self.right.Layout()

    def on_right_size(self, e):
        e.Skip()
        wx.CallAfter(self.fit_header)
        wx.CallAfter(self.refit_media)

    def refit_media(self):
        """Window got narrower or wider: draw images at the size that now fits."""
        if not self or not getattr(self, "output", None) or not getattr(self, "view", None):
            return
        changed = (abs(self.media_max_w() - render.media_max_w) >= 40
                   or abs(self.media_max_h() - render.media_max_h) >= 40)
        if changed and any(m.media and m.media.thumb for m in self.view.msgs[-self.view.render_limit:]):
            self.request_render()
