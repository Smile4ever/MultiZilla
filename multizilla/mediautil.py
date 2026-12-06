"""Scaling images, drawing waveforms and playing audio."""
import hashlib
import html
import os
import plistlib
import re
import threading

from PIL import Image, ImageDraw, ImageFont, ImageOps

from .config import CACHEDIR
from .osutil import emoji_font_candidates
from .i18n import fmt_number

# Stored thumbnails are large (sharp on high-DPI screens and when enlarged); the size
# on screen is decided at render time by media_size(), from the text size, the DPI and
# the width of the message window.
SRC_MAX = 1280                 # stored photo thumbnails (longest side)
STICKER_SRC = 512              # stored stickers
MAX_W, MAX_H = SRC_MAX, SRC_MAX
STICKER = STICKER_SRC

# Display boxes in pixels at the default text size (10 pt) and 100 % DPI.
BOXES = {"photo": (440, 400), "video": (440, 400), "gif": (360, 320),
         "videonote": (240, 240), "sticker": (180, 180)}
_disp_cache = {}


def fit(w, h, max_w=MAX_W, max_h=MAX_H):
    if not w or not h:
        return max_w, max_h
    s = min(max_w / w, max_h / h, 1.0)
    return max(1, int(w * s)), max(1, int(h * s))


def media_size(kind, w, h, k=1.0, max_w=None, box=None, upscale=1.0, max_h=None):
    """Size on screen for an image of w × h: within the box for this kind (scaled by k,
    the text size/DPI factor), at most max_w wide and max_h high. Small images are enlarged by at
    most `upscale` (video thumbnails from Telegram are small; photos are not)."""
    bw, bh = box or BOXES.get(kind, BOXES["photo"])
    bw, bh = bw * k, bh * k
    if max_w:
        bw = min(bw, max_w)
    if max_h:
        bh = min(bh, max_h)
    s = min(bw / w, bh / h, upscale)
    return max(1, round(w * s)), max(1, round(h * s))


def make_thumb(src, dst, max_w=MAX_W, max_h=MAX_H, play=False, label=None, round_=False):
    """Scales src to dst (PNG/JPEG by extension). Returns (w, h)."""
    with Image.open(src) as im:
        if im.format == "JPEG":
            im.draft("RGB", (max_w, max_h))      # decode at reduced size: much faster
        im = ImageOps.exif_transpose(im)
        if getattr(im, "n_frames", 1) > 1:
            im.seek(0)
        im = im.convert("RGBA")
        im.thumbnail((max_w, max_h), Image.LANCZOS)
        if round_:
            _round(im)
        if play:
            _draw_play(im, label)
        if dst.lower().endswith((".jpg", ".jpeg")):
            bg = Image.new("RGB", im.size, (255, 255, 255))
            bg.paste(im, mask=im.split()[3])
            bg.save(dst, quality=90)
        else:
            im.save(dst)
        return im.size


def display_image(src, w, h, play=False, label=None, round_=False):
    """src scaled to exactly w × h (wx.html scales poorly itself), with the play button,
    duration label or round mask drawn at that size. Cached on disk; returns the path.
    Without anything to change, src itself."""
    try:
        st = os.stat(src)
    except OSError:
        return src
    key = (src, st.st_mtime_ns, w, h, play, label, round_)
    path = _disp_cache.get(key)
    if path and os.path.exists(path):
        return path
    if not (play or round_):
        try:
            with Image.open(src) as im:
                if im.size == (w, h):
                    _disp_cache[key] = src
                    return src
        except Exception:
            return src
    digest = hashlib.md5(repr(key).encode()).hexdigest()[:20]
    alpha = round_ or src.lower().endswith(".png")
    path = os.path.join(CACHEDIR, "disp", f"{digest}.{'png' if alpha else 'jpg'}")
    if not os.path.exists(path):
        try:
            with Image.open(src) as im:
                if im.format == "JPEG":
                    im.draft("RGB", (w, h))
                im = im.convert("RGBA")
                im = im.resize((w, h), Image.LANCZOS)
            if round_:
                _round(im)
            if play:
                _draw_play(im, label)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            if alpha:
                im.save(path)
            else:
                im.convert("RGB").save(path, quality=90)
        except Exception:
            return src
    _disp_cache[key] = path
    return path


