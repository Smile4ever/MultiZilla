"""Profile photos of friends and groups: round, for the sidebar, the header and notifications.

Without a photo (or while it is still downloading) we draw, like Telegram, a coloured
circle with initials. Everything is cached as PNG, per size.
"""
import hashlib
import os
import re

import wx
from PIL import Image, ImageDraw, ImageFont, ImageOps

from .config import CACHEDIR
from .osutil import bold_font_candidates

AVATARDIR = os.path.join(CACHEDIR, "avatars")
os.makedirs(AVATARDIR, exist_ok=True)

# soft colours in Telegram's style (red, orange, purple, green, cyan, blue, pink)
COLOURS = [(229, 109, 99), (240, 160, 75), (150, 120, 220), (90, 175, 105),
           (80, 175, 195), (85, 145, 220), (225, 110, 160)]


def photo_path(chat_id, photo_id):
    """Where the (small) profile photo of a chat is downloaded to."""
    return os.path.join(AVATARDIR, f"{chat_id}_{photo_id}.jpg")


def initials(title):
    words = re.findall(r"[^\W_]+", title or "")
    if not words:
        return "?"
    return (words[0][0] + (words[1][0] if len(words) > 1 else "")).upper()


def _font(px):
    for name in bold_font_candidates():            # Segoe UI, Helvetica, DejaVu, … depending on the system
        if not name:
            continue
        try:
            return ImageFont.truetype(name, px)
        except OSError:
            pass
    return ImageFont.load_default(px)


def make_round(chat_id, title, src, px, saved=False):
    """Round PNG of px×px: the photo src, or initials on a colour if src is None.
    saved: bookmark icon for "Saved Messages". Returns the path."""
    if src:
        key = os.path.splitext(os.path.basename(src))[0]
    else:
        key = f"{chat_id}_{'saved' if saved else hashlib.md5((title or '').encode()).hexdigest()[:8]}"
    dst = os.path.join(AVATARDIR, f"r2_{px}_{key}.png")   # r2: version of the drawing
    if os.path.exists(dst):
        return dst
    big = px * 4                              # draw large and scale down = smooth edges
    mask = Image.new("L", (big, big), 0)
    ImageDraw.Draw(mask).ellipse((0, 0, big - 1, big - 1), fill=255)
    im = None
    if src:
        try:
            with Image.open(src) as photo:
                im = ImageOps.fit(photo.convert("RGB"), (big, big), Image.LANCZOS).convert("RGBA")
        except (OSError, ValueError):
            im = None                         # broken file: initials then
    if im is None:
        colour = (85, 145, 220) if saved else COLOURS[abs(chat_id or 0) % len(COLOURS)]
        im = Image.new("RGBA", (big, big), colour + (255,))
        d = ImageDraw.Draw(im)
        if saved:                             # bookmark
            w, h, x0, y0 = big * .34, big * .44, big * .33, big * .28
            d.polygon([(x0, y0), (x0 + w, y0), (x0 + w, y0 + h), (x0 + w / 2, y0 + h * .72), (x0, y0 + h)],
                      fill=(255, 255, 255))
        else:
            text = initials(title)
            d.text((big / 2, big / 2), text, fill=(255, 255, 255), anchor="mm",
                   font=_font(int(big * (0.48 if len(text) < 2 else 0.42))))
    im.putalpha(mask)
    im = im.resize((px, px), Image.LANCZOS)
    tmp = dst + ".tmp"
    im.save(tmp, "PNG")
    os.replace(tmp, dst)
    return dst


class Avatars:
    """Cache of round profile photos for the interface. Asks the backend once for missing
    photos and calls frame.on_avatar(chat_id) when one has arrived."""

    def __init__(self, frame):
        self.frame = frame
        self.bitmaps = {}
        self.asked = set()

    def photo(self, info):
        """Path of the downloaded profile photo, or None (and then it is requested)."""
        pid = getattr(info, "photo_id", None)
        if not pid or info.id is None:
            return None
        path = photo_path(info.id, pid)
        if os.path.exists(path):
            return path
        backend = self.frame.backend
        if (info.id, pid) not in self.asked and backend and hasattr(backend, "avatar"):
            self.asked.add((info.id, pid))
            backend.avatar(info.id, lambda p, cid=info.id: p and self.frame.on_avatar(cid))
        return None

    def png(self, info, px):
        return make_round(info.id, info.title, self.photo(info), px,
                          saved=info.id is not None and info.id == self.frame.me_id)

    def bitmap(self, info, px):
        src = self.photo(info)
        key = (info.id, src, info.title, px)
        bmp = self.bitmaps.get(key)
        if bmp is None:
            if len(self.bitmaps) > 2000:
                self.bitmaps.clear()
            bmp = self.bitmaps[key] = wx.Bitmap(self.png(info, px), wx.BITMAP_TYPE_PNG)
        return bmp

    def icon(self, info, px=64):
        """wx.Icon for a notification."""
        icon = wx.Icon()
        icon.CopyFromBitmap(self.bitmap(info, px))
        return icon
