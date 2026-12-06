"""Parts of the main window: message window, hover bar, tab bar, chat lists."""
import os
import unicodedata

import wx
import wx.adv
import wx.html
from wx.lib.buttons import GenBitmapButton, GenButton

from .config import APPDIR
from .mediautil import duration_str, emoji_png
from .i18n import _, N_

EVT_NOTE_CLICK = wx.PyEventBinder(wx.adv.wxEVT_NOTIFICATION_MESSAGE_CLICK)
EVT_NOTE_DISMISSED = wx.PyEventBinder(wx.adv.wxEVT_NOTIFICATION_MESSAGE_DISMISSED)
REACTIONS = ["👍", "❤", "🔥", "🤣", "😱", "😢", "🙏", "👎"]   # must be in Telegram's reaction list
FRIENDS_FILE = os.path.join(APPDIR, "friends.json")   # when I sent whom something (friend or acquaintance)
IMAGE_EXT = (".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp")

# ---------------------------------------------------------------- widgets
class OutputWindow(wx.html.HtmlWindow):
    def __init__(self, parent, frame):
        super().__init__(parent, style=wx.html.HW_SCROLLBAR_AUTO | wx.BORDER_NONE)
        # No "physical" scrolling (shifting pixels + drawing only the new strip):
        # at a display scale of 125%/150% that left a line of old pixels per scroll step.
        # Now the whole window is redrawn on every scroll step.
        self.EnableScrolling(False, False)
        self.SetBackgroundStyle(wx.BG_STYLE_PAINT)
        self.frame = frame
        self.hover_pos = None
        self.hover_pending = False
        self.Bind(wx.EVT_RIGHT_UP, lambda e: frame.on_output_menu(e.GetPosition()))
        self.Bind(wx.EVT_MOTION, self.on_motion)
        self.Bind(wx.EVT_LEAVE_WINDOW, lambda e: (e.Skip(), frame.hover_check_later()))
        self.Bind(wx.EVT_SCROLLWIN, lambda e: (e.Skip(), frame.hover.hide(), frame.scroll_check_later(),
                                              frame.update_stick_later()))
        self.Bind(wx.EVT_MOUSEWHEEL, lambda e: (e.Skip(), frame.hover.hide(), frame.scroll_check_later(),
                                               frame.update_stick_later()))
        self.Bind(wx.EVT_SIZE, lambda e: (e.Skip(), frame.keep_bottom_later()))

    def OnLinkClicked(self, link):
        self.frame.on_link(link.GetHref())

    def OnCellClicked(self, cell, x, y, event):
        """Click on a name in the name column → private chat (without a link: links get underlined)."""
        if cell is not None and cell.GetLink() is None and event.LeftUp():
            m = self.frame.nick_target(self.nick_href(cell))
            if m is not None:
                self.frame.user_private_id(m.sender_id)
                return True
        return super().OnCellClicked(cell, x, y, event)

    @staticmethod
    def _key(c):
        return (c.GetPosX(), c.GetPosY(), c.GetWidth(), c.GetHeight())

    @classmethod
    def _m_link(cls, c):
        """m: link (timestamp) somewhere in cell c, or None."""
        ch = c.GetFirstChild()
        if ch is None:
            li = c.GetLink()
            h = li.GetHref() if li else ""
            return h if h.startswith("m:") else None
        found = None
        while ch is not None:
            found = cls._m_link(ch) or found
            ch = ch.GetNext()
        return found

    def nick_href(self, cell):
        """If cell is in the name column: the m: link of that row. The name cell is the cell
        right after the time cell; elsewhere (text, header, …) this returns None."""
        cur = cell
        while cur is not None and cur.GetParent() is not None:
            parent = cur.GetParent()
            prev, ch, k = None, parent.GetFirstChild(), self._key(cur)
            while ch is not None and self._key(ch) != k:
                prev, ch = ch, ch.GetNext()
            if prev is not None and ch is not None:
                href = self._m_link(prev)
                if href:
                    return href
            cur = parent
        return None

    def nick_href_at(self, pos):
        root = self.GetInternalRepresentation()
        if root is None:
            return None
        x, y = self.CalcUnscrolledPosition(pos)
        cell = root.FindCellByPos(x, y, wx.html.HTML_FIND_EXACT)
        return self.nick_href(cell) if cell is not None and cell.GetLink() is None else None

    def on_motion(self, e):
        e.Skip()
        self.hover_pos = e.GetPosition()
        if not self.hover_pending:              # look up the row at most ~12 times per second
            self.hover_pending = True
            wx.CallLater(80, self._hover_now)

    def _hover_now(self):
        self.hover_pending = False
        if self and self.hover_pos is not None:
            self.frame.on_output_hover(self.hover_pos)
            m = self.frame.nick_target(self.nick_href_at(self.hover_pos))
            tip = _("Click for a private conversation with {name}").format(name=m.nick) if m is not None else ""
            if tip != getattr(self, "_tip", ""):
                self._tip = tip
                if tip:
                    self.SetToolTip(tip)
                else:
                    self.UnsetToolTip()

    def href_at(self, pos, with_cell=False):
        """Finds the message (m:chat:id link in the time column) on the row under the mouse."""
        root = self.GetInternalRepresentation()
        if root is None:
            return None
        x, y = self.CalcUnscrolledPosition(pos)
        cell = root.FindCellByPos(x, y, wx.html.HTML_FIND_NEAREST_BEFORE)

        def key(c):
            return (c.GetPosX(), c.GetPosY(), c.GetWidth(), c.GetHeight())

        def link_in(c):
            ch = c.GetFirstChild()
            if ch is None:
                li = c.GetLink()
                h = li.GetHref() if li else ""
                return (h, c) if h.startswith("m:") else None
            found = None
            while ch is not None:
                found = link_in(ch) or found
                ch = ch.GetNext()
            return found

        cur = cell
        while cur is not None:
            parent = cur.GetParent()
            if parent is None:
                break
            found, ch, k = None, parent.GetFirstChild(), key(cur)
            while ch is not None:
                found = link_in(ch) or found
                if key(ch) == k:
                    break
                ch = ch.GetNext()
            if found:
                return found if with_cell else found[0]
            cur = parent
        return None

    def row_box(self, cell):
        """(x of the message column, top, bottom) of the row cell is in,
        in window coordinates; None if that fails."""
        chain, c = [], cell
        while c is not None:
            chain.append(c)
            c = c.GetParent()
        chain.reverse()                                  # from the root to the cell
        for i in range(len(chain) - 1):
            table, child = chain[i], chain[i + 1]
            row, ch = [], table.GetFirstChild()
            while ch is not None:
                if ch.GetPosY() == child.GetPosY():
                    row.append(ch)
                ch = ch.GetNext()
            if len(row) == 4:                            # time, name, separator, message
                ox = oy = 0
                for a in chain[:i + 1]:
                    ox += a.GetPosX()
                    oy += a.GetPosY()
                body = row[-1]
                top = oy + body.GetPosY()
                bottom = top + max(r.GetHeight() for r in row)
                x, y0 = self.CalcScrolledPosition(ox + body.GetPosX(), top)
                return x, y0, self.CalcScrolledPosition(0, bottom)[1]
        return None