def prune_cache(days=45):
    """Clean up in the background: display images not made for `days` days (they are made
    again when needed) and thumbnails from before version t2 (small, overlay baked in)."""
    def go():
        import time
        old = time.time() - days * 86400
        disp = os.path.join(CACHEDIR, "disp")
        try:
            for e in os.scandir(disp) if os.path.isdir(disp) else ():
                if e.is_file() and e.stat().st_mtime < old:
                    os.remove(e.path)
            for e in os.scandir(CACHEDIR):
                n = e.name
                if e.is_file() and (n.startswith("t_") or (n.startswith("stk_") and n.endswith(".png"))):
                    os.remove(e.path)
        except OSError:
            pass
    threading.Thread(target=go, daemon=True).start()


def spacer_png():
    """1 × 1 transparent PNG (exact gaps in wx.html, where &nbsp; depends on the font)."""
    path = os.path.join(CACHEDIR, "spacer.png")
    if not os.path.exists(path):
        Image.new("RGBA", (1, 1), (0, 0, 0, 0)).save(path)
    return path


def _round(im):
    """Round mask (video messages), drawn 4× for a smooth edge."""
    k = 4
    mask = Image.new("L", (im.width * k, im.height * k), 0)
    ImageDraw.Draw(mask).ellipse((0, 0, im.width * k - 1, im.height * k - 1), fill=255)
    im.putalpha(mask.resize(im.size, Image.LANCZOS))


def _font(px):
    try:
        return ImageFont.load_default(size=px)
    except TypeError:                           # Pillow < 10.1
        return ImageFont.load_default()


