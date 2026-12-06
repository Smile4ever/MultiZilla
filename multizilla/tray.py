"""Icon in the system tray (bottom right, near the clock).

Shows the MultiZilla logo with a red badge and the number of unread messages,
and a menu with the main actions. Left-click to bring MultiZilla to the front.
"""
import os

import wx
import wx.adv
from PIL import Image, ImageDraw

from .avatars import _font
from .config import APP
from .i18n import _, ngettext

LOGO = os.path.join(os.path.dirname(os.path.abspath(__file__)), "multizilla.png")
BADGE = (229, 57, 53)


def badge_icon(px, count):
    """wx.Icon of px×px: the logo, with the number of unread messages at the bottom right."""
    big = px * 4                              # draw large and scale down = smooth edges
    try:
        with Image.open(LOGO) as logo:
            im = logo.convert("RGBA").resize((big, big), Image.LANCZOS)
    except (OSError, ValueError):
        im = Image.new("RGBA", (big, big), (85, 145, 220, 255))
    if count:
        text = str(count) if count < 10 else "9+"
        if px < 24 and count >= 10:           # too small for two characters: only the badge
            text = ""
        d = ImageDraw.Draw(im)
        h = int(big * (0.62 if text else 0.46))
        w = h if len(text) < 2 else int(h * 1.35)
        box = (big - w, big - h, big - 1, big - 1)
        d.rounded_rectangle(box, radius=h // 2, fill=BADGE + (255,),
                            outline=(255, 255, 255, 255), width=max(2, big // 24))
        if text:
            d.text(((box[0] + box[2]) / 2, (box[1] + box[3]) / 2 + big * 0.01), text,
                   fill=(255, 255, 255), anchor="mm", font=_font(int(h * 0.78)))
    im = im.resize((px, px), Image.LANCZOS)
    bmp = wx.Bitmap.FromBufferRGBA(px, px, im.tobytes())
    icon = wx.Icon()
    icon.CopyFromBitmap(bmp)
    return icon


class TrayIcon(wx.adv.TaskBarIcon):
    def __init__(self, frame):
        super().__init__()
        self.frame = frame
        self.shown = None                     # (count, tooltip) of the icon shown
        self.Bind(wx.adv.EVT_TASKBAR_LEFT_UP, lambda e: frame.bring_to_front())
        self.update(0)

    def update(self, count, chats=0):
        tip = APP if not count else (
            ngettext("{app} – {n} unread in {chats} chat", "{app} – {n} unread in {chats} chats", chats)
            if chats else _("{app} – {n} unread")).format(app=APP, n=count, chats=chats)
        if (count, tip) == self.shown:
            return
        self.shown = (count, tip)
        px = max(16, wx.SystemSettings.GetMetric(wx.SYS_SMALLICON_X, self.frame))
        self.SetIcon(badge_icon(px, count), tip)

    def CreatePopupMenu(self):
        f = self.frame
        m = wx.Menu()

        def item(label, handler, kind=wx.ITEM_NORMAL):
            mi = m.Append(wx.ID_ANY, label, kind=kind)
            self.Bind(wx.EVT_MENU, handler, mi)
            return mi

        mi = item(_("&Open {app}").format(app=APP), lambda _: f.bring_to_front())
        font = mi.GetFont()
        font.MakeBold()
        mi.SetFont(font)                      # default action (= click on the icon)
        mi = item(_("Next &unread chat"), lambda _: (f.bring_to_front(), f.next_unread()))
        mi.Enable(bool(self.shown and self.shown[0]))
        m.AppendSeparator()
        mi = item(_("Show &notifications"), lambda e: f.set_pref("notify", e.IsChecked()), wx.ITEM_CHECK)
        mi.Check(f.cfg["notify"])
        mi = item(_("&Close to the system tray"), lambda e: f.set_pref("close_to_tray", e.IsChecked()),
                  wx.ITEM_CHECK)
        mi.Check(f.cfg["close_to_tray"])
        m.AppendSeparator()
        item(_("&Quit"), lambda _: f.quit())
        return m