class HoverBar(wx.Panel):
    """Floating bar at the message under the mouse: quick reactions, reply, menu."""

    def __init__(self, output, frame):
        super().__init__(output, style=wx.BORDER_SIMPLE)
        self.frame = frame
        self.target = None          # (View, Msg)
        self.sig = None
        self.SetSizer(wx.BoxSizer(wx.HORIZONTAL))
        self.Bind(wx.EVT_LEAVE_WINDOW, lambda e: frame.hover_check_later())
        self.Hide()

    def hide(self):
        if self.IsShown():
            self.Hide()
        self.target = None

    def build(self, emojis, mine, can_reply):
        factor = self.frame.ui_factor()
        sig = (tuple(emojis), mine, can_reply, self.frame.cfg["scheme"], factor, self.frame.cfg["emoji_style"])
        if sig == self.sig:
            return
        self.sig = sig
        s = self.frame.scheme
        self.DestroyChildren()
        sz = self.GetSizer()
        sz.Clear()
        px = self.FromDIP(round(26 * factor))
        bsz = wx.Size(px + self.FromDIP(10), px + self.FromDIP(8))
        self.SetBackgroundColour(s["header_bg"])

        def add(btn, tip, fn, highlight=False):
            btn.SetBezelWidth(0)
            btn.SetUseFocusIndicator(False)
            btn.SetBackgroundColour(s["attention"] if highlight else s["header_bg"])
            btn.SetForegroundColour(s["fg"])
            btn.SetToolTip(tip)
            btn.Bind(wx.EVT_BUTTON, lambda e: fn())
            btn.Bind(wx.EVT_LEAVE_WINDOW, lambda e: (e.Skip(), self.frame.hover_check_later()))
            if not isinstance(btn, GenBitmapButton):        # ↳ and ⋯ large enough to hit
                f = btn.GetFont()
                f.SetFractionalPointSize(f.GetFractionalPointSize() * factor * 1.9)   # ↳ and ⋯ are narrow characters
                f.MakeBold()
                btn.SetFont(f)
            sz.Add(btn, 0, wx.ALL, self.FromDIP(1))

        for emo in emojis:
            path = emoji_png(emo, px)
            if path:
                b = GenBitmapButton(self, bitmap=wx.Bitmap(path), size=bsz, style=wx.BORDER_NONE)
            else:
                b = GenButton(self, label=emo, size=bsz, style=wx.BORDER_NONE)
            add(b, _("Remove my reaction") if emo == mine else _("React with {emoji}").format(emoji=emo),
                lambda e=emo: self.frame.hover_react(e), emo == mine)
        if emojis:
            sz.Add(wx.StaticLine(self, style=wx.LI_VERTICAL), 0, wx.EXPAND | wx.TOP | wx.BOTTOM, self.FromDIP(4))
        if can_reply:
            add(GenButton(self, label="↳", size=bsz, style=wx.BORDER_NONE), _("Reply"),
                lambda: self.frame.hover_action("reply"))
        add(GenButton(self, label="⋯", size=bsz, style=wx.BORDER_NONE), _("More (same as right-click)"),
            lambda: self.frame.hover_action("menu"))
        self.Fit()
        self.Layout()       # Fit() doesn't rearrange if the size stays the same: then all buttons were at (0,0)

    def show_for(self, v, m, row_y, box=None):
        """Left below the message (box = message column and row); otherwise top right of the row."""
        self.target = (v, m)
        out = self.GetParent()
        w, h = self.GetSize()
        cw, ch = out.GetClientSize()
        if box:
            bx, top, bottom = box
            x = max(0, min(bx, cw - w - self.FromDIP(14)))
            y = bottom - self.FromDIP(2)
            if y + h > ch:                                # doesn't fit below any more: just above it
                y = top - h + self.FromDIP(2)
            y = max(0, min(y, ch - h))
        else:
            x = cw - w - self.FromDIP(14)
            y = max(0, min(row_y - self.FromDIP(4), ch - h))
        self.SetPosition(wx.Point(x, y))
        if not self.IsShown():
            self.Show()
        self.Raise()


