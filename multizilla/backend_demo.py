"""Offline demo backend with the same interface as TelegramBackend.

Generates made-up chats, photos and voice messages so the interface can be tested
without a Telegram account (python -m multizilla --demo).
"""
import datetime as dt
import os
import random
import shutil
import time

import numpy as np
import soundfile
import wx
from PIL import Image, ImageDraw

from . import avatars
from .config import CACHEDIR
from .mediautil import duration_str, make_thumb, size_str
from .model import URL_RE, ChatInfo, Media, Member, Msg, plain_to_html
from .i18n import _, fmt_int

DEMO = os.path.join(CACHEDIR, "demo")
ME_ID = 1


def _ago(days=0, hm="12:00"):
    h, m = map(int, hm.split(":"))
    d = dt.datetime.now().astimezone() - dt.timedelta(days=days)
    return d.replace(hour=h, minute=m, second=0, microsecond=0)


def _make_photo(name, w, h, c1, c2, shape):
    path = os.path.join(DEMO, name)
    if os.path.exists(path):
        return path
    im = Image.new("RGB", (w, h))
    px = im.load()
    for y in range(h):
        t = y / h
        col = tuple(int(c1[i] * (1 - t) + c2[i] * t) for i in range(3))
        for x in range(w):
            px[x, y] = col
    d = ImageDraw.Draw(im)
    if shape == "sun":
        d.ellipse((w * .62, h * .12, w * .82, h * .12 + w * .2), fill=(255, 220, 120))
        d.polygon([(0, h), (w * .3, h * .55), (w * .55, h), ], fill=(40, 70, 50))
        d.polygon([(w * .35, h), (w * .7, h * .5), (w, h * .8), (w, h)], fill=(30, 55, 40))
    elif shape == "bird":
        d.rectangle((0, h * .78, w, h), fill=(70, 110, 60))
        d.line((w * .45, h * .78, w * .47, h * .45), fill=(60, 60, 60), width=6)
        d.ellipse((w * .40, h * .30, w * .62, h * .50), fill=(150, 160, 170))
        d.ellipse((w * .55, h * .20, w * .66, h * .31), fill=(170, 180, 190))
        d.polygon([(w * .66, h * .25), (w * .80, h * .27), (w * .66, h * .28)], fill=(220, 170, 60))
    elif shape == "person":                   # silhouette for profile photos
        d.ellipse((w * .32, h * .18, w * .68, h * .54), fill=(245, 225, 205))
        d.ellipse((w * .14, h * .60, w * .86, h * 1.3), fill=(60, 90, 140))
    elif shape == "bike":
        for cx in (w * .3, w * .7):
            d.ellipse((cx - w * .15, h * .45, cx + w * .15, h * .45 + w * .3), outline=(30, 30, 30), width=8)
        d.line((w * .3, h * .45 + w * .15, w * .5, h * .5, w * .7, h * .45 + w * .15), fill=(200, 40, 40), width=8)
    im.save(path, quality=90)
    return path


def _make_voice(name, seconds, seed):
    path = os.path.join(DEMO, name)
    rnd = np.random.default_rng(seed)
    sr = 24000
    t = np.arange(int(sr * seconds)) / sr
    env = np.zeros_like(t)
    pos = 0.1
    while pos < seconds - 0.3:                     # "syllables"
        ln = rnd.uniform(0.12, 0.35)
        mask = (t >= pos) & (t < pos + ln)
        env[mask] = np.sin(np.pi * (t[mask] - pos) / ln) * rnd.uniform(0.4, 1.0)
        pos += ln + rnd.uniform(0.03, 0.25)
    f0 = 140 + 30 * np.sin(2 * np.pi * 0.7 * t)
    phase = 2 * np.pi * np.cumsum(f0) / sr
    sig = (np.sin(phase) + 0.5 * np.sin(2 * phase) + 0.25 * np.sin(3 * phase)) * env * 0.25
    if not os.path.exists(path):
        soundfile.write(path, sig.astype("float32"), sr)
    chunks = np.array_split(np.abs(sig), 64)
    peak = max(c.max() for c in chunks) or 1
    return path, [int(c.max() / peak * 31) for c in chunks]



def demo_contacts():
    """Made-up Google Contacts for the demo, with fixed coordinates (no lookups)."""
    def c(name, phone, addr, ll, **kw):
        d = {"name": name, "phones": [phone] if phone else [], "emails": [], "birthday": "", "org": "", "note": "",
             "addresses": [{"label": "Home", "text": addr, "coords": list(ll)}] if addr else []}
        d.update(kw)
        return d
    return [
        c("Anna Peeters", "+32 470 12 34 56", "Korenmarkt 1, 9000 Gent", (51.0545, 3.7215),
          birthday="1990-04-12", emails=["anna@example.org"]),
        c("Karel", "", "Veldstraat 10, 9000 Gent", (51.0505, 3.7230), org="Ghent Cycling Club"),
        c("Sofie", "", "Grote Markt 1, 8000 Brugge", (51.2085, 3.2247), birthday="1985-02-03"),
        c("Mum", "+32 9 000 00 00", "Kerkstraat 5, 9050 Gentbrugge", (51.0400, 3.7600)),
        c("Dad", "", "Kerkstraat 5, 9050 Gentbrugge", (51.0400, 3.7600)),
        c("Grandma Jeanne", "", "Meir 50, 2000 Antwerpen", (51.2180, 4.4090)),
        c("Aunt Lisa", "", "Rue Neuve 20, 1000 Brussels", (50.8520, 4.3560)),
    ]