def _draw_play(im, label):
    d = ImageDraw.Draw(im, "RGBA")
    r = max(14, min(im.width, im.height) // 8)
    cx, cy = im.width // 2, im.height // 2
    d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(0, 0, 0, 140))
    t = r * 0.55
    d.polygon([(cx - t * 0.6, cy - t), (cx - t * 0.6, cy + t), (cx + t, cy)], fill=(255, 255, 255, 235))
    if label:
        fs = max(11, min(im.width, im.height) // 18)
        font = _font(fs)
        x0, y0, x1, y1 = d.textbbox((0, 0), label, font=font)
        pad = max(3, fs // 3)
        bw, bh = x1 - x0 + 2 * pad, y1 - y0 + 2 * pad
        m = max(4, fs // 2)
        box = (m, im.height - m - bh, m + bw, im.height - m)
        d.rounded_rectangle(box, radius=pad, fill=(0, 0, 0, 150))
        d.text((box[0] + pad - x0, box[1] + pad - y0), label, font=font, fill=(255, 255, 255, 255))


def duration_str(sec):
    sec = int(sec or 0)
    return f"{sec // 3600}:{sec % 3600 // 60:02}:{sec % 60:02}" if sec >= 3600 else f"{sec // 60}:{sec % 60:02}"


def size_str(n):
    if not n:
        return ""
    for unit in ("B", "KB", "MB", "GB"):
        if n < 1024 or unit == "GB":
            return f"{n:.0f} {unit}" if unit == "B" else f"{fmt_number(n, 1)} {unit}"
        n /= 1024


def waveform_png(waveform, colour, seed, bars=40, bar_w=3, gap=2, height=24):
    """Draws a voice message waveform (Telegram delivers 5-bit values 0..31)."""
    if not waveform:
        h = int(hashlib.md5(str(seed).encode()).hexdigest(), 16)
        waveform = [((h >> (i % 120)) & 31) // 2 + 4 for i in range(bars)]
    n = len(waveform)
    vals = [max(waveform[int(i * n / bars):max(int(i * n / bars) + 1, int((i + 1) * n / bars))]) for i in range(bars)]
    key = hashlib.md5(f"{vals}{colour}{bar_w}{height}".encode()).hexdigest()[:16]
    path = os.path.join(CACHEDIR, f"wave_{key}.png")
    if not os.path.exists(path):
        w = bars * (bar_w + gap)
        im = Image.new("RGBA", (w, height), (0, 0, 0, 0))
        d = ImageDraw.Draw(im)
        col = tuple(int(colour.lstrip("#")[i:i + 2], 16) for i in (0, 2, 4)) + (255,)
        for i, v in enumerate(vals):
            bh = max(2, int(v / 31 * (height - 2)))
            x = i * (bar_w + gap)
            d.rounded_rectangle((x, height - bh, x + bar_w - 1, height - 1), radius=1, fill=col)
        im.save(path)
    return path, bars * (bar_w + gap), height


def play_icon(colour, playing, size=26):
    """Round play/stop icon for voice messages (drawn 4x for anti-aliasing)."""
    path = os.path.join(CACHEDIR, f"btn_{colour.lstrip('#')}_{int(playing)}_{size}.png")
    if not os.path.exists(path):
        k = 4
        S = size * k
        im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
        d = ImageDraw.Draw(im)
        col = tuple(int(colour.lstrip("#")[i:i + 2], 16) for i in (0, 2, 4)) + (255,)
        d.ellipse((0, 0, S - 1, S - 1), fill=col)
        c = S / 2
        if playing:
            w = S * 0.11
            d.rectangle((c - 2.2 * w, c - 2.4 * w, c - 0.7 * w, c + 2.4 * w), fill=(255, 255, 255, 255))
            d.rectangle((c + 0.7 * w, c - 2.4 * w, c + 2.2 * w, c + 2.4 * w), fill=(255, 255, 255, 255))
        else:
            t = S * 0.24
            d.polygon([(c - t * 0.7, c - t), (c - t * 0.7, c + t), (c + t, c)], fill=(255, 255, 255, 255))
        im.resize((size, size), Image.LANCZOS).save(path)
    return path, size


# ------------------------------------------------------------------ emoji
_BMP = ("☀☁☂☃☄★☎☑☔☕☘☝☠☢☣☦☪☮☯☸☹☺♀♂♥♦♨♻♿⚓⚔⚖⚙⚛⚠⚡⚪⚫⚽⚾⛄⛅⛔⛪⛲⛳⛵⛺⛽"
        "✂✅✈✉✊✋✌✍✏✒✔✖✝✡✨✳✴❄❇❌❎❓❔❕❗❣❤➕➖➗➡⬅⬆⬇⬛⬜⭐⭕⌚⌛⏰⏳⏩⏪")
_E = f"(?:[\U0001F000-\U0001FAFF]|[{_BMP}])\ufe0f?[\U0001F3FB-\U0001F3FF]?"
EMOJI_RE = re.compile(f"{_E}(?:\u200d{_E})*")
_EMOJI_DIR = os.path.join(CACHEDIR, "emoji")
_emoji_font = None
_emoji_cache = {}


# ------------------------------------------------- emesene emoticons (GPL-3)
EMESENE_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "themes", "emesene")
_style = "windows"          # "windows" = Segoe UI Emoji, "emesene" = emoticons from emesene where possible

# Unicode emoji → file in themes/emesene (whatever is missing stays Windows emoji)
_EMESENE_FOR = {}
for _file, _chars in {
    "face-smile": "😀😃😄😊🙂☺", "face-laugh": "😁😆😂🤣😅", "face-wink": "😉",
    "face-crying": "😢😭", "face-sad": "☹🙁😞😔", "face-angry": "😠😡🤬", "face-cool": "😎",
    "face-angel": "😇", "face-devilish": "😈👿", "face-embarrassed": "😳", "face-glasses": "🤓",
    "face-kiss": "😘😗😚😙💋", "face-plain": "😐😑", "face-raspberry": "😛😜😝🤪",
    "face-rolling": "🙄", "face-sarcastic": "😏", "face-sick": "🤢🤮🤒😷",
    "face-surprise": "😮😯😲😱", "face-teeth": "😬", "face-tired": "😴😪🥱",
    "face-uncertain": "😕", "face-worried": "😟😥😰", "face-zipped": "🤐", "face-party": "🥳🎉",
    "good": "👍", "bad": "👎", "love": "❤♥💖💗💓❣", "love-over": "💔", "hugleft": "🤗",
    "hifive": "🙌", "secret": "🤫", "airplane": "✈🛫", "beer": "🍺🍻", "bomb": "💣",
    "cake": "🎂🍰", "camera": "📷📸", "car": "🚗", "cat": "🐱🐈", "cigarette": "🚬",
    "clock": "🕐⏰", "clown": "🤡", "coffee": "☕", "coins": "💰🪙", "computer": "💻",
    "console": "🎮", "cow": "🐮🐄", "dog": "🐶🐕", "drink": "🍸🍹", "ghost": "👻", "goat": "🐐",
    "island": "🏝🌴", "lamp": "💡", "mail": "✉📧", "mobile": "📱", "moon": "🌙", "music": "🎵🎶",
    "phone": "☎📞", "pizza": "🍕", "plate": "🍽", "present": "🎁", "rain": "🌧", "umbrella": "☂☔",
    "rainbow": "🌈", "rose": "🌹", "rose-dead": "🥀", "sheep": "🐑", "snail": "🐌",
    "soccerball": "⚽", "star": "⭐🌟", "sun": "☀🌞", "turtle": "🐢", "tv": "📺", "video": "🎥🎬",
    "bunny": "🐰🐇", "bat": "🦇", "c10ud": "☁", "bowl": "🍜🥣", "boy": "👦♂", "girl": "👧♀", "can": "🥫",
}.items():
    for _c in _chars:
        _EMESENE_FOR[_c] = _file + ".png"


def _load_smileys():
    """Text smileys (":)", ":D", …) from Emoticons.plist, longest first."""
    try:
        with open(os.path.join(EMESENE_DIR, "Emoticons.plist"), "rb") as f:
            data = plistlib.load(f)["Emoticons"]
    except Exception:
        return {}, None
    table = {}
    for file, info in data.items():
        for eq in info.get("Equivalents", []):
            table[html.escape(eq, quote=False)] = file       # in HTML it is e.g. &gt;:(
    keys = sorted(table, key=len, reverse=True)
    # only as a separate word: not in the middle of a URL or text such as "a:b"
    rx = re.compile(r"(?<!\S)(" + "|".join(map(re.escape, keys)) + r")(?!\S)") if keys else None
    return table, rx


_SMILEYS, _SMILEY_RE = {}, None


def set_emoji_style(style):
    global _style, _SMILEYS, _SMILEY_RE
    _style = style if style in ("windows", "emesene") else "windows"
    if _style == "emesene" and _SMILEY_RE is None:
        _SMILEYS, _SMILEY_RE = _load_smileys()


def sharp_size(native, px):
    """Pixel art (emesene: 24×24) is only sharp at its own size or a multiple of it.
    If px is close enough to that (±35 %), that size; otherwise px (smooth)."""
    k = max(1, round(px / native))
    return native * k if abs(native * k - px) <= px * 0.35 else px


def _svg_png(svg, px, path):
    """Renders svg at px × px to the PNG file path (nanosvg via wx.svg, no GUI needed)."""
    import wx.svg
    img = wx.svg.SVGimage.CreateFromFile(svg)
    scale = px / max(img.width, img.height)
    raw = img.Rasterize((px - img.width * scale) / 2, (px - img.height * scale) / 2, scale, px, px)
    os.makedirs(_EMOJI_DIR, exist_ok=True)
    Image.frombytes("RGBA", (px, px), bytes(raw)).save(path)


def _emesene_png(file, px):
    """(path, size) of an emesene emoticon at px pixels, or None. At its own size (24)
    the original pixel work; otherwise the bundled SVG (tools/emesene_svg.py), sharp at
    any size. Without SVG: the PNG at a multiple of its size (see sharp_size)."""
    src = os.path.join(EMESENE_DIR, file)
    if not os.path.exists(src):
        return None
    try:
        with Image.open(src) as im:
            native = max(im.size)
    except Exception:
        return None
    svg = os.path.splitext(src)[0] + ".svg"
    if px != native and os.path.exists(svg):
        path = os.path.join(_EMOJI_DIR, f"emesene3_{os.path.splitext(file)[0]}_{px}.png")
        if not os.path.exists(path):
            try:
                _svg_png(svg, px, path)
            except Exception:
                return None
        return path, px
    size = sharp_size(native, px)
    path = os.path.join(_EMOJI_DIR, f"emesene2_{os.path.splitext(file)[0]}_{size}.png")
    if not os.path.exists(path):
        try:
            im = Image.open(src).convert("RGBA")
            sq = Image.new("RGBA", (native, native), (0, 0, 0, 0))
            sq.paste(im, ((native - im.width) // 2, (native - im.height) // 2))
            os.makedirs(_EMOJI_DIR, exist_ok=True)
            # multiple: hard pixels (NEAREST); otherwise as smooth as possible (LANCZOS)
            how = Image.NEAREST if size % native == 0 else Image.LANCZOS
            (sq if size == native else sq.resize((size, size), how)).save(path)
        except Exception:
            return None
    return path, size


def _load_emoji_font():
    """The system's colour emoji: Segoe UI Emoji (Windows), Apple Color Emoji (macOS)
    or Noto Color Emoji (Linux). False if there is none."""
    for path, size in emoji_font_candidates():
        try:
            return ImageFont.truetype(path, size)
        except OSError:
            continue
    return False


def emoji_png(cluster, px):
    """Path of the emoji as PNG (see emoji_img), or None."""
    found = emoji_img(cluster, px)
    return found[0] if found else None


def _emesene_base(cluster):
    """The first character of an emoji sequence, without variation selector or skin tone."""
    base = cluster.split("\u200d")[0].replace("\ufe0f", "")
    return re.sub("[\U0001F3FB-\U0001F3FF]", "", base) or cluster[0]


def emoji_img(cluster, px):
    """Emoji as (path, size): an emesene emoticon (if that style is on and there is one, at a
    sharp size near px), otherwise Segoe UI Emoji at px. Combined sequences show the
    first character. None if it fails."""
    global _emoji_font
    base = _emesene_base(cluster)
    if _style == "emesene" and base in _EMESENE_FOR:
        key = ("emesene", base, px)
        if key not in _emoji_cache:
            _emoji_cache[key] = _emesene_png(_EMESENE_FOR[base], px)
        if _emoji_cache[key]:
            return _emoji_cache[key]
    key = (base, px)
    if key in _emoji_cache:
        return _emoji_cache[key] and (_emoji_cache[key], px)
    path = os.path.join(_EMOJI_DIR, "_".join(f"{ord(c):x}" for c in base) + f"_{px}.png")
    if not os.path.exists(path):
        try:
            if _emoji_font is None:
                _emoji_font = _load_emoji_font()
            if not _emoji_font:
                raise OSError("no colour emoji font found")
            size = _emoji_font.size              # Segoe 96, Apple 96/160, Noto 109
            im = Image.new("RGBA", (size * 2, size * 2), (0, 0, 0, 0))
            ImageDraw.Draw(im).text((size // 4, size // 6), base, font=_emoji_font, embedded_color=True)
            box = im.getbbox()
            if not box:
                _emoji_cache[key] = None
                return None
            im = im.crop(box)
            side = max(im.size)
            sq = Image.new("RGBA", (side, side), (0, 0, 0, 0))
            sq.paste(im, ((side - im.width) // 2, (side - im.height) // 2))
            os.makedirs(_EMOJI_DIR, exist_ok=True)
            sq.resize((px, px), Image.LANCZOS).save(path)
        except Exception:
            _emoji_cache[key] = None
            return None
    _emoji_cache[key] = path
    return path, px


_TAG_RE = re.compile(r"(<[^>]*>)")
_native = False         # web page: Windows-style emoji as text (the browser draws them in colour)
_scale = 1.0            # web page: device pixels per CSS pixel (sharp images on high-DPI screens)


def set_web_mode(native, scale=1.0):
    global _native, _scale
    _native, _scale = bool(native), max(1.0, float(scale or 1.0))


def emojify(html_text, px, to_url):
    """Replaces emoji (and in emesene style also text smileys) in HTML text, not in tags,
    with inline colour images."""
    smileys = _style == "emesene" and _SMILEY_RE is not None
    if not html_text or not (EMOJI_RE.search(html_text) or smileys):
        return html_text
    dev = round(px * _scale)                     # drawn at device pixels, shown at px

    def img(found, alt):
        path, size = found                       # emesene: its own (sharp) size
        size = round(size / _scale)
        return f'<img src="{to_url(path)}" width="{size}" height="{size}" align="absmiddle" alt="{alt}">'

    def repl(m):
        e = m.group(0)
        if _native and not (_style == "emesene" and _emesene_base(e) in _EMESENE_FOR):
            return f'<span class="e" style="font-size:{round(px * 0.82)}px">{e}</span>'
        found = emoji_img(e, dev)
        return img(found, e) if found else e

    def repl_smiley(m):
        found = _emesene_png(_SMILEYS[m.group(1)], dev)
        return img(found, m.group(1)) if found else m.group(0)

    out, in_link = [], False
    for p in _TAG_RE.split(html_text):
        if p.startswith("<"):
            low = p[:3].lower()
            in_link = True if low.startswith("<a ") or low == "<a>" else False if low.startswith("</a") else in_link
            out.append(p)
            continue
        p = EMOJI_RE.sub(repl, p)
        if smileys and not in_link:
            p = _SMILEY_RE.sub(repl_smiley, p)
        out.append(p)
    return "".join(out)


class AudioPlayer:
    """Plays one file at a time via soundfile + sounddevice."""

    def __init__(self):
        self.key = None
        self.title = ""
        self.data = None
        self.sr = 1
        self.pos = 0
        self.paused = False
        self.stream = None
        self.lock = threading.Lock()

    @property
    def active(self):
        return self.stream is not None

    @staticmethod
    def decode(path):
        """Decode completely (slow for long files): call this in a background thread."""
        import soundfile
        return soundfile.read(path, dtype="float32", always_2d=True)

    def play(self, path, key, title=""):
        self.start(self.decode(path), key, title)

    def start(self, decoded, key, title=""):
        import sounddevice
        self.stop()
        data, sr = decoded
        with self.lock:
            self.data, self.sr, self.pos, self.paused = data, sr, 0, False
            self.key, self.title = key, title
        self.stream = sounddevice.OutputStream(samplerate=sr, channels=data.shape[1],
                                               callback=self._callback, finished_callback=self._finished)
        self.stream.start()

    def _callback(self, outdata, frames, _time, _status):
        import sounddevice
        with self.lock:
            if self.data is None:
                raise sounddevice.CallbackStop
            if self.paused:
                outdata.fill(0)
                return
            chunk = self.data[self.pos:self.pos + frames]
            n = len(chunk)
            outdata[:n] = chunk
            outdata[n:] = 0
            self.pos += n
        if n < frames:
            raise sounddevice.CallbackStop

    def _finished(self):
        with self.lock:
            self.data = None

    @property
    def finished(self):
        return self.stream is not None and self.data is None

    def toggle_pause(self):
        self.paused = not self.paused

    def seek(self, frac):
        with self.lock:
            if self.data is not None:
                self.pos = int(max(0.0, min(1.0, frac)) * len(self.data))

    def progress(self):
        with self.lock:
            total = len(self.data) / self.sr if self.data is not None else 0
            return self.pos / self.sr, total

    def stop(self):
        s, self.stream = self.stream, None
        if s is not None:
            try:
                s.abort()
                s.close()
            except Exception:
                pass
        with self.lock:
            self.data = None
        self.key = None