class TabBar(wx.Panel):
    """Tab strip at the bottom, like ChatZilla: the colour shows activity."""

    def __init__(self, parent, frame):
        super().__init__(parent, size=(-1, parent.FromDIP(26)))
        self.frame = frame
        self.rects = []
        self.offset = 0              # scroll horizontally if not all tabs fit
        self.max_offset = 0
        self.want_visible = None     # tab that has to come into view after drawing
        self.arrows = (None, None)   # click zones ◀ ▶
        self.scroll_area = (0, 0)    # visible part of the scrolling tabs (for dragging)
        self.drag = None             # [index, start x, busy?] while dragging a tab
        self.SetBackgroundStyle(wx.BG_STYLE_PAINT)
        self.Bind(wx.EVT_PAINT, self.on_paint)
        self.Bind(wx.EVT_LEFT_DOWN, self.on_left)
        self.Bind(wx.EVT_MOTION, self.on_motion)
        self.Bind(wx.EVT_LEFT_UP, lambda e: self.end_drag())
        self.Bind(wx.EVT_MOUSE_CAPTURE_LOST, lambda e: self.end_drag(lost=True))
        self.Bind(wx.EVT_LEFT_DCLICK, self.on_dclick)
        self.Bind(wx.EVT_MIDDLE_DOWN, lambda e: self._act(e, frame.close_view))
        self.Bind(wx.EVT_RIGHT_DOWN, self.on_right)
        self.Bind(wx.EVT_MOUSEWHEEL, self.on_wheel)
        self.Bind(wx.EVT_SIZE, lambda e: (e.Skip(), self.Refresh()))

    def hit(self, pos):
        left, right = self.arrows
        if (left and left.Contains(pos)) or (right and right.Contains(pos)):
            return -1
        return next((i for i, r in enumerate(self.rects) if r.Contains(pos)), -1)

    def _act(self, e, fn):
        i = self.hit(e.GetPosition())
        if i >= 0:
            fn(i)

    def scroll_by(self, dx):
        new = max(0, min(self.max_offset, self.offset + dx))
        if new != self.offset:
            self.offset = new
            self.Refresh()

    def on_wheel(self, e):
        """Mouse wheel (or horizontal scrolling/touchpad) scrolls the tab bar."""
        step = e.GetWheelRotation() / max(1, e.GetWheelDelta()) * self.FromDIP(90)
        if e.GetWheelAxis() == wx.MOUSE_WHEEL_HORIZONTAL:
            self.scroll_by(int(step))
        else:
            self.scroll_by(int(-step))                # wheel down = to the right

    def on_left(self, e):
        left, right = self.arrows
        pos = e.GetPosition()
        page = max(self.FromDIP(120), self.GetClientSize().width * 2 // 3)
        if left and left.Contains(pos):
            self.scroll_by(-page)
        elif right and right.Contains(pos):
            self.scroll_by(page)
        else:
            i = self.hit(pos)
            if i >= 0:
                self.frame.switch_to(i)
                if i > 0:                             # the Telegram tab always stays in front
                    self.drag = [i, pos.x, False]

    def on_motion(self, e):
        """Dragging a tab: it moves along as soon as the mouse passes the middle of a neighbour.
        Pinned tabs stay together, and so do normal tabs."""
        if not self.drag:
            return
        if not e.LeftIsDown():
            self.end_drag()
            return
        x = e.GetPosition().x
        if not self.drag[2]:
            if abs(x - self.drag[1]) < self.FromDIP(6):
                return
            self.drag[2] = True
            self.CaptureMouse()
            self.SetCursor(wx.Cursor(wx.CURSOR_SIZEWE))
        f = self.frame
        cur = self.drag[0]
        if not (0 < cur < len(f.views)):
            self.end_drag()
            return
        # at the edge of the scrolling part: scroll along
        if not f.views[cur].pinned_tab and self.max_offset:
            al, ar = self.scroll_area
            edge = self.FromDIP(24)
            if x < al + edge:
                self.scroll_by(-self.FromDIP(20))
            elif x > ar - edge:
                self.scroll_by(self.FromDIP(20))
        group = f.views[cur].pinned_tab
        target = cur
        for j, r in enumerate(self.rects):
            if j == 0 or j == cur or r.IsEmpty() or f.views[j].pinned_tab != group:
                continue
            mid = r.x + r.width // 2
            if (j > cur and x > mid and j > target) or (j < cur and x < mid and (target == cur or j < target)):
                target = j
        if target != cur:
            f.move_tab(cur, target)
            self.drag[0] = target
            self.Update()                             # redraw right away: self.rects is correct again then

    def end_drag(self, lost=False):
        if self.drag and self.drag[2]:
            if not lost and self.HasCapture():
                self.ReleaseMouse()
            self.SetCursor(wx.NullCursor)
            self.frame.save_open_chats()
        self.drag = None

    def on_dclick(self, e):
        """Double-click: the first click already chose the tab; the second does what Preferences say."""
        i = self.hit(e.GetPosition())
        if i < 0:
            self.on_left(e)                           # clicking ◀ ▶ quickly just keeps scrolling
            return
        f = self.frame
        action = f.cfg["tab_dblclick"]
        if action == "close":
            f.close_view(i)
        elif action == "read":
            f.mark_view_read(i)
        elif action == "shared" and f.views[i].chat is not None:
            f.open_shared(f.views[i].chat)

    def ensure_visible(self, i):
        self.want_visible = i
        self.Refresh()

    ICON_EMOJI = {"map": "🗺", "shared": "📁", "photo": "🖼", "sticker": "🖼", "file": "📄",
                  "audio": "🎵", "voice": "🎤"}

    def tab_icon(self, v, px):
        """Icon for every tab: profile photo for chats, the MultiZilla logo for Telegram,
        an emoji for the map, shared media and opened photos/videos."""
        f = self.frame
        if v.chat and not (v.media_src or v.shared_chat or v.map_tab):
            return f.avatars.bitmap(f.chats.get(v.chat.id, v.chat), px)
        if v.map_tab:
            key = "map"
        elif v.shared_chat:
            key = "shared"
        elif v.media_src:
            key = v.media_src[1].media.kind if v.media_src[1].media else "video"
        else:
            key = "network"
        cache = self.__dict__.setdefault("_icons", {})
        if (key, px) not in cache:
            bmp = None
            try:
                if key == "network":
                    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "multizilla.png")
                    img = wx.Image(path)
                else:
                    path = emoji_png(self.ICON_EMOJI.get(key, "🎬"), px)
                    img = wx.Image(path) if path else None
                if img and img.IsOk():
                    bmp = wx.Bitmap(img.Scale(px, px, wx.IMAGE_QUALITY_HIGH))
            except Exception:
                bmp = None
            cache[(key, px)] = bmp
        return cache[(key, px)]

    def on_right(self, e):
        i = self.hit(e.GetPosition())
        if i < 0:
            return
        menu = wx.Menu()
        v = self.frame.views[i]
        items = []
        if v.chat and not (v.media_src or v.shared_chat or v.map_tab):
            items.append((_("&Unpin tab") if v.pinned_tab else _("&Pin tab"),
                          lambda: self.frame.toggle_pin(i)))
        if not v.pinned_tab:
            items.append((_("&Close tab"), lambda: self.frame.close_view(i)))
        items.append((_("Close &other tabs"), lambda: self.frame.close_tabs(keep=v)))
        if i < len(self.frame.views) - 1:
            items.append((_("Close tabs to the &right"), lambda: self.frame.close_tabs(keep=v, right_of=i)))
        items.append((_("Close a&ll tabs"), lambda: self.frame.close_tabs()))
        items.append((_("Mark as &read"), lambda: self.frame.mark_view_read(i)))
        if self.frame.is_chat_view(v):
            items.append((_("&Save conversation as text…"), lambda: self.frame.save_chat(v)))
        chat = v.chat
        if chat is not None:
            items.append((self.frame.delete_label(chat), lambda: self.frame.delete_chat(chat)))
        for label, fn in items:
            mi = menu.Append(wx.ID_ANY, label)       # bind to the menu, not to the window:
            menu.Bind(wx.EVT_MENU, lambda _, f=fn: f(), id=mi.GetId())   # otherwise old actions stay around
        self.PopupMenu(menu)
        menu.Destroy()

    def on_paint(self, _):
        f = self.frame
        s = f.scheme
        dc = wx.AutoBufferedPaintDC(self)
        dc.SetBackground(wx.Brush(s["tabbar"]))
        dc.Clear()
        cw, h = self.GetClientSize()
        pad, gap = self.FromDIP(12), self.FromDIP(3)
        base = self.GetFont()

        # 1) calculate the layout (without offset)
        layout, x = [], self.FromDIP(4)
        for i, v in enumerate(f.views):
            if i == 0 and f.net_hidden:                 # hidden Telegram tab: keep its place, don't draw it
                layout.append((x, 0, None, "", 0, 0, None, 0))
                continue
            sel = i == f.active
            font = wx.Font(base)
            if sel or v.activity == 3:
                font.MakeBold()
            dc.SetFont(font)
            bmp = self.tab_icon(v, self.FromDIP(16))
            if v.pinned_tab and v.chat:                 # pinned: profile photo + short name
                first = v.chat.title.split()[0] if v.chat.title.split() else v.chat.title
                label = (first if len(first) <= 12 else first[:11] + "…") + (f" ({v.unread})" if v.unread and not sel else "")
            else:
                title = v.title
                if not v.chat or v.media_src or v.shared_chat:   # the icon replaces the leading symbol
                    title = title.split(" ", 1)[1] if title[:1] in "⌖▤▣☺▶" and " " in title else title
                label = title + (f"  ({v.unread})" if v.unread and not sel else "")
            tw, th = dc.GetTextExtent(label)
            extra = bmp.GetWidth() + self.FromDIP(5) if bmp else 0
            p = pad * 2 // 3 if v.pinned_tab else pad
            layout.append((x, tw + 2 * p + extra, font, label, tw, th, bmp, p))
            x += tw + 2 * p + extra + gap
        total = x + self.FromDIP(4)
        arrow_w = self.FromDIP(22)
        # fixed part on the left: the Telegram tab and the pinned tabs don't scroll
        n_fixed = 1
        while n_fixed < len(f.views) and f.views[n_fixed].pinned_tab:
            n_fixed += 1
        fixed_w = self.FromDIP(4)
        for lx, lw, font, *_ in layout[:n_fixed]:
            if font is not None:
                fixed_w = lx + lw + gap
        overflow = total > cw
        margin = arrow_w if overflow else 0
        area_l, area_r = fixed_w + margin, cw - margin      # visible part for the scrolling tabs
        visible = max(1, area_r - area_l)
        self.scroll_area = (area_l, area_r)
        self.max_offset = max(0, (total - fixed_w) - visible) if overflow else 0
        # 2) scroll the requested tab into view (only needed for scrolling tabs)
        if self.want_visible is not None and n_fixed <= self.want_visible < len(layout):
            lx, lw = layout[self.want_visible][:2]
            rel = lx - fixed_w
            if rel < self.offset:
                self.offset = rel
            elif rel + lw > self.offset + visible:
                self.offset = rel + lw - visible
        self.want_visible = None
        self.offset = max(0, min(self.max_offset, self.offset))
        shift = self.offset + fixed_w - area_l              # offset of the scrolling tabs

        # 3) draw
        self.rects = []
        for i, (lx, w, font, label, tw, th, bmp, p) in enumerate(layout):
            if font is None:
                self.rects.append(wx.Rect())          # empty: a click never hits it
                continue
            v = f.views[i]
            sel = i == f.active
            dc.SetFont(font)
            scrolls = i >= n_fixed
            r = wx.Rect(lx - (shift if scrolls else 0), 0, w, h - self.FromDIP(3))
            if scrolls:                               # not over the fixed part or the arrows
                clip = wx.Rect(area_l, 0, visible, h)
                hit = r.Intersect(clip) if r.Intersects(clip) else wx.Rect()
                self.rects.append(hit)
                if hit.IsEmpty():
                    continue
                dc.SetClippingRegion(clip)
            else:
                self.rects.append(r)
            bg = s["tab_sel"] if sel else (s["attention"] if v.activity == 3 else s["tab"])
            dc.SetPen(wx.Pen(s["sep"]))
            dc.SetBrush(wx.Brush(bg))
            dc.DrawRoundedRectangle(r.x, r.y - 6, r.width, r.height + 6, self.FromDIP(4))
            cy = r.y + r.height // 2               # no more dots in the tabs
            fg = (s["tab_fg"] if sel else s["activity"] if v.activity >= 2
                  else s["info"] if v.activity == 1 else s["tab_fg"])
            dc.SetTextForeground(fg)
            tx = r.x + p
            if bmp:
                dc.DrawBitmap(bmp, tx, cy - bmp.GetHeight() // 2, True)
                tx += bmp.GetWidth() + self.FromDIP(5)
            dc.DrawText(label, tx, cy - th // 2)
            if v.pinned_tab:                        # pinned: a line at the bottom in the accent colour
                sw, inset = self.FromDIP(2), self.FromDIP(5)
                dc.SetPen(wx.TRANSPARENT_PEN)
                dc.SetBrush(wx.Brush(s["wave"]))
                dc.DrawRectangle(r.x + inset, r.y + r.height - sw - self.FromDIP(1), r.width - 2 * inset, sw)
            if scrolls:
                dc.DestroyClippingRegion()

        # 4) arrows ◀ ▶ if there are tabs out of view: ◀ right after the fixed part
        self.arrows = (None, None)
        if overflow:
            zones = []
            for side, active in (("l", self.offset > 0), ("r", self.offset < self.max_offset)):
                zr = wx.Rect(fixed_w if side == "l" else cw - arrow_w, 0, arrow_w, h)
                dc.SetPen(wx.TRANSPARENT_PEN)
                dc.SetBrush(wx.Brush(s["tabbar"]))
                dc.DrawRectangle(zr)
                dc.SetBrush(wx.Brush(s["tab_fg"] if active else s["sep"]))
                cx, cy2, t = zr.x + arrow_w // 2, h // 2, self.FromDIP(5)
                pts = ([wx.Point(cx + t // 2, cy2 - t), wx.Point(cx + t // 2, cy2 + t), wx.Point(cx - t, cy2)]
                       if side == "l" else
                       [wx.Point(cx - t // 2, cy2 - t), wx.Point(cx - t // 2, cy2 + t), wx.Point(cx + t, cy2)])
                dc.DrawPolygon(pts)
                zones.append(zr if active else None)
            self.arrows = tuple(zones)


class _ArchiveRow:
    """Row at the bottom of Friends/Groups that expands and collapses the archive.
    Row in the list: (ARCHIVE_ROW, unread, open?, count)."""
    id, title, pinned, muted, archived = None, N_("Archived"), False, True, False


ARCHIVE_ROW = _ArchiveRow()


class _KnownRow:
    """Separator row in Friends: the acquaintances below it (see MainFrame.is_friend).
    Row in the list: (KNOWN_ROW, 0, False, count)."""
    id, title, pinned, muted, archived = None, N_("Acquaintances"), False, True, False


KNOWN_ROW = _KnownRow()
SPECIAL_ROWS = (ARCHIVE_ROW, KNOWN_ROW)


class ChatListBox(wx.VListBox):
    """Self-drawn list: name (bold when unread), green dot after the name when
    someone is online, grey tag ('channel', 'bot'), and on the right a badge with the number
    of unread messages. No dots at the front."""

    ONLINE = "#2ea043"
    BADGE = "#3a6ad0"
    BADGE_MUTED = "#9aa7bd"

    def __init__(self, parent, owner):
        super().__init__(parent, style=wx.BORDER_NONE)
        self.owner = owner
        self.menu_row = None                      # row the right-click menu is open for
        self.SetBackgroundStyle(wx.BG_STYLE_PAINT)

    def OnMeasureItem(self, n):
        rows = self.owner.rows
        if 0 <= n < len(rows) and rows[n][0] is KNOWN_ROW:
            return self.GetCharHeight() + self.FromDIP(8)
        return self.GetCharHeight() + self.FromDIP(12)    # room for the profile photo

    def OnDrawBackground(self, dc, rect, n):
        s = self.owner.frame.scheme
        sel = self.IsSelected(n)
        dc.SetPen(wx.TRANSPARENT_PEN)
        if n == self.menu_row:                    # light tint in the accent colour: the menu is about this one
            a, b = wx.Colour(s["list_bg"]), wx.Colour(s["wave"])
            mix = lambda x, y: round(x + (y - x) * 0.2)
            bg = wx.Colour(mix(a.Red(), b.Red()), mix(a.Green(), b.Green()), mix(a.Blue(), b.Blue()))
        else:
            bg = s["tab"] if sel else s["list_bg"]
        dc.SetBrush(wx.Brush(bg))
        dc.DrawRectangle(rect)
        if sel:                                   # narrow bar on the left = current chat
            dc.SetBrush(wx.Brush(s["wave"]))
            dc.DrawRectangle(rect.x, rect.y, self.FromDIP(3), rect.height)

    def OnDrawItem(self, dc, rect, n):
        row = self.owner.rows[n]
        info, unread, online, tag = row
        s = self.owner.frame.scheme
        pad = self.FromDIP(10)
        x, cy = rect.x + pad, rect.y + rect.height // 2
        right = rect.right - pad
        if info is KNOWN_ROW:                     # "Acquaintances (12) ───": not a chat, only a separator
            f = wx.Font(self.GetFont())
            f.SetFractionalPointSize(f.GetFractionalPointSize() * 0.9)
            f.MakeItalic()
            dc.SetFont(f)
            dc.SetTextForeground(wx.Colour(s["time"]))
            label = _("Acquaintances ({n})").format(n=row[3])
            tw, th = dc.GetTextExtent(label)
            dc.DrawText(label, x, cy - th // 2)
            if x + tw + self.FromDIP(8) < right:
                dc.SetPen(wx.Pen(wx.Colour(s["sep"])))
                dc.DrawLine(x + tw + self.FromDIP(8), cy, right, cy)
            return
        if info is ARCHIVE_ROW:                   # "► Archived (3)": a click expands or collapses it
            online, tag = False, ""               # badge = unread in the archive, grey (muted)
            is_open, count = row[2], row[3]

        # profile photo (or initials) at the front; the archive row lines up with the names
        av = rect.height - self.FromDIP(6)
        if info is not ARCHIVE_ROW:
            bmp = self.owner.frame.avatars.bitmap(info, av)
            if info.archived:
                bmp = bmp.ConvertToDisabled()
            dc.DrawBitmap(bmp, x, rect.y + (rect.height - av) // 2, True)
        x += av + self.FromDIP(8)

        # badge with unread messages, aligned right
        small = wx.Font(self.GetFont())
        small.SetFractionalPointSize(small.GetFractionalPointSize() * 0.85)
        small.MakeBold()
        if unread:
            dc.SetFont(small)
            label = str(unread) if unread < 1000 else "999+"
            tw, th = dc.GetTextExtent(label)
            bw, bh = max(tw + self.FromDIP(10), th + self.FromDIP(4)), th + self.FromDIP(4)
            bx = right - bw
            dc.SetPen(wx.TRANSPARENT_PEN)
            dc.SetBrush(wx.Brush(self.BADGE_MUTED if info.muted or info.archived else self.BADGE))
            dc.DrawRoundedRectangle(bx, cy - bh // 2, bw, bh, bh / 2)
            dc.SetTextForeground(wx.WHITE)
            dc.DrawText(label, bx + (bw - tw) // 2, cy - th // 2)
            right = bx - self.FromDIP(6)

        # tag (channel / bot) in small grey
        tag_w = 0
        if tag:
            f = wx.Font(self.GetFont())
            f.SetFractionalPointSize(f.GetFractionalPointSize() * 0.85)
            dc.SetFont(f)
            tag_w = dc.GetTextExtent(" " + tag)[0]

        # name (bold when unread), shortened if it doesn't fit
        font = wx.Font(self.GetFont())
        if unread:
            font.MakeBold()
        dc.SetFont(font)
        dot = self.FromDIP(8) if online else 0
        room = max(10, right - x - tag_w - (dot + self.FromDIP(6) if online else 0))
        if info is ARCHIVE_ROW:
            font.MakeItalic()
            dc.SetFont(font)
            title = ("▼ " if is_open else "► ") + _("Archived ({n})").format(n=count)
        else:
            title = info.title                    # pinned: the grey line shows that already
        title = wx.Control.Ellipsize(title, dc, wx.ELLIPSIZE_END, room)
        tw, th = dc.GetTextExtent(title)
        grey = info is ARCHIVE_ROW or info.archived
        dc.SetTextForeground(wx.Colour(s["time"] if grey else s["list_fg"]))
        dc.DrawText(title, x, cy - th // 2)
        x += tw

        if online:                                # green dot after the name
            x += self.FromDIP(6)
            gc = wx.GraphicsContext.Create(dc)
            gc.SetPen(wx.TRANSPARENT_PEN)
            gc.SetBrush(wx.Brush(self.ONLINE))
            gc.DrawEllipse(x, cy - dot / 2, dot, dot)
            x += dot
        if tag:
            f = wx.Font(self.GetFont())
            f.SetFractionalPointSize(f.GetFractionalPointSize() * 0.85)
            dc.SetFont(f)
            dc.SetTextForeground(wx.Colour(s["time"]))
            th2 = dc.GetTextExtent(tag)[1]
            dc.DrawText(" " + tag, x, cy - th2 // 2)


class ChatList(wx.Panel):
    """Title + list of chats (Friends or Groups). A click opens the chat."""

    def __init__(self, parent, frame, title):
        super().__init__(parent)
        self.frame, self.title, self.rows, self.updating = frame, title, [], False
        self.label = wx.StaticText(self, label=title)
        lf = self.label.GetFont()
        lf.MakeBold()
        self.label.SetFont(lf)
        self.list = ChatListBox(self, self)
        self.list.Bind(wx.EVT_LISTBOX, self.on_select)
        self.list.Bind(wx.EVT_LISTBOX_DCLICK, self.on_select)
        self.list.Bind(wx.EVT_LEFT_UP, self.on_left_up)
        self.list.Bind(wx.EVT_RIGHT_DOWN, self.on_menu)
        s = wx.BoxSizer(wx.VERTICAL)
        s.Add(self.label, 0, wx.EXPAND | wx.ALL, frame.FromDIP(5))
        s.Add(self.list, 1, wx.EXPAND)
        self.SetSizer(s)

    def chat_at(self, i):
        info = self.rows[i][0] if 0 <= i < len(self.rows) else None
        return None if info in SPECIAL_ROWS else info

    def on_select(self, e):
        if not self.updating:
            i = e.GetSelection()
            if 0 <= i < len(self.rows) and self.rows[i][0] is ARCHIVE_ROW:
                self.frame.toggle_archived()
                return
            if 0 <= i < len(self.rows) and self.rows[i][0] is KNOWN_ROW:
                self.frame.request_sidebar()      # separator row: restore the selection
                return
            info = self.chat_at(i)
            if info:
                self.frame.open_chat(info)

    def on_left_up(self, e):
        """A click on the chat that is already selected (e.g. from a media tab) opens it too."""
        e.Skip()
        i = self.list.VirtualHitTest(e.GetPosition().y)   # row under the mouse (HitTest returns a window code here)
        info = self.chat_at(i)
        if info and i == self.list.GetSelection() and self.frame.view.chat is not info:
            self.frame.open_chat(info)

    def on_menu(self, e):
        i = self.list.VirtualHitTest(e.GetPosition().y)   # row under the mouse (HitTest returns a window code here)
        info = self.chat_at(i)
        if not info:
            return
        f = self.frame
        menu = wx.Menu()
        acts = [(_("&Open"), lambda: f.open_chat(info)),
                (_("Mark as &read"), lambda: f.mark_chat_read(info))]
        if not info.archived:                     # pinning applies to the normal list
            acts.append((_("&Unpin") if info.pinned else _("&Pin"), lambda: f.set_pinned(info, not info.pinned)))
        acts.append((_("Un&archive") if info.archived else _("&Archive"),
                     lambda: f.set_archived(info, not info.archived)))
        acts.append((_("&Mute"), f.mute_menu(info)) if not info.muted else f.mute_menu(info)[0])
        if info.type == "private" and info.id != f.me_id:
            acts.append((_("&Groups in common…"), lambda: f.show_common(info.id)))
            acts.append((_("&Info (whois)"), lambda: f.command(f"whois {info.id}")))
            if not info.bot:
                acts.append((_("Stop notifying when &online") if f.is_watched(info.id) else
                             _("Notify when &online"), lambda: f.toggle_watch(info)))
            blocked = getattr(info, "blocked", False)
            acts.append((_("Un&block") if blocked else _("&Block…"), lambda: f.block_user(info, not blocked)))
        acts += f.chat_menu_more(info)
        acts.append((f.delete_label(info), lambda: f.delete_chat(info)))
        for label, fn in acts:
            if isinstance(fn, list):                 # submenu: [(label, fn)]
                sub = wx.Menu()
                for sl, sfn in fn:
                    smi = sub.Append(wx.ID_ANY, sl)
                    sub.Bind(wx.EVT_MENU, lambda _, sfn=sfn: sfn(), id=smi.GetId())
                menu.AppendSubMenu(sub, label)
                continue
            mi = menu.Append(wx.ID_ANY, label)       # bind to the menu (see TabBar.on_right)
            menu.Bind(wx.EVT_MENU, lambda _, fn=fn: fn(), id=mi.GetId())
        self.list.menu_row = i
        self.list.RefreshRow(i)
        self.list.Update()                        # draw the tint before the menu takes over the loop
        try:
            self.list.PopupMenu(menu)
        finally:
            menu.Destroy()
            if self.list:
                self.list.menu_row = None
                self.list.Refresh()

    def set_rows(self, label, rows, active_id, colours=None):
        """rows: [(ChatInfo, unread, online, tag)]"""
        self.label.SetLabel(label)
        self.updating = True
        try:
            self.rows = rows
            self.list.SetItemCount(len(rows))
            sel = next((i for i, r in enumerate(rows)
                        if r[0] not in SPECIAL_ROWS and r[0].id == active_id), wx.NOT_FOUND)
            self.list.SetSelection(sel)
            self.list.RefreshAll()
        finally:
            self.updating = False


class Strip(wx.Panel):
    """Narrow bar above the input line (reply / edit)."""

    def __init__(self, parent, on_close):
        super().__init__(parent)
        self.label = wx.StaticText(self)
        close = flat_button(self, "✕", _("Cancel (Esc)"), self.FromDIP(wx.Size(28, 22)))
        close.Bind(wx.EVT_BUTTON, lambda e: on_close())
        s = wx.BoxSizer(wx.HORIZONTAL)
        s.Add(self.label, 1, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, self.FromDIP(8))
        s.Add(close, 0, wx.ALL, self.FromDIP(2))
        self.SetSizer(s)
        self.Hide()

    def set(self, text):
        self.label.SetLabel(text.replace("&", "&&"))
        self.Show()
        self.GetParent().Layout()


class PlayerStrip(wx.Panel):
    """Mini player for voice messages and audio."""

    def __init__(self, parent, frame):
        super().__init__(parent)
        self.frame = frame
        self.btn = flat_button(self, "❚❚", _("Pause / resume"), self.FromDIP(wx.Size(32, 24)))
        self.label = wx.StaticText(self)
        self.slider = wx.Slider(self, maxValue=1000, size=self.FromDIP(wx.Size(260, -1)))
        self.time = wx.StaticText(self, label="0:00 / 0:00")
        stop = flat_button(self, "■", _("Stop"), self.FromDIP(wx.Size(32, 24)))
        self.btn.Bind(wx.EVT_BUTTON, lambda e: self.toggle())
        stop.Bind(wx.EVT_BUTTON, lambda e: frame.stop_audio())
        self.slider.Bind(wx.EVT_SLIDER, lambda e: frame.player.seek(self.slider.GetValue() / 1000))
        s = wx.BoxSizer(wx.HORIZONTAL)
        s.Add(self.btn, 0, wx.ALL, 2)
        s.Add(stop, 0, wx.ALL, 2)
        s.Add(self.label, 1, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, self.FromDIP(6))
        s.Add(self.slider, 0, wx.ALIGN_CENTER_VERTICAL)
        s.Add(self.time, 0, wx.ALIGN_CENTER_VERTICAL | wx.LEFT | wx.RIGHT, self.FromDIP(8))
        self.SetSizer(s)
        self.timer = wx.Timer(self)
        self.Bind(wx.EVT_TIMER, self.tick, self.timer)
        self.Hide()

    def start(self, title):
        self.label.SetLabel("♫ " + title.replace("&", "&&"))
        self.btn.SetLabel("❚❚")
        self.Show()
        self.GetParent().Layout()
        self.timer.Start(200)

    def toggle(self):
        self.frame.player.toggle_pause()
        self.btn.SetLabel("▶" if self.frame.player.paused else "❚❚")

    def tick(self, _):
        p = self.frame.player
        if not p.active or p.finished:
            self.frame.stop_audio()
            return
        pos, total = p.progress()
        if total:
            self.slider.SetValue(int(pos / total * 1000))
        self.time.SetLabel(f"{duration_str(pos)} / {duration_str(total)}")

    def stop(self):
        self.timer.Stop()
        self.Hide()
        self.GetParent().Layout()


class Dropper(wx.FileDropTarget):
    def __init__(self, frame):
        super().__init__()
        self.frame = frame

    def OnDropFiles(self, x, y, filenames):
        wx.CallAfter(self.frame.send_files, list(filenames))
        return True


def fold(text):
    """For searching: lower case and without accents (José → jose)."""
    t = unicodedata.normalize("NFKD", text or "")
    return "".join(ch for ch in t if not unicodedata.combining(ch)).lower()


def scale_ui(win, factor):
    """Scale the fonts (and fixed button sizes) of win and all its children.
    The original is remembered the first time, so scaling does not stack.
    HTML windows (own font size), the webview and the reaction bar are skipped."""
    todo, stack = [], [win]
    while stack:                       # 1) collect all windows and remember their original
        w = stack.pop()
        if isinstance(w, (wx.html.HtmlWindow, HoverBar)) or type(w).__name__ == "WebView":
            continue
        stack.extend(w.GetChildren())
        if not hasattr(w, "_mz_font"):
            w._mz_font = wx.Font(w.GetFont())
            ms = w.GetMinSize()
            w._mz_min = (ms.width, ms.height) if (ms.width > 0 or ms.height > 0) else None
        todo.append(w)
    # 2) only then scale: a parent (e.g. the search field) also sets its font on its
    #    children, and that must not be remembered as the child's "original"
    for w in todo:
        f = wx.Font(w._mz_font)
        f.SetFractionalPointSize(w._mz_font.GetFractionalPointSize() * factor)
        w.SetFont(f)
        if w._mz_min:
            mw, mh = w._mz_min
            w.SetMinSize(wx.Size(int(mw * factor) if mw > 0 else -1, int(mh * factor) if mh > 0 else -1))
        w.InvalidateBestSize()


def flat_button(parent, label, tip=None, size=None):
    b = GenButton(parent, label=label, size=size or wx.DefaultSize, style=wx.BORDER_NONE)
    b.SetBezelWidth(1)
    b.SetUseFocusIndicator(False)
    if tip:
        b.SetToolTip(tip)
    return b


def make_dot(colour, size, hollow=False, ring=None):
    bmp = wx.Bitmap(size, size, 32)
    bmp.UseAlpha()
    dc = wx.MemoryDC(bmp)
    dc.SetBackground(wx.Brush(wx.Colour(0, 0, 0, 0)))
    dc.Clear()
    gc = wx.GraphicsContext.Create(dc)
    r, c = size * 0.32, size / 2
    if hollow:
        gc.SetPen(wx.Pen(colour, max(1, size // 10)))
        gc.SetBrush(wx.TRANSPARENT_BRUSH)
    else:
        gc.SetPen(wx.Pen(ring or colour, max(1, size // 10)))
        gc.SetBrush(wx.Brush(colour))
    gc.DrawEllipse(c - r, c - r, 2 * r, 2 * r)
    del gc
    dc.SelectObject(wx.NullBitmap)
    return bmp


# ------------------------------------------------------------ main window