class DemoBackend:
    is_demo = True

    def __init__(self, ui):
        self.ui = ui
        self.my_name = "Alex"
        self.chats, self.msgs, self.members, self.headers = {}, {}, {}, {}
        self.next_id = 1000
        self.timer = None

    # ---------------------------------------------------------------- setup
    def start(self):
        os.makedirs(DEMO, exist_ok=True)
        self._build()
        wx.CallAfter(self.ui.on_state, _("demo mode · not connected to Telegram"), True)
        wx.CallAfter(self.ui.on_ready, self.my_name, None, ME_ID, list(self.chats.values()))
        self.timer = wx.Timer()
        self.timer.Bind(wx.EVT_TIMER, lambda e: self._live())
        self.timer.Start(14000)

    def shutdown(self):
        if self.timer:
            self.timer.Stop()

    def _photo(self, chat, mid, name, w, h, c1, c2, shape, label=None):
        src = _make_photo(name, w, h, c1, c2, shape)
        thumb = os.path.join(CACHEDIR, f"t2_demo_{abs(chat)}_{mid}.jpg")
        tw, th = make_thumb(src, thumb)
        md = Media("photo", label or _("Photo"), size=os.path.getsize(src))
        md.thumb, md.w, md.h, md.path = thumb, tw, th, src
        return md

    def _video(self, chat, mid, name, secs, size):
        """Video with a small preview, as Telegram sends it (about 320 px)."""
        src = _make_photo(name, 320, 180, (120, 170, 210), (70, 110, 70), "bike")
        thumb = os.path.join(CACHEDIR, f"t2_demo_{abs(chat)}_{mid}.jpg")
        tw, th = make_thumb(src, thumb)
        label = _("Video · {duration} · {size}").format(duration=duration_str(secs), size=size_str(size))
        md = Media("video", label, duration=secs, size=size)
        md.thumb, md.w, md.h = thumb, tw, th
        return md

    def _voice(self, name, secs, seed):
        path, wf = _make_voice(name, secs, seed)
        return Media("voice", _("Voice message"), duration=secs, waveform=wf, path=path, size=os.path.getsize(path))

    def _m(self, chat, uid, nick, when, text="", **kw):
        self.next_id += 1
        out = uid == ME_ID
        m = Msg(id=self.next_id, chat_id=chat, date=when, nick=self.my_name if out else nick, sender_id=uid,
                html_text=plain_to_html(text), plain=text, out=out,
                mentioned=(not out and "@alex" in text.lower()), status="read" if out else None,
                links=URL_RE.findall(text or ""), **kw)
        self.msgs.setdefault(chat, []).append(m)
        return m

    def _build(self):
        F, B, A, T = -101, -102, 201, -103
        self.chats = {
            F: ChatInfo(F, "Family", "group", unread=1, mentions=1, pinned=True),
            B: ChatInfo(B, "Ghent Cycling Club", "supergroup", unread=4, username="ghentcycling"),
            A: ChatInfo(A, "Anna Peeters", "private", unread=2, user_id=A, username="annap"),
            T: ChatInfo(T, "Tech News", "channel", can_send=False, username="technews_demo"),
            ME_ID: ChatInfo(ME_ID, _("Saved Messages"), "private", user_id=ME_ID),
        }
        self.chats[A].online = True
        self.chats[A].phone = "32470123456"      # links to the demo contact by phone number
        for cid in (F, B, A, T):                 # these have a profile photo, the rest initials
            self.chats[cid].photo_id = 1
        for i, name in enumerate(["Work – team", "Kerkstraat neighbours", "Karel", "Sofie", "DIY group"]):
            cid = 300 + i if name in ("Karel", "Sofie") else -200 - i
            self.chats[cid] = ChatInfo(cid, name, "group" if cid < 0 else "private", user_id=cid if cid > 0 else None)
            self.chats[cid].online = name == "Karel"
        for cid, name, typ in [(-210, "Old class 6B", "group"), (-211, "Ghent Bargains", "channel"),
                               (310, "Jan (landlord)", "private")]:    # already archived
            self.chats[cid] = ChatInfo(cid, name, typ, can_send=typ != "channel", archived=True,
                                       unread=3 if cid == -211 else 0, muted=cid == -211,
                                       user_id=cid if cid > 0 else None)

        u = {"Mum": 11, "Dad": 12, "Lien": 13, "Tom": 14, "Grandma Jeanne": 15}
        self.members[F] = [Member("Mum", "owner", True, 11), Member("Dad", "admin", False, 12),
                           Member("Lien", "member", True, 13), Member("Tom", "member", False, 14),
                           Member(self.my_name, "member", True, ME_ID, True), Member("Grandma Jeanne", "member", False, 15)]
        self.headers[F] = [[(_("Chat"), "Family"), (_("Type"), _("group")), (_("Members"), _("{n} ({online} online)").format(n=6, online=3))],
                           [(_("Pinned"), "Mum: Sunday · 12:30 · lunch at Mum and Dad's")]]
        self._m(F, u["Mum"], "Mum", _ago(1, "20:14"), "Who's coming for lunch on Sunday?", reactions=[("👍", 3, False)])
        self._m(F, u["Mum"], "Mum", _ago(1, "20:16"), "Sunday · 12:30 · lunch at Mum and Dad's", pinned=True)
        self._m(F, u["Dad"], "Dad", _ago(1, "20:15"), "I'll light the barbecue if it stays dry")
        self.next_id += 1
        lien_photo = self._m(F, u["Lien"], "Lien", _ago(1, "20:17"), "Look what was in the garden today!",
                             reactions=[("❤", 4, True), ("😮", 1, False)])
        lien_photo.media = self._photo(F, lien_photo.id, "heron.jpg", 800, 600, (170, 200, 230), (120, 160, 110), "bird")
        self._m(F, u["Tom"], "Tom", _ago(1, "20:18"), "A heron?! It'll eat the fish",
                reply=("Lien", "Look what was in the garden…", lien_photo.id))
        self._m(F, u["Mum"], "Mum", _ago(0, "08:02"), "Good morning everyone")
        self._m(F, ME_ID, None, _ago(0, "08:05"), "I'm coming on Sunday, with **dessert**".replace("**", ""), edited=True)
        v = self._m(F, u["Dad"], "Dad", _ago(0, "09:31"))
        v.media = self._voice("dad.wav", 6, 1)
        self._m(F, u["Lien"], "Lien", _ago(0, "09:40"), "@alex can you bring the cake from the bakery?")

        self.members[B] = [Member("Karel", "owner", True, 302), Member("Sofie", "admin", True, 22),
                           Member("CycleBot", "bot", True, 23), Member("Bram", "member", True, 24),
                           Member(self.my_name, "member", True, ME_ID, True), Member("Pieter V.", "member", False, 25),
                           Member("Ilse", "member", True, 26), Member("Joris", "member", False, 27),
                           Member("Wout", "member", True, 28), Member("Lotte", "member", False, 29)]
        self.headers[B] = [[(_("Chat"), "Ghent Cycling Club"), (_("Type"), _("supergroup")),
                            (_("Members"), _("{n} ({online} online)").format(n=48, online=9)),
                            (_("Link"), "https://t.me/ghentcycling")],
                           [(_("Pinned"), "Karel: December rides: every Sunday 9:00 at Citadelpark")],
                           [(_("Description"), "Recreational cycling club. Everyone welcome, helmet required.")]]
        self._m(B, 25, "Pieter V.", _ago(0, "07:12"), _("joined via an invite link"), kind="join")
        self._m(B, 21, "Karel", _ago(0, "07:15"), "Welcome Pieter! 🚴")
        p = self._m(B, 22, "Sofie", _ago(0, "07:40"))
        p.media = Media("poll", _("Poll · {question}: {answers}").format(
            question="Sunday ride", answers="60 km (7) · 90 km (5) · I'll skip (2)"), poll=dict(
            question="Sunday ride: how far?", options=[("60 km", 7, False, False), ("90 km", 5, False, False),
                                                     ("I'll skip", 2, False, False)],
            total=14, closed=False, multiple=False, quiz=False, public=False, voted=False))
        self._m(B, 24, "Bram", _ago(0, "07:42"), "90 km please, it'll be 12 degrees")
        bram = self.msgs[B][-1]
        self._m(B, 21, "Karel", _ago(0, "07:43"), "With a south-westerly wind? Good luck 😄",
                reply=("Bram", "90 km please, it'll be 12…", bram.id), reactions=[("😂", 6, False)])
        ph = self._m(B, 26, "Ilse", _ago(0, "07:55"), "This is what my bike looked like after Sunday")
        ph.media = self._photo(B, ph.id, "bike.jpg", 700, 700, (240, 230, 210), (150, 120, 90), "bike")
        # album: three photos sent together (same grouped_id), caption with the first
        for k, (name, c1, c2, shape) in enumerate([
                ("ride1.jpg", (250, 200, 140), (120, 80, 140), "sun"),
                ("ride2.jpg", (180, 210, 240), (90, 140, 90), "bike"),
                ("ride3.jpg", (200, 230, 250), (100, 150, 110), "bird")]):
            am = self._m(B, 28, "Wout", _ago(0, "07:56"), "Photos from Sunday's ride 📸" if k == 0 else "",
                         grouped_id=9001)
            am.media = self._photo(B, am.id, name, 900, 600 if k != 1 else 900, c1, c2, shape)
        loc = self._m(B, 22, "Sofie", _ago(0, "07:58"))
        loc.media = Media("location", "Starting point Citadelpark, Ghent",
                          url="https://www.openstreetmap.org/?mlat=51.0384&mlon=3.7225#map=16/51.0384/3.7225")
        vid = self._m(B, 22, "Sofie", _ago(0, "08:01"), "The descent at the Kluisberg 🎥")
        vid.media = self._video(B, vid.id, "descent.jpg", 95, 7_400_000)
        self._m(B, 29, "Jens", _ago(0, "08:12"), _("left the group"), kind="part")
        self._m(B, 23, "CycleBot", _ago(0, "08:30"), "Reminder: pay the 2027 membership fee before 31/12 → https://example.org/fee",
                buttons=[[("I have paid", "callback", None), ("Remind me later", "callback", None)],
                         [("Payment page", "url", "https://example.org/fee")]])

        self.members[A] = [Member("Anna Peeters", "member", True, A), Member(self.my_name, "member", True, ME_ID, True)]
        self.headers[A] = [[(_("Chat"), "Anna Peeters"), (_("Username"), "@annap"), (_("Status"), _("online"))],
                           [(_("Bio"), "Survived a kitchen renovation? Ask me about tiles.")]]
        self._m(A, A, "Anna Peeters", _ago(1, "22:01"), "Do you still have that link to the Python book?")
        self._m(A, ME_ID, None, _ago(1, "22:03"), "Yes, this one: https://docs.python.org/3/tutorial/")
        self._m(A, A, "Anna Peeters", _ago(1, "22:04"), "Great, thanks!", reactions=[("🙏", 1, True)])
        self._m(A, A, "Anna Peeters", _ago(1, "22:04"), "🤓📚")
        self._m(A, ME_ID, None, _ago(1, "22:05"), "Enjoy reading :)")
        f = self._m(A, A, "Anna Peeters", _ago(0, "10:12"))
        f.media = Media("file", "kitchen_quote.pdf", size=482_000)
        va = self._m(A, A, "Anna Peeters", _ago(0, "10:13"))
        va.media = self._voice("anna.wav", 9, 7)
        self._m(A, A, "Anna Peeters", _ago(0, "10:13"), "Could you have a look at this? Seems rather expensive")

        self.members[T] = [Member("Tech News", "owner", False, 41), Member("Editors", "admin", False, 42)]
        self.headers[T] = [[(_("Channel"), "Tech News"), (_("Type"), _("channel (read only)")), (_("Subscribers"), fmt_int(4312))],
                           [(_("Description"), "Fictional demo channel.")]]
        self._m(T, 41, "Tech News", _ago(0, "06:00"),
                "wxWidgets apps are getting ever better dark mode on Windows. https://wxwidgets.org",
                views=3104, reactions=[("🔥", 41, False), ("👍", 12, False)])
        tp = self._m(T, 41, "Tech News", _ago(0, "09:15"), "Sunrise over the Ardennes, sent in by a reader.",
                     views=1877, reactions=[("😍", 23, False)], comments=2)
        tp.media = self._photo(T, tp.id, "sunrise.jpg", 1000, 560, (250, 170, 110), (90, 60, 120), "sun")

        pin = next(m for m in self.msgs[F] if m.pinned)
        self.headers[F].append([(_("Pinned"), f"pin:{F}:{pin.id}:Mum: {pin.plain}")])
        self.members[ME_ID] = [Member(self.my_name, "member", True, ME_ID, True)]
        self.headers[ME_ID] = [[(_("Chat"), _("Saved Messages"))]]

        # header like the real client: people = last seen/username/phone, groups = numbers
        self.headers.update({
            F: [[(_("Members"), "6"), (_("Online"), "3"), (_("Admins"), "2"), (_("Created on"), "14/03/2019")],
                self.headers[F][-1]],
            B: [[(_("Members"), "48"), (_("Online"), "9"), (_("Admins"), "2"), (_("Created on"), "02/05/2021"),
                 (_("Link"), "https://t.me/ghentcycling")]],
            A: [[(_("Last seen"), _("online now")), (_("Username"), "@annap"), (_("Phone"), "+32 470 12 34 56")]],
            302: [[(_("Last seen"), _("online now")), (_("Username"), "@karel"), (_("Phone"), _("hidden")),
                   (_("Together in"), "common:302:1")]],
            T: [[(_("Subscribers"), fmt_int(4312)), (_("Admins"), "2"), (_("Created on"), "11/09/2020")]],
            ME_ID: [[(_("Last seen"), _("online now")), (_("Username"), "–"), (_("Phone"), _("hidden"))]],
        })

    # --------------------------------------------------------- live traffic
    def _live(self):
        choice = random.choice([
            (-102, 28, "Wout", "I'll bring spare inner tubes on Sunday"),
            (-102, 21, "Karel", "@alex will you ride up front on Sunday? You know the route"),
            (-101, 15, "Grandma Jeanne", "I'm making rice pudding for Sunday"),
            (201, 201, "Anna Peeters", "Are you still there? 🙂"),
            (-103, 41, "Tech News", "In brief: Python 3.15 beta available for testing."),
        ])
        chat, uid, nick, text = choice
        typ = self.chats[chat]
        wx.CallAfter(self.ui.on_typing, chat, nick, "typing")
        wx.CallLater(1800, lambda: self.ui.on_message(typ, self._m(chat, uid, nick, dt.datetime.now().astimezone(), text)))

    # ------------------------------------------------------- public API
    def open_chat(self, chat_id, cb):
        info = self.chats[chat_id]
        wx.CallAfter(self.ui.on_header, chat_id, self.headers.get(chat_id, [[(_("Chat"), info.title)]]))
        wx.CallAfter(self.ui.on_members, chat_id, self.members.get(chat_id, [
            Member(info.title, "member", False, chat_id), Member(self.my_name, "member", True, ME_ID, True)]))
        wx.CallLater(150, cb, (info, list(self.msgs.get(chat_id, [])), False))

    def close_chat(self, chat_id):
        pass

    def load_older(self, chat_id, before_id, cb, thread=None):
        wx.CallAfter(cb, [], False)

    def search(self, chat_id, query, cb, limit=200):
        q = query.lower()
        hits = [(m.id, m.date, m.nick, m.plain) for m in reversed(self.msgs.get(chat_id, []))
                if m.kind == "msg" and q in (m.plain or "").lower()]
        wx.CallLater(200, cb, hits[:limit])

    def export_history(self, chat_id, progress, cb):
        from .export import row_of
        wx.CallLater(200, cb, [row_of(m) for m in self.msgs.get(chat_id, [])])

    def load_range(self, chat_id, before_id, down_to_id, cb, cap=5000):
        wx.CallAfter(cb, [], False, False)

    def _echo(self, chat_id, text="", media=None, reply_to=None):
        reply = None
        top = reply_to if any(m.thread_id == reply_to for m in self.msgs.get(chat_id, [])) else None
        if reply_to:
            r = next((m for m in self.msgs.get(chat_id, []) if m.id == reply_to), None)
            if r:
                reply = (r.nick, r.snippet(30), r.id)
        m = self._m(chat_id, ME_ID, None, dt.datetime.now().astimezone(), text, reply=reply, thread_id=top or reply_to)
        m.status, m.media = "sent", media
        info = self.chats[chat_id]
        if info.type == "private" and chat_id != ME_ID:
            wx.CallLater(1200, lambda: (setattr(m, "status", "read"), self.ui.on_read_outbox(chat_id, m.id)))
            wx.CallLater(1500, lambda: self.ui.on_typing(chat_id, info.title, "typing"))
            wx.CallLater(3200, lambda: self.ui.on_message(info, self._m(
                chat_id, chat_id, info.title, dt.datetime.now().astimezone(),
                random.choice(["Haha yes, exactly", "OK, I'll call you later", "That's what I thought!", "Thanks 👍"]))))
        else:
            wx.CallLater(1500, lambda: (setattr(m, "status", "read"), self.ui.on_read_outbox(chat_id, m.id)))
        return m

    def send_text(self, chat_id, text, reply_to, cb, err, silent=False, schedule=None):
        if schedule is not None:
            from .backend_tg_more import when_text
            self._sched = getattr(self, "_sched", {})
            self.next_id += 1
            self._sched.setdefault(chat_id, []).append((self.next_id, schedule, text))
            wx.CallLater(150, cb, ("scheduled", when_text(schedule)))
            return
        wx.CallLater(250, cb, self._echo(chat_id, text, reply_to=reply_to))

    def send_files(self, chat_id, paths, caption, reply_to, cb, err):
        out = []
        for i, p in enumerate(paths):
            ext = os.path.splitext(p)[1].lower()
            m = self._echo(chat_id, caption if i == 0 else "", reply_to=reply_to)
            if ext in (".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp"):
                thumb = os.path.join(CACHEDIR, f"t2_demo_{abs(chat_id)}_{m.id}.png")
                try:
                    w, h = make_thumb(p, thumb)
                    m.media = Media("photo", os.path.basename(p), size=os.path.getsize(p))
                    m.media.thumb, m.media.w, m.media.h, m.media.path = thumb, w, h, p
                except Exception:
                    m.media = Media("file", os.path.basename(p), size=os.path.getsize(p), path=p)
            elif ext in (".ogg", ".oga", ".wav", ".mp3", ".flac", ".opus"):
                m.media = Media("audio", os.path.basename(p), size=os.path.getsize(p), path=p)
                try:
                    m.media.duration = soundfile.info(p).duration
                except Exception:
                    pass
            else:
                m.media = Media("file", os.path.basename(p), size=os.path.getsize(p), path=p)
            out.append(m)
        wx.CallLater(400, cb, out)

    def edit_text(self, chat_id, msg_id, text, cb):
        m = next(x for x in self.msgs[chat_id] if x.id == msg_id)
        m.plain, m.html, m.edited = text, plain_to_html(text), True
        wx.CallAfter(cb, m)

    def delete(self, chat_id, ids, cb):
        self.msgs[chat_id] = [m for m in self.msgs[chat_id] if m.id not in ids]
        wx.CallAfter(cb, ids)

    def react(self, chat_id, msg_id, emoji):
        m = next(x for x in self.msgs[chat_id] if x.id == msg_id)
        rx = [(e, n - 1 if mine else n, False) for e, n, mine, *_ in m.reactions]
        rx = [r for r in rx if r[1] > 0]
        if emoji:
            for i, (e, n, _) in enumerate(rx):
                if e == emoji:
                    rx[i] = (e, n + 1, True)
                    break
            else:
                rx.append((emoji, 1, True))
        m.reactions = rx
        wx.CallAfter(self.ui.on_edit, chat_id, m)

    def forward(self, from_chat, msg_ids, to_chat, cb):
        out = []
        for mid in msg_ids:
            src = next(x for x in self.msgs[from_chat] if x.id == mid)
            m = self._echo(to_chat, src.plain)
            m.media, m.fwd = src.media, src.nick
            out.append(m)
        wx.CallAfter(cb, to_chat, out)

    def mark_read(self, chat_id, max_id):
        if chat_id in self.chats:
            self.chats[chat_id].unread = 0

    def typing(self, chat_id):
        pass

    def download(self, chat_id, msg_id, cb):
        m = next((x for x in self.msgs.get(chat_id, []) if x.id == msg_id), None)
        if m and m.media and m.media.path:
            wx.CallAfter(cb, m.media.path)
        elif m and m.media and m.media.kind == "file":
            if m.media.label.lower().endswith(".pdf"):
                path = os.path.join(DEMO, m.media.label)
                if not os.path.exists(path):        # a real (small) PDF of 2 pages
                    pages = []
                    for n, lines in enumerate([["Kitchen quote", "", "Cabinets and worktop  EUR 7,450",
                                                "Appliances            EUR 3,120",
                                                "Installation          EUR 1,900"],
                                               ["Terms", "", "Valid until 31/12/2026.",
                                                "Demo PDF made by MultiZilla."]]):
                        pg = Image.new("RGB", (1240, 1754), "white")
                        d = ImageDraw.Draw(pg)
                        for k, line in enumerate(lines):
                            d.text((120, 160 + k * 70), line, fill="black", font_size=48 if k else 72)
                        d.text((1050, 1650), f"{n + 1}/2", fill="gray", font_size=32)
                        pages.append(pg)
                    pages[0].save(path, save_all=True, append_images=pages[1:], resolution=150)
            else:
                path = os.path.join(DEMO, m.media.label + ".txt")
                with open(path, "w", encoding="utf-8") as f:
                    f.write(_("Demo file: in the real version the downloaded file opens here.") + "\n")
            wx.CallAfter(cb, path)
        else:
            wx.CallAfter(self.ui.on_error, _("No file with this message."))

    def set_name(self, name, cb):
        self.my_name = name
        wx.CallAfter(cb, name)

    def find_chat(self, query, cb):
        q = query.lower().lstrip("@")
        hits = [c for c in self.chats.values() if q in c.title.lower() or (c.username and q == c.username)]
        wx.CallAfter(cb, hits[0] if hits else None)

    def chat_for_user(self, user_id, cb):
        if user_id not in self.chats:
            name = next((m.name for ms in self.members.values() for m in ms if m.user_id == user_id), _("User {id}").format(id=user_id))
            self.chats[user_id] = ChatInfo(user_id, name, "private", user_id=user_id)
            self.headers[user_id] = [[(_("Last seen"), _("recently")), (_("Username"), "–"), (_("Phone"), _("hidden"))]]
        wx.CallAfter(cb, self.chats[user_id])

    def whois(self, query, cb):
        q = query.lower().lstrip("@")
        m = next((m for ms in self.members.values() for m in ms if q in m.name.lower()), None)
        wx.CallAfter(cb, ([f"{m.name} · id {m.user_id} · {_('online') if m.online else _('offline')} (demo)"] if m
                          else [_("Nobody found for “{text}”.").format(text=query)], None))

    SHARED = {"media": ("photo", "video", "gif"), "files": ("file",), "music": ("audio",),
              "voice": ("voice", "videonote")}

    def _shared_list(self, chat_id, cat):
        msgs = [m for m in self.msgs.get(chat_id, []) if m.kind == "msg"]
        if cat == "links":
            out = [m for m in msgs if m.links]
        else:
            out = [m for m in msgs if m.media and m.media.kind in self.SHARED[cat]]
        return list(reversed(out))                 # newest first, like Telegram

    def shared(self, chat_id, cat, before_id, cb):
        wx.CallLater(200, cb, [] if before_id else self._shared_list(chat_id, cat), False)

    def shared_counts(self, chat_id, cb):
        wx.CallAfter(cb, {c: len(self._shared_list(chat_id, c)) for c in ("media", "files", "links", "music", "voice")})

    def delete_chat(self, chat_id, revoke, cb):
        self.chats.pop(chat_id, None)
        self.msgs.pop(chat_id, None)
        wx.CallAfter(cb, chat_id)

    def set_pinned(self, chat_id, pinned, cb):
        if pinned and sum(c.pinned for c in self.chats.values()) >= 5:
            wx.CallAfter(self.ui.on_error, _("You already have the maximum number of pinned chats (5). Unpin one first."))
            return
        wx.CallAfter(cb, pinned)

    AVATAR_LOOK = {-101: ((250, 200, 120), (230, 120, 80), "sun"), -102: ((235, 240, 245), (200, 210, 220), "bike"),
                   201: ((160, 200, 235), (120, 160, 210), "person"), -103: ((120, 160, 220), (60, 90, 160), "sun")}

    def avatar(self, chat_id, cb):
        info = self.chats.get(chat_id)
        if not info or not info.photo_id or chat_id not in self.AVATAR_LOOK:
            return
        path = avatars.photo_path(chat_id, info.photo_id)
        if not os.path.exists(path):
            c1, c2, shape = self.AVATAR_LOOK[chat_id]
            shutil.copyfile(_make_photo(f"avatar{chat_id}.jpg", 200, 200, c1, c2, shape), path)
        wx.CallLater(300, cb, path)          # as if it had to download for a moment

    def set_archived(self, chat_id, archived, cb):
        wx.CallAfter(cb, archived)

    def common_chats(self, user_id, cb):
        out = [self.chats[cid] for cid, ms in self.members.items()
               if cid < 0 and any(m.user_id == user_id for m in ms)]
        wx.CallAfter(cb, out)

    def sent_times(self, chat_ids, days, each, done):
        """See backend_tg. Anna and Karel recently got something from me: real friends."""
        now = time.time()
        for cid in chat_ids:
            if cid in (201, 302):            # Anna Peeters and Karel
                times = [now - 3 * 86400]
            else:
                times = [m.date.timestamp() for m in self.msgs.get(cid, []) if m.out and m.kind == "msg"]
            wx.CallAfter(each, cid, times)
        wx.CallAfter(done)

    def refresh_dialogs(self, cb):
        wx.CallAfter(cb, list(self.chats.values()))

    def identity(self):
        """A fictional account (demo mode)."""
        return dict(name=self.my_name, username="alex_demo", phone="+32 400 00 00 00", email=None)

    def logout(self, cb):
        wx.CallAfter(cb)

    # ------------------------------------------- extra functions (see backend_tg_more)
    def _msg(self, chat_id, msg_id):
        return next((x for x in self.msgs.get(chat_id, []) if x.id == msg_id), None)

    def set_muted(self, chat_id, seconds, cb):
        if chat_id in self.chats:
            self.chats[chat_id].muted = seconds != 0
        wx.CallAfter(cb, seconds != 0)

    def pin_message(self, chat_id, msg_id, pin, cb, notify=False):
        for m in self.msgs.get(chat_id, []):
            if m.pinned and pin:
                m.pinned = False
                wx.CallAfter(self.ui.on_edit, chat_id, m)
        m = self._msg(chat_id, msg_id)
        if m:
            m.pinned = pin
            wx.CallAfter(self.ui.on_edit, chat_id, m)
            lines = [list(x) for x in self.headers.get(chat_id, [[]]) if not any(k == _("Pinned") for k, _v in x)]
            if pin:
                lines.insert(1, [(_("Pinned"), f"pin:{chat_id}:{m.id}:{m.nick}: {m.snippet(100)}")])
            self.headers[chat_id] = lines
            wx.CallAfter(self.ui.on_header, chat_id, lines)
        wx.CallAfter(cb, pin)

    def vote(self, chat_id, msg_id, indices, cb):
        m = self._msg(chat_id, msg_id)
        p = m.media.poll
        opts = [(t, n - (1 if chosen else 0), False, c) for t, n, chosen, c in p["options"]]
        opts = [(t, n + (1 if i in indices else 0), i in indices, c) for i, (t, n, _, c) in enumerate(opts)]
        total = p["total"] + (1 if indices else 0) - (1 if p["voted"] else 0)
        m.media.poll = dict(p, options=opts, total=total, voted=bool(indices), pick=set())
        wx.CallAfter(self.ui.on_edit, chat_id, m)
        wx.CallAfter(cb, bool(indices))

    def send_poll(self, chat_id, question, options, cb, multiple=False, quiz_answer=None, anonymous=True):
        m = self._echo(chat_id)
        m.media = Media("poll", _("Poll · {question}").format(question=question), poll=dict(
            question=question, options=[(o, 0, False, i == quiz_answer) for i, o in enumerate(options)],
            total=0, closed=False, multiple=multiple, quiz=quiz_answer is not None, public=not anonymous, voted=False))
        wx.CallLater(200, cb, m)

    def scheduled(self, chat_id, cb):
        wx.CallAfter(cb, list(getattr(self, "_sched", {}).get(chat_id, [])))

    def delete_scheduled(self, chat_id, ids, cb):
        lst = getattr(self, "_sched", {}).get(chat_id, [])
        lst[:] = [x for x in lst if x[0] not in ids]
        wx.CallAfter(cb, ids)

    def send_scheduled_now(self, chat_id, ids, cb):
        lst = getattr(self, "_sched", {}).get(chat_id, [])
        for x in [x for x in lst if x[0] in ids]:
            lst.remove(x)
            m = self._echo(chat_id, x[2])
            wx.CallAfter(self.ui.on_message, self.chats[chat_id], m)
        wx.CallAfter(cb, ids)

    def set_blocked(self, chat_id, blocked, cb):
        self._blocked = getattr(self, "_blocked", set())
        (self._blocked.add if blocked else self._blocked.discard)(chat_id)
        wx.CallAfter(cb, blocked)

    def blocked_list(self, cb):
        wx.CallAfter(cb, [(cid, self.chats[cid].title, self.chats[cid].username)
                          for cid in getattr(self, "_blocked", set()) if cid in self.chats])

    def profile(self, cb):
        first, _, last = self.my_name.partition(" ")
        wx.CallAfter(cb, (first, last, getattr(self, "_username", ""), getattr(self, "_bio", "")))

    def set_bio(self, text, cb):
        self._bio = text
        wx.CallAfter(cb, text)

    def set_username(self, name, cb):
        self._username = name
        wx.CallAfter(cb, name)

    def set_photo(self, path, cb):
        wx.CallAfter(cb, path)

    def delete_photo(self, cb):
        wx.CallAfter(cb, True)

    def search_global(self, query, cb, limit=100):
        q = query.lower()
        hits = [(self.chats[cid], m.id, m.date, m.nick, m.plain) for cid, ms in self.msgs.items() if cid in self.chats
                for m in ms if m.kind == "msg" and q in (m.plain or "").lower()]
        hits.sort(key=lambda h: h[2], reverse=True)
        wx.CallLater(200, cb, hits[:limit])

    # ------------------------------------------- groups, contacts, privacy (demo)
    def create_chat(self, title, about, user_ids, broadcast, cb):
        cid = -400 - len(self.chats)
        info = ChatInfo(cid, title, "channel" if broadcast else "supergroup")
        self.chats[cid] = info
        self.members[cid] = [Member(self.my_name, "owner", True, ME_ID, True)] + [
            Member(self.chats[u].title, "member", False, u) for u in user_ids if u in self.chats]
        self.headers[cid] = [[(_("Members"), str(len(self.members[cid])))] + ([(_("Description"), about)] if about else [])]
        self._m(cid, ME_ID, None, dt.datetime.now().astimezone(), _("created “{title}”").format(title=title), kind="service")
        wx.CallAfter(cb, info, [])

    def _who(self, chat_id, user):
        if isinstance(user, int):
            return next((m.name for m in self.members.get(chat_id, []) if m.user_id == user),
                        self.chats[user].title if user in self.chats else str(user))
        return user.lstrip("@")

    def add_members(self, chat_id, users, cb):
        for u in users:
            self.members.setdefault(chat_id, []).append(Member(self._who(chat_id, u), "member", False, u if isinstance(u, int) else None))
        wx.CallAfter(cb, len(users))

    def kick(self, chat_id, user, cb):
        who = self._who(chat_id, user)
        self.members[chat_id] = [m for m in self.members.get(chat_id, []) if m.name != who]
        wx.CallAfter(self.ui.on_members, chat_id, self.members[chat_id])
        wx.CallAfter(cb, who)

    def ban(self, chat_id, user, banned, cb):
        wx.CallAfter(cb, self._who(chat_id, user))

    def set_admin(self, chat_id, user, admin, cb):
        who = self._who(chat_id, user)
        for m in self.members.get(chat_id, []):
            if m.name == who and m.role != "owner":
                m.role = "admin" if admin else "member"
        wx.CallAfter(cb, who)

    def set_chat_title(self, chat_id, title, cb):
        self.chats[chat_id].title = title
        wx.CallAfter(cb, title)

    def set_chat_about(self, chat_id, text, cb):
        lines = [list(x) for x in self.headers.get(chat_id, [[]]) if not any(k == _("Description") for k, _v in x)]
        if text:
            lines.append([(_("Description"), text)])
        self.headers[chat_id] = lines
        wx.CallAfter(self.ui.on_header, chat_id, lines)
        wx.CallAfter(cb, text)

    def set_chat_photo(self, chat_id, path, cb):
        wx.CallAfter(cb, path)

    def invite_link(self, chat_id, cb):
        wx.CallAfter(cb, f"https://t.me/+demo{abs(chat_id)}")

    def check_invite(self, link, cb):
        wx.CallAfter(cb, ("invite", "Leie Walking Club (demo)", 23, "demo", "group"))

    def join_invite(self, h, cb):
        cid = -499
        self.chats[cid] = ChatInfo(cid, "Leie Walking Club (demo)", "supergroup")
        wx.CallAfter(cb, self.chats[cid])

    def join_public(self, chat_id, cb):
        self.chats[chat_id].left = False
        self.chats[chat_id].can_send = self.chats[chat_id].type != "channel"
        wx.CallAfter(cb, self.chats[chat_id])

    def add_contact(self, phone, first, last, cb):
        cid = 900 + len(self.chats)
        self.chats[cid] = ChatInfo(cid, f"{first} {last}".strip(), "private", user_id=cid)
        self.chats[cid].phone = phone.lstrip("+")
        wx.CallAfter(cb, self.chats[cid])

    def send_location(self, chat_id, lat, lon, cb):
        m = self._echo(chat_id)
        m.media = Media("location", _("Location {lat}, {long}").format(lat=f"{lat:.5f}", long=f"{lon:.5f}"),
                        url=f"https://www.openstreetmap.org/?mlat={lat}&mlon={lon}#map=16/{lat}/{lon}")
        wx.CallAfter(cb, m)

    def send_contact(self, chat_id, phone, first, last, cb):
        m = self._echo(chat_id)
        m.media = Media("contact", _("Contact · {name} · {phone}").format(name=f"{first} {last}".strip(), phone=phone))
        wx.CallAfter(cb, m)

    def save_draft(self, chat_id, text):
        if chat_id in self.chats:
            self.chats[chat_id].draft = text

    def sessions(self, cb):
        now = dt.datetime.now().astimezone()
        wx.CallAfter(cb, [
            dict(hash=1, current=True, device="MultiZilla (wxPython)", platform="Windows", system="11", app="MultiZilla",
                 ip="192.0.2.10", place="Ghent, Belgium", active=now),
            dict(hash=2, current=False, device="Pixel 8", platform="Android", system="15", app="Telegram Android 11.5",
                 ip="198.51.100.7", place="Ghent, Belgium", active=now - dt.timedelta(hours=3))])

    def end_session(self, h, cb):
        wx.CallAfter(cb, h)

    def privacy_get(self, cb):
        self._privacy = getattr(self, "_privacy", {"status": ("contacts", 1), "photo": ("all", 0), "phone": ("nobody", 0),
                                                    "about": ("all", 0), "forwards": ("all", 0),
                                                    "invite": ("contacts", 0), "call": ("contacts", 0)})
        wx.CallAfter(cb, dict(self._privacy))

    def privacy_set(self, key, value, cb):
        self._privacy[key] = (value, self._privacy.get(key, (None, 0))[1])
        wx.CallAfter(cb, (key, value))

    # ------------------------------- threads, stickers, voice, folders, stories (demo)
    def topics(self, chat_id, cb):
        wx.CallAfter(cb, [(1, "General", 0), (2, "Rides", 3)])

    def discussion(self, chat_id, msg_id, cb):
        gid = -104
        if gid not in self.chats:
            self.chats[gid] = ChatInfo(gid, "Tech News – discussion", "supergroup")
            src = self._msg(chat_id, msg_id)
            top = self._m(gid, 41, "Tech News", src.date, src.plain)
            self._top = top.id
            self._m(gid, 21, "Karel", _ago(0, "09:20"), "Beautiful! Where exactly?", thread_id=top.id)
            self._m(gid, 26, "Ilse", _ago(0, "09:31"), "Near Durbuy, I think 🌄", thread_id=top.id)
        wx.CallAfter(cb, (self.chats[gid], self._top))

    def open_thread(self, chat_id, top_id, cb):
        msgs = [m for m in self.msgs.get(chat_id, []) if m.id == top_id or m.thread_id == top_id]
        wx.CallLater(150, cb, (self.chats[chat_id], msgs, False))

    def stories(self, cb):
        wx.CallAfter(cb, [("Anna Peeters", 201, [(1, _ago(0, "08:00"), "photo", "New kitchen!")], 0)])

    def story_file(self, peer_id, story_id, cb):
        wx.CallAfter(cb, _make_photo("story.jpg", 540, 960, (250, 200, 140), (120, 80, 140), "sun"))

    def dialog_filters(self, cb):
        wx.CallAfter(cb, [dict(id=2, title="Family & friends", include={-101, 201, 302}, exclude=set(),
                               flags=dict(contacts=False, non_contacts=False, groups=False, broadcasts=False,
                                          bots=False, exclude_muted=False, exclude_read=False,
                                          exclude_archived=True)),
                          dict(id=3, title="Channels", include=set(), exclude=set(),
                               flags=dict(contacts=False, non_contacts=False, groups=False, broadcasts=True,
                                          bots=False, exclude_muted=False, exclude_read=False,
                                          exclude_archived=False))])

    def send_voice(self, chat_id, path, duration, waveform, reply_to, cb, err):
        m = self._echo(chat_id, reply_to=reply_to)
        m.media = Media("voice", _("Voice message"), duration=duration, waveform=waveform, path=path,
                        size=os.path.getsize(path))
        wx.CallAfter(cb, m)

    # ---- GIF picker: a few self-drawn, animated GIFs
    def sticker_sources(self, cb):
        wx.CallAfter(cb, [("gifs", _("Saved GIFs"), None)])

    def _demo_gif(self, i):
        folder = os.path.join(CACHEDIR, "picker")
        os.makedirs(folder, exist_ok=True)
        gif, png = os.path.join(folder, f"demo_{i}.gif"), os.path.join(folder, f"demo_{i}.png")
        if not os.path.exists(gif):
            colours = ["#e8505b", "#f9a03f", "#4caf50", "#2196f3", "#9c27b0", "#00bcd4"]
            frames = []
            for k in range(12):
                im = Image.new("RGB", (120, 90), "#202530")
                d = ImageDraw.Draw(im)
                x = 10 + int(90 * abs(6 - k) / 6)
                d.ellipse((x, 30 + (i * 7) % 20, x + 24, 54 + (i * 7) % 20), fill=colours[i % len(colours)])
                frames.append(im)
            frames[0].save(gif, save_all=True, append_images=frames[1:], duration=70, loop=0)
            frames[0].save(png)
        return gif, png

    def sticker_items(self, source, cb, each):
        items = []
        for i in range(6):
            _gif, png = self._demo_gif(i)
            items.append((f"demo:{i}", png, _("demo GIF")))
        wx.CallAfter(cb, items)

    def picker_video(self, key, cb):
        wx.CallLater(300, cb, self._demo_gif(int(key.split(":")[1]))[0])

    def send_document(self, chat_id, key, reply_to, cb):
        wx.CallAfter(self.ui.on_error, _("There are no stickers in demo mode."))

    def press_button(self, chat_id, msg_id, row, col, cb):
        m = self._msg(chat_id, msg_id)
        text = m.buttons[row][col][0] if m and m.buttons else "?"
        wx.CallLater(300, cb, ("alert" if "paid" in text else "info",
                               "Thanks! We'll check it." if "paid" in text else "OK, I'll remind you tomorrow."))
