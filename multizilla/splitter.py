"""Simple splitter with a clearly visible, wide sash.

On Windows wx.SplitterWindow draws a 4 px sash in the background colour:
hardly visible or grabbable. This class offers the calls MultiZilla
uses (SplitVertically/-Horizontally, Unsplit, Initialize, IsSplit, ...).
"""
import wx
from .i18n import _

SASH = 8   # width of the sash in DIP


class _Sash(wx.Window):
    def __init__(self, splitter):
        super().__init__(splitter, style=wx.BORDER_NONE)
        self.sp = splitter
        self.hover = False
        self.drag_from = None
        self.colours = ("#d9dde3", "#9aa3ae", "#b9c7dc")      # background, grip, hover
        self.SetBackgroundStyle(wx.BG_STYLE_PAINT)
        self.Bind(wx.EVT_PAINT, self.on_paint)
        self.Bind(wx.EVT_ENTER_WINDOW, lambda e: self._hover(True))
        self.Bind(wx.EVT_LEAVE_WINDOW, lambda e: self._hover(False))
        self.Bind(wx.EVT_LEFT_DOWN, self.on_down)
        self.Bind(wx.EVT_MOTION, self.on_motion)
        self.Bind(wx.EVT_LEFT_UP, self.on_up)
        self.Bind(wx.EVT_MOUSE_CAPTURE_LOST, lambda e: self._end())
        self.Bind(wx.EVT_LEFT_DCLICK, lambda e: self.sp.reset())

    def set_orientation(self, vertical):
        self.SetCursor(wx.Cursor(wx.CURSOR_SIZEWE if vertical else wx.CURSOR_SIZENS))
        self.SetToolTip(_("Drag to change the width · double-click resets") if vertical
                        else _("Drag to change the height · double-click resets"))

    def _hover(self, on):
        self.hover = on
        self.Refresh()

    def on_paint(self, _):
        dc = wx.AutoBufferedPaintDC(self)
        bg, grip, hov = self.colours
        dc.SetBackground(wx.Brush(hov if (self.hover or self.drag_from is not None) else bg))
        dc.Clear()
        w, h = self.GetClientSize()
        dc.SetBrush(wx.Brush(grip))
        dc.SetPen(wx.TRANSPARENT_PEN)
        r = max(1, self.FromDIP(1))
        gap = self.FromDIP(5)
        for k in (-1, 0, 1):        # three dots as a grip
            if self.sp.vertical:
                dc.DrawCircle(w // 2, h // 2 + k * gap, r + 1)
            else:
                dc.DrawCircle(w // 2 + k * gap, h // 2, r + 1)

    def on_down(self, e):
        shown = self.GetPosition().x if self.sp.vertical else self.GetPosition().y   # displayed position
        self.drag_from = (self.sp.ScreenToClient(self.ClientToScreen(e.GetPosition())), shown)
        self.CaptureMouse()
        self.Refresh()

    def on_motion(self, e):
        if self.drag_from is None or not e.Dragging():
            return
        start, pos0 = self.drag_from
        now = self.sp.ScreenToClient(self.ClientToScreen(e.GetPosition()))
        delta = (now.x - start.x) if self.sp.vertical else (now.y - start.y)
        self.sp.set_pos(pos0 + delta)

    def on_up(self, e):
        if self.drag_from is not None:
            self._end()
            self.sp.changed()

    def _end(self):
        self.drag_from = None
        if self.HasCapture():
            self.ReleaseMouse()
        self.Refresh()


class Splitter(wx.Panel):
    def __init__(self, parent, on_changed=None):
        super().__init__(parent)
        self.a = self.b = None
        self.vertical = True
        self.pos = 0
        self.default_pos = 0
        self.gravity = 0.0
        self.minpane = 50
        self.last_total = None
        self.on_changed = on_changed
        self.want_half = False
        self.want_end = None     # negative position (from the right/bottom) without a size: at the first resize
        self.sash = _Sash(self)
        self.sash.Hide()
        self.Bind(wx.EVT_SIZE, self.on_size)

    # ---- API like wx.SplitterWindow ------------------------------------
    def SetSashGravity(self, g):
        self.gravity = g

    def SetMinimumPaneSize(self, n):
        self.minpane = n

    def GetSashPosition(self):
        return self.pos

    def GetSashSize(self):
        return self.FromDIP(SASH)

    def IsSplit(self):
        return self.b is not None

    def Initialize(self, win):
        for old in (self.a, self.b):
            if old is not None and old is not win:
                old.Hide()
        self.a, self.b = win, None
        win.Show()
        self.sash.Hide()
        self.layout()

    def SplitVertically(self, a, b, pos=0):
        self._split(a, b, pos, True)

    def SplitHorizontally(self, a, b, pos=0):
        self._split(a, b, pos, False)

    def Unsplit(self, win=None):
        if self.b is None:
            return
        if win is None or win is self.b:
            self.b.Hide()
        else:
            self.a.Hide()
            self.a = self.b
        self.b = None
        self.sash.Hide()
        self.layout()

    def set_colours(self, bg, grip, hover):
        self.sash.colours = (bg, grip, hover)
        self.SetBackgroundColour(bg)
        self.sash.Refresh()

    # ---- internal ----------------------------------------------------------
    def _total(self):
        w, h = self.GetClientSize()
        return w if self.vertical else h

    def _split(self, a, b, pos, vertical):
        self.a, self.b, self.vertical = a, b, vertical
        self.sash.set_orientation(vertical)
        total = self._total()
        self.want_end = None
        if pos < 0:
            if total <= 0:
                self.want_end = -pos
            pos = total + pos - self.GetSashSize()
        elif pos == 0:
            pos = (total - self.GetSashSize()) // 2
            self.want_half = total <= 0          # no size yet: determine the half at the first resize
        self.default_pos = pos
        self.pos = pos
        self.last_total = total
        a.Show()
        b.Show()
        self.sash.Show()
        self.layout()

    def reset(self):
        """Double-click on the sash: back to the original split."""
        self.set_pos(self.default_pos)
        self.changed()

    def changed(self):
        if self.on_changed:
            self.on_changed(self.pos)

    def _bounds(self):
        total = self._total()
        return self.minpane, total - self.GetSashSize() - self.minpane

    def set_pos(self, pos):
        lo, hi = self._bounds()
        self.pos = max(lo, min(pos, hi)) if hi >= lo else pos
        self.layout()

    def on_size(self, e):
        e.Skip()
        total = self._total()
        if self.want_end and total > 0:
            self.pos = self.default_pos = total - self.want_end - self.GetSashSize()
            self.want_end = None
        elif self.want_half and total > 0:
            self.pos = self.default_pos = (total - self.GetSashSize()) // 2
            self.want_half = False
        elif self.last_total and self.b is not None and total > 0:
            self.pos += round((total - self.last_total) * self.gravity)
        self.last_total = total
        self.layout()

    def layout(self):
        w, h = self.GetClientSize()
        if self.a is None or w <= 0 or h <= 0:
            return
        if self.b is None:
            self.a.SetSize(0, 0, w, h)
            return
        s = self.GetSashSize()
        total = w if self.vertical else h
        lo, hi = self.minpane, total - s - self.minpane
        # self.pos (the wanted position) is kept; only the display is limited
        p = max(lo, min(self.pos, hi)) if hi >= lo else max(0, (total - s) // 2)
        if self.vertical:
            self.a.SetSize(0, 0, p, h)
            self.sash.SetSize(p, 0, s, h)
            self.b.SetSize(p + s, 0, w - p - s, h)
        else:
            self.a.SetSize(0, 0, w, p)
            self.sash.SetSize(0, p, w, s)
            self.b.SetSize(0, p + s, w, h - p - s)
