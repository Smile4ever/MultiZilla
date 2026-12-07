"""Discord through the real Discord web app in a hidden WebView.

A WebView loads discord.com logged in with your account. An injected agent
(web/discord_agent.js) talks to Discord over its own REST API and listens to Discord's
FluxDispatcher for live events; it forwards everything here as JSON, and we send commands
back by calling its window.__mzcmd. This backend then turns it into MultiZilla's chats and
messages, with the same interface as the Telegram backend (backend_tg.py).

It all runs on the GUI thread (that is where the WebView lives), so results go straight to
`ui`; only the file downloads happen on worker threads and come back via wx.CallAfter.

Discord forbids using your account from another program; this is one more way of doing
that, harder for Discord to tell apart from a browser but against the rules all the same.
It also leans on Discord's internals and may break when Discord changes them.
"""
import datetime as dt
import json
import os
import urllib.request
from concurrent.futures import ThreadPoolExecutor

import wx

from . import avatars, dcformat
from .config import APP, APPDIR, CACHEDIR, FILESDIR
from .mediautil import MAX_H, MAX_W, STICKER, duration_str, fit, make_thumb, size_str
from .model import ChatInfo, Media, Member, Msg
from .networks import save_token
from .i18n import _

AGENT = os.path.join(os.path.dirname(__file__), "web", "discord_agent.js")
START_URL = "https://discord.com/channels/@me"
PAGE = 50
AUTO_MAX = 10 * 1024 * 1024
ONLINE = ("online", "idle", "dnd")
CDN = "https://cdn.discordapp.com"
DEBUG = bool(os.environ.get("MZ_DC_DEBUG"))   # log every Discord event (tools/dc_test.pyw)
TEXT_CHANNELS = (0, 5)
PINS_FILE = os.path.join(APPDIR, "discord_pins.json")    # chats pinned in MultiZilla (Discord has no pinned chats)           # 0 = text, 5 = announcement
SHARED_HAS = {"media": "image", "files": "file", "links": "link", "music": "sound", "voice": "sound"}


def available():
    return True                  # only needs a WebView, which the app already requires


def _dt(iso):
    if not iso:
        return dt.datetime.now().astimezone()
    try:
        return dt.datetime.fromisoformat(iso.replace("Z", "+00:00")).astimezone()
    except ValueError:
        return dt.datetime.now().astimezone()


def _load_pins():
    try:
        with open(PINS_FILE, encoding="utf-8") as f:
            return [int(x) for x in json.load(f)]
    except (OSError, ValueError, TypeError):
        return []


def _save_pins(pins):
    try:
        tmp = PINS_FILE + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump([str(x) for x in pins], f)
        os.replace(tmp, PINS_FILE)
    except OSError as e:
        print("discord-web: could not save the pinned chats:", e)


def snowflake_time(sid):
    return ((int(sid) >> 22) + 1420070400000) / 1000 if sid else 0


class DiscordWebBackend:
    is_demo = False
    network = "dc"

    def __init__(self, ui, token):
        self.ui = ui
        self.token = token
        self.win = None              # hidden frame that hosts the WebView
        self.web = None
        self.ready = False
        self.me = None
        self.me_id = None
        self.my_name = "me"
        self.chats = {}              # chat id -> ChatInfo
        self.channel_of = {}         # chat id -> Discord channel id (DM: user id -> channel id)
        self.cid_of = {}             # channel id -> chat id
        self.guild_of = {}           # chat id -> guild id (server channels)
        self.channel_names = {}      # channel id -> name (for <#id> mentions)
        self.role_names = {}         # role id -> name
        self.open = set()
        self.names = {}              # user id -> display name (typing, members)
        self.avatar_url = {}         # chat id -> url of the small photo
        self.shown = {}              # (chat id, real msg id) -> Msg with the reactions
        self.files = {}              # (chat id, msg id) -> attachment/sticker dict
        self.parts = {}              # (chat id, real msg id) -> number of album parts
        self.friends = set()         # user ids on my Discord friend list
        self._dialogs = {}           # chat id -> ChatInfo while loading, until "ready"
        self.pending = {}            # rid -> (callback, errback)
        self.rid = 0
        self.pool = ThreadPoolExecutor(max_workers=2)
        self.typed = {}
        self.pins = _load_pins()     # chat ids pinned in MultiZilla, most recently pinned first

    # ------------------------------------------------------------------ infra
    def _next(self, cb=None, err=None):
        self.rid += 1
        self.pending[self.rid] = (cb, err)
        return self.rid

    def _cmd(self, obj):
        if self.web is None:
            return
        # Discord ids (17-19 digits) don't fit in a JavaScript number: as a number they get
        # rounded and point to another (non-existent) channel or message. Send them as text.
        obj = {k: str(v) if isinstance(v, int) and not isinstance(v, bool) and abs(v) >= 2 ** 53 else v
               for k, v in obj.items()}
        script = "window.__mzcmd(" + json.dumps(obj) + ")"
        try:
            self.web.RunScriptAsync(script)
        except AttributeError:
            self.web.RunScript(script)

    def start(self):
        parent = wx.GetApp().GetTopWindow()
        self.win = wx.Frame(parent, title=f"{APP} – Discord", size=parent.FromDIP(wx.Size(900, 680)))
        self.win.Bind(wx.EVT_CLOSE, self._on_win_close)
        import wx.html2 as h
        backend = (h.WebViewBackendEdge if h.WebView.IsBackendAvailable(h.WebViewBackendEdge)
                   else h.WebViewBackendDefault)
        self.web = h.WebView.New(self.win, backend=backend)
        self.web.AddScriptMessageHandler("mzd")
        self.web.Bind(h.EVT_WEBVIEW_SCRIPT_MESSAGE_RECEIVED, self._on_message)
        self.web.Bind(h.EVT_WEBVIEW_ERROR, lambda e: print(f"discord-web: {e.GetString()} {e.GetURL()}"))
        try:
            with open(AGENT, encoding="utf-8") as f:
                agent = f.read()
            if self.token:        # log Discord in with the saved token, before its own scripts run
                self.web.AddUserScript("window.__mztoken=" + json.dumps(self.token) + ";")
            self.web.AddUserScript(agent)
        except Exception as e:
            self.ui.on_error(_("Could not load the Discord agent: {error}").format(error=e))
        self.ui.on_state(_("Connecting to Discord…"), False)
        self.web.LoadURL(START_URL)
        if not self.token:        # no saved session: show the login page
            self.win.Show()
        wx.CallLater(45000, self._login_timeout)
        self._diag_n = 0
        self._diag_last = None
        wx.CallLater(3000, self._diagnose)

    def _diagnose(self):
        """Until Discord is ready: log where the agent is, read straight from the page with
        RunScript, so it also works when the message channel (window.mzd) doesn't."""
        if self.ready or self.web is None:
            return
        self._diag_n += 1
        try:
            res = self.web.RunScript("JSON.stringify(window.__mzdiag || null)")
            state = res[1] if isinstance(res, tuple) else res
        except Exception as e:      # noqa: BLE001
            state = f"RunScript failed: {e}"
        try:
            url = self.web.GetCurrentURL()
        except Exception:
            url = "?"
        line = f"{url} {state}"
        if line != self._diag_last or self._diag_n % 10 == 0:
            print("discord-web diag:", line)
            self._diag_last = line
        if self._diag_n < 400:      # ~20 minutes
            wx.CallLater(3000, self._diagnose)

    def _login_timeout(self):
        if not self.ready and self.win is not None:
            self.win.Show()       # still not logged in: let the user see and log in
            self.win.Raise()

    def _on_win_close(self, e):
        self.win.Hide()           # closing the Discord window only hides it; Telegram stays
        e.Veto()

    def show_login(self):
        if self.win is not None:
            self.win.Show()
            self.win.Raise()

    def shutdown(self):
        self.pool.shutdown(wait=False)
        if self.web is not None:
            try:
                self.web.LoadURL("about:blank")
            except Exception:
                pass
        if self.win is not None:
            self.win.Destroy()
            self.win = None

    def identity(self):
        """Who is logged in: dict(name, username, phone, email), for Preferences › Accounts."""
        me = self.me
        if not me:
            return None
        return dict(name=self.my_name, username=me.get("username"), phone=me.get("phone"), email=me.get("email"))

    def logout(self, cb):
        self._cmd({"c": "logout"})
        if self.web is not None:
            self.web.RunScriptAsync("try{localStorage.removeItem('token');}catch(e){}")
        wx.CallAfter(cb)

    # ------------------------------------------------- messages from the agent
    def _on_message(self, e):
        try:
            m = json.loads(e.GetString())
        except ValueError:
            print("discord-web: unreadable message", e.GetString()[:200])
            return
        if (not self.ready or DEBUG) and m.get("t") not in ("log", "token"):
            print("discord-web event:", m.get("t"), m.get("text") or m.get("kind") or "",
                  ("ok" if m.get("ok") else m.get("msg") or "") if m.get("t") == "result" else "")
        t = m.get("t")
        fn = getattr(self, "_ev_" + t, None) if t else None
        if fn is not None:
            try:
                fn(m)
            except Exception:         # noqa: BLE001 - one bad event must not kill the bridge
                import traceback
                traceback.print_exc()

    def _ev_log(self, m):
        print("discord-web:", m.get("msg"))

    def _ev_state(self, m):
        self.ui.on_state(m.get("text", ""), bool(m.get("connected")), False)

    def _ev_fatal(self, m):
        self.ui.on_error(_("The Discord page changed and MultiZilla can't read it any more "
                           "({detail}). Live updates have stopped.").format(detail=m.get("msg", "")))

    def _ev_unauthorized(self, _m):
        self.ui.on_login_failed()

    def _ev_token(self, m):
        tok = m.get("token")
        if tok and tok != self.token:
            self.token = tok
            save_token(tok)

    def _ev_me(self, m):
        self.me = m["user"]
        self.me_id = int(self.me["id"])
        self.my_name = self.me.get("global_name") or self.me["username"]

    def _ev_relationships(self, m):
        self.friends = {int(r["user"]["id"]) for r in m.get("list", []) if r.get("type") == 1 and r.get("user")}

    def _ev_dialogs(self, m):
        if m["kind"] == "dm":
            for ch in m["channels"]:
                self._dm_info(ch)
        else:
            g = m["guild"]
            for ch in m["channels"]:
                if ch.get("type") in TEXT_CHANNELS:
                    self._guild_info(g, ch)

    def _ev_ready(self, _m):
        order = {cid: i for i, cid in enumerate(self.pins)}
        dialogs = sorted(self._dialogs.values(), key=lambda c: order.get(c.id, len(order)))
        for c in dialogs:
            if c.user_id and c.user_id in self.friends:
                c.contact = True
        self.chats.update(self._dialogs)
        self._dialogs = {}
        if not self.ready:
            self.ready = True
            self.ui.on_ready(self.my_name, self.me.get("username"), self.me_id, dialogs)
        else:
            self.ui.on_dialogs(dialogs)
        self.ui.on_state(_("connected"), True, False)

    def _ev_channel(self, m):
        ch = m["channel"]
        if ch.get("type") in (1, 3):
            info = self._dm_info(ch)
            self.chats[info.id] = info

    def _ev_message(self, m):
        raw = m["msg"]
        cid = self.cid_of.get(int(raw["channel_id"]))
        if cid is None:
            return
        info = self.chats.get(cid)
        msgs = self._convert(raw, cid)
        if info is not None and msgs:
            info.last = msgs[0].snippet(80)
        for msg in msgs:
            self.ui.on_message(info or self.chats.get(cid), msg)

    def _ev_edit(self, m):
        raw = m["msg"]
        cid = self.cid_of.get(int(raw["channel_id"]))
        if cid is None or cid not in self.open:
            return
        for msg in self._convert(raw, cid, live=False):
            self.ui.on_edit(cid, msg)

    def _ev_delete(self, m):
        cid = self.cid_of.get(int(m["channelId"]))
        if cid is not None:
            ids = [i for mid in m.get("ids", []) for i in self._part_ids(cid, int(mid))]
            self.ui.on_delete(cid, ids)

    def _ev_reaction(self, m):
        cid = self.cid_of.get(int(m["channelId"]))
        if cid is None:
            return
        old = self.shown.get((cid, int(m["messageId"])))
        if old is None:
            return
        e = m["emoji"]
        emo = e["name"] if not e.get("id") else f":{e['name']}:"
        delta = 1 if m["add"] else -1
        mine = bool(m.get("me"))
        rx, found = [], False
        for r in old.reactions:
            emoji, n, me, who = (list(r) + [[]])[:4]
            if emoji.rstrip("️") == (emo or "").rstrip("️"):
                found, n = True, n + delta
                me = (delta > 0) if mine else me
            if n > 0:
                rx.append((emoji, n, me, who))
        if not found and delta > 0:
            rx.append((emo, 1, mine, []))
        import copy
        msg = copy.copy(old)
        msg.reactions = rx
        self.shown[(cid, int(m["messageId"]))] = msg
        self.ui.on_edit(cid, msg)

    def _ev_typing(self, m):
        cid = self.cid_of.get(int(m["channelId"]))
        if cid is not None:
            name = self.names.get(int(m["userId"]))
            if name:
                self.ui.on_typing(cid, name, "typing")

    def _ev_presence(self, m):
        uid = int(m["userId"])
        online = m.get("status") in ONLINE
        self.ui.on_user_status(uid, float("inf") if online else 0, None if online else None)

    def _ev_ack(self, m):
        cid = self.cid_of.get(int(m["channelId"]))
        if cid is not None:
            info = self.chats.get(cid)
            if info:
                info.unread = info.mentions = 0
            self.ui.on_read_inbox(cid, int(m["messageId"]) + 99, 0)

    def _ev_history(self, m):
        self._resolve(m["rid"], (m["channelId"], m["msgs"], m["more"]))

    def _ev_search(self, m):
        self._resolve(m["rid"], (m["channelId"], m["msgs"]))

    def _ev_result(self, m):
        rid = m.get("rid")
        cb, err = self.pending.pop(rid, (None, None))
        if m.get("ok"):
            if cb:
                cb(m.get("data"))
        elif err:
            err(m.get("msg") or _("Discord error"))

    def _resolve(self, rid, data):
        cb, _err = self.pending.pop(rid, (None, None))
        if cb:
            cb(data)

    # ------------------------------------------------------------- chat info
    def _link(self, cid, channel_id):
        self.channel_of[cid] = channel_id
        self.cid_of[channel_id] = cid

    def _dm_info(self, ch):
        recips = ch.get("recipients") or []
        if ch.get("type") == 1 and recips:
            u = recips[0]
            cid = int(u["id"])
            self.names[cid] = u.get("global_name") or u["username"]
            info = ChatInfo(cid, u.get("global_name") or u["username"], "private",
                            username=u.get("username"), bot=bool(u.get("bot")), user_id=cid)
            if u.get("avatar"):
                self.avatar_url[cid] = f"{CDN}/avatars/{u['id']}/{u['avatar']}.png?size=160"
                info.photo_id = u["avatar"]
        else:
            cid = int(ch["id"])
            title = ch.get("name") or ", ".join(r.get("global_name") or r["username"] for r in recips) or _("Group")
            info = ChatInfo(cid, title, "group")
            if ch.get("icon"):
                self.avatar_url[cid] = f"{CDN}/channel-icons/{ch['id']}/{ch['icon']}.png?size=160"
                info.photo_id = ch["icon"]
        info.network = "dc"
        self._link(info.id, int(ch["id"]))
        info.rank = snowflake_time(ch.get("last_message_id"))
        info.pinned = info.id in self.pins
        self.channel_names[int(ch["id"])] = info.title
        self._dialogs[info.id] = info
        return info

    def _guild_info(self, g, ch):
        cid = int(ch["id"])
        info = ChatInfo(cid, f"{g['name']} › #{ch['name']}", "channel" if ch.get("type") == 5 else "group",
                        can_send=True)
        info.network = "dc"
        info.guild_id = int(g["id"])
        self.guild_of[cid] = int(g["id"])
        self._link(cid, cid)
        info.rank = snowflake_time(ch.get("last_message_id"))
        info.pinned = cid in self.pins
        self.channel_names[cid] = ch["name"]
        if g.get("icon"):
            self.avatar_url[cid] = f"{CDN}/icons/{g['id']}/{g['icon']}.png?size=160"
            info.photo_id = g["icon"]
        self._dialogs[cid] = info
        return info

    def folders(self):
        none = dict(contacts=False, non_contacts=False, groups=False, broadcasts=False, bots=False,
                    exclude_muted=False, exclude_read=False, exclude_archived=False)
        dms = {c.id for c in self.chats.values() if not getattr(c, "guild_id", None)}
        out = [dict(id="dc:dm", title=_("Discord: direct messages"), include=dms, exclude=set(), flags=dict(none))]
        guilds = {}
        for c in self.chats.values():
            g = getattr(c, "guild_id", None)
            if g:
                guilds.setdefault(g, set()).add(c.id)
        names = {}
        for c in self.chats.values():
            g = getattr(c, "guild_id", None)
            if g and g not in names:
                names[g] = c.title.split(" › ")[0]
        for g, ids in guilds.items():
            out.append(dict(id=f"dc:{g}", title=f"Discord: {names.get(g, g)}", include=ids, exclude=set(), flags=dict(none)))
        return out

    # ------------------------------------------------------------ converting
    def _names_map(self, raw):
        users = {}
        for u in raw.get("mentions", []) or []:
            users[int(u["id"])] = u.get("global_name") or u["username"]
            self.names.setdefault(int(u["id"]), users[int(u["id"])])
        return users, self.channel_names, self.role_names

    def _nick(self, author):
        if author and int(author["id"]) == self.me_id:
            return self.my_name
        name = (author.get("global_name") or author.get("username")) if author else None
        return name or "?"

    def _paths(self, cid, mid):
        base = f"{cid}_{mid}"
        return os.path.join(CACHEDIR, f"t2_{base}"), os.path.join(FILESDIR, base)

    def _downloaded(self, cid, mid):
        folder = self._paths(cid, mid)[1]
        if os.path.isdir(folder):
            for x in os.listdir(folder):
                p = os.path.join(folder, x)
                if os.path.isfile(p):
                    return p
        return None

    SERVICE = {7: "joined the server", 1: "was added to the group", 2: "left the group",
               3: "called", 4: "changed the name of the group", 5: "changed the group photo",
               6: "pinned a message"}

    def _media_of(self, cid, mid, att):
        ctype = (att.get("content_type") or "").split(";")[0]
        name = att.get("filename") or _("file")
        thumb = self._paths(cid, mid)[0] + ".jpg"
        url = None
        proxy = att.get("proxy_url") or att.get("url") or ""
        if att.get("duration_secs") is not None and att.get("waveform"):
            import base64
            try:
                wf = dcformat.waveform(base64.b64decode(att["waveform"]))
            except Exception:
                wf = None
            md = Media("voice", _("Voice message"), duration=att.get("duration_secs"), size=att.get("size"), waveform=wf)
        elif ctype.startswith("image/"):
            md = Media("photo", "GIF" if ctype == "image/gif" else _("Photo"), size=att.get("size"))
            md.w, md.h = fit(att.get("width"), att.get("height"))
            w, h = fit(att.get("width"), att.get("height"), MAX_W, MAX_H)
            url = f"{proxy}{'&' if '?' in proxy else '?'}width={w}&height={h}"
        elif ctype.startswith("video/"):
            secs = att.get("duration_secs")
            label = (_("Video · {duration} · {size}").format(duration=duration_str(secs), size=size_str(att.get("size")))
                     if secs else _("Video · {size}").format(size=size_str(att.get("size"))))
            md = Media("video", label, duration=secs, size=att.get("size"))
            md.w, md.h = fit(att.get("width"), att.get("height"))
            url = f"{proxy}{'&' if '?' in proxy else '?'}format=jpeg"
        elif ctype.startswith("audio/"):
            md = Media("audio", name, duration=att.get("duration_secs"), size=att.get("size"))
        else:
            md = Media("file", name, size=att.get("size"))
        md.thumb_target = thumb
        if url and os.path.exists(thumb):
            md.thumb, url = thumb, None
            try:
                from PIL import Image
                with Image.open(thumb) as im:
                    md.w, md.h = im.size
            except Exception:
                md.thumb = None
        md.path = self._downloaded(cid, mid)
        return md, url

    def _embed_media(self, cid, mid, e):
        img = e.get("thumbnail") or e.get("image")
        if e.get("type") in ("gifv", "image") and img and img.get("proxy_url"):
            md = Media("photo", "GIF" if e.get("type") == "gifv" else _("Photo"), url=e.get("url"))
            md.w, md.h = fit(img.get("width"), img.get("height"))
            md.thumb_target = self._paths(cid, mid)[0] + ".jpg"
            if os.path.exists(md.thumb_target):
                md.thumb = md.thumb_target
                return md, None
            return md, img["proxy_url"]
        label = " — ".join(x for x in ((e.get("provider") or {}).get("name"), e.get("title")) if x)
        if label and e.get("url"):
            return Media("webpage", label, url=e["url"]), None
        return None, None

    def _convert(self, raw, cid, live=True):
        mid = int(raw["id"])
        date = _dt(raw.get("timestamp"))
        author = raw.get("author") or {}
        typ = raw.get("type", 0)
        if typ not in (0, 19):
            nick = self._nick(author)
            text = _(self.SERVICE.get(typ, "")) or (raw.get("content") or "")
            kind = "join" if typ == 7 else "part" if typ == 2 else "service"
            msg = Msg(id=mid, chat_id=cid, date=date, nick=nick, kind=kind, sender_id=int(author.get("id", 0)) or None,
                      html_text=dcformat.to_html(text), plain=f"{nick} {text}")
            if live:
                self.shown[(cid, mid)] = msg
            return [msg]
        users, channels, roles = self._names_map(raw)
        content = raw.get("content") or ""
        fwd = None
        snaps = raw.get("message_snapshots") or []
        if snaps and not content:
            s = (snaps[0] or {}).get("message", {})
            content = s.get("content") or ""
            fwd = _("forwarded message")
            atts, embeds = s.get("attachments", []), s.get("embeds", [])
        else:
            atts, embeds = raw.get("attachments", []) or [], raw.get("embeds", []) or []
        body = dcformat.to_html(content, users, channels, roles)
        plain = dcformat.plain(content, users, channels, roles)
        out = int(author.get("id", 0)) == self.me_id
        me_in = any(int(u["id"]) == self.me_id for u in raw.get("mentions", []) or [])
        mentioned = not out and (me_in or bool(raw.get("mention_everyone")))
        reply = None
        ref = raw.get("referenced_message")
        if ref:
            rn = self._nick(ref.get("author") or {})
            snippet = " ".join(dcformat.plain(ref.get("content") or "", *self._names_map(ref)).split()) \
                or (ref.get("attachments", [{}])[0].get("filename") if ref.get("attachments") else _("message"))
            reply = (rn, snippet[:60] + ("…" if len(snippet) > 60 else ""), int(ref["id"]))
        elif raw.get("message_reference"):
            reply = ("…", _("earlier message"), int(raw["message_reference"].get("message_id", 0)))
        reactions = []
        for r in raw.get("reactions", []) or []:
            e = r.get("emoji") or {}
            emo = e.get("name") if not e.get("id") else f":{e.get('name')}:"
            reactions.append((emo or "★", r.get("count", 1), bool(r.get("me")), []))
        media_list = []
        for k, att in enumerate(atts):
            md, url = self._media_of(cid, mid + k, att)
            self.files[(cid, mid + k)] = att
            media_list.append((md, url))
        if not media_list:
            for e in embeds:
                md, url = self._embed_media(cid, mid, e)
                if md is not None:
                    media_list.append((md, url))
                    break
        for st in raw.get("sticker_items", []) or []:
            if not media_list:
                md = Media("sticker", (_("Sticker") + " " + (st.get("name") or "")).strip())
                md.w, md.h = fit(160, 160, STICKER, STICKER)
                md.thumb_target = os.path.join(CACHEDIR, f"dcstk_{st['id']}.png")
                is_png = st.get("format_type") in (1, 2, 4)
                if os.path.exists(md.thumb_target) or not is_png:
                    md.thumb = md.thumb_target if os.path.exists(md.thumb_target) else None
                    media_list.append((md, None))
                else:
                    media_list.append((md, f"{CDN}/stickers/{st['id']}.png?size=160"))
        links = dcformat.links(content) + [e["url"] for e in embeds if e.get("url") and e["url"] not in content]
        n = max(1, len(media_list))
        self.parts[(cid, mid)] = n
        res = []
        for k in range(n):
            md, url = media_list[k] if k < len(media_list) else (None, None)
            first = k == 0
            msg = Msg(id=mid + k, chat_id=cid, date=date, nick=self._nick(author),
                      html_text=body if first else "", plain=plain if first else "",
                      sender_id=int(author.get("id", 0)) or None, out=out, mentioned=mentioned and first,
                      reply=reply if first else None, media=md, reactions=reactions if first else [],
                      edited=bool(raw.get("edited_timestamp")), fwd=fwd,
                      grouped_id=mid if n > 1 else None, links=links if first else [],
                      pinned=bool(raw.get("pinned")) and first)
            if live or first:
                self.shown[(cid, mid + k)] = msg
            res.append(msg)
            if url:
                self.pool.submit(self._fetch_thumb, cid, msg.id, url, md)
        return res

    def _part_ids(self, cid, mid):
        return [mid + k for k in range(self.parts.get((cid, mid), 1))]

    def _base_id(self, cid, mid):
        """Album part id -> the id of the Discord message it belongs to."""
        for base in (mid, *(mid - k for k in range(1, 10))):
            if self.parts.get((cid, base)) and base <= mid < base + self.parts[(cid, base)]:
                return base
        return mid

    # ------------------------------------------------------------ downloads
    def _get(self, url, path, progress=None):
        req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
        tmp = path + ".part"
        with urllib.request.urlopen(req, timeout=60) as r, open(tmp, "wb") as f:
            total = int(r.headers.get("Content-Length") or 0)
            done = 0
            while True:
                chunk = r.read(256 * 1024)
                if not chunk:
                    break
                f.write(chunk)
                done += len(chunk)
                if progress:
                    progress(done, total)
        os.replace(tmp, path)
        return path

    def _fetch_thumb(self, cid, mid, url, md):
        try:
            src = md.thumb_target + ".src"
            self._get(url, src)
            size = (STICKER, STICKER) if md.kind == "sticker" else (MAX_W, MAX_H)
            w, h = make_thumb(src, md.thumb_target, *size)
            os.remove(src)
            wx.CallAfter(self.ui.on_media, cid, mid, dict(thumb=md.thumb_target, w=w, h=h))
        except Exception as e:      # noqa: BLE001
            print("discord-web thumbnail", cid, mid, e)

    def download(self, chat_id, msg_id, cb):
        done = self._downloaded(chat_id, msg_id)
        if done:
            wx.CallAfter(cb, done)
            return
        att = self.files.get((chat_id, msg_id))
        if att is None:
            wx.CallAfter(self.ui.on_error, _("This message has no file (any more)."))
            return
        folder = self._paths(chat_id, msg_id)[1]
        name = os.path.basename(att.get("filename") or "file") or "file"
        last = [0.0]
        import time

        def progress(d, total):
            if time.monotonic() - last[0] > 0.25:
                last[0] = time.monotonic()
                total = total or att.get("size") or 1
                wx.CallAfter(self.ui.on_status, _("Downloading… {percent}% of {size}").format(
                    percent=d * 100 // max(total, 1), size=size_str(total)))
                wx.CallAfter(self.ui.on_download_progress, chat_id, msg_id, d, total)

        def work():
            try:
                os.makedirs(folder, exist_ok=True)
                path = self._get(att["url"], os.path.join(folder, name), progress)
                wx.CallAfter(self.ui.on_status, "")
                wx.CallAfter(self.ui.on_media, chat_id, msg_id, {"path": path})
                wx.CallAfter(cb, path)
            except Exception as e:      # noqa: BLE001
                wx.CallAfter(self.ui.on_error, _("Download failed: {error}").format(error=e))
        self.pool.submit(work)

    def _auto_download(self, cid, msg):
        md = msg.media
        if getattr(self.chats.get(cid), "guild_id", None):
            return
        if md and md.kind in ("video", "gif", "file", "audio", "voice") and (md.size or 0) <= AUTO_MAX:
            if (cid, msg.id) in self.files and not self._downloaded(cid, msg.id):
                self.download(cid, msg.id, lambda p: None)

    def stream_url(self, chat_id, msg_id):
        return None

    def avatar(self, chat_id, cb):
        info = self.chats.get(chat_id)
        url = self.avatar_url.get(chat_id)
        if not info or not info.photo_id or not url:
            return
        path = avatars.photo_path(chat_id, info.photo_id)
        if os.path.exists(path):
            wx.CallAfter(cb, path)
            return

        def work():
            try:
                self._get(url, path + ".png")
                _to_jpeg(path + ".png", path)
                wx.CallAfter(cb, path)
            except Exception as e:      # noqa: BLE001
                print("discord-web avatar", chat_id, e)
        self.pool.submit(work)

    # ------------------------------------------------------ opening a chat
    def open_chat(self, chat_id, cb):
        self.open.add(chat_id)
        ch = self.channel_of.get(chat_id, chat_id)

        def got(res):
            _cid, raw, more = res
            msgs = []
            for r in reversed(raw):
                msgs.extend(self._convert(r, chat_id))
            for m in msgs:
                self._auto_download(chat_id, m)
            info = self.chats.get(chat_id) or self._placeholder(chat_id)
            self._send_header(chat_id, msgs)
            self._send_members(chat_id, msgs)
            cb((info, msgs, more))
        def failed(msg):
            self.ui.on_error(_("Discord didn't load the messages: {error}").format(error=msg))
        self._cmd({"c": "open", "rid": self._next(got, failed), "channelId": ch, "limit": PAGE})

    def _placeholder(self, chat_id):
        return ChatInfo(chat_id, _("Discord chat"), "group")

    def close_chat(self, chat_id):
        self.open.discard(chat_id)

    def load_older(self, chat_id, before_id, cb, thread=None):
        ch = self.channel_of.get(chat_id, chat_id)
        base = self._base_id(chat_id, before_id)

        def got(res):
            _cid, raw, more = res
            msgs = []
            for r in reversed(raw):
                msgs.extend(self._convert(r, chat_id))
            cb(msgs, more)
        self._cmd({"c": "open", "rid": self._next(got, lambda msg: cb([], False)), "channelId": ch,
                   "limit": PAGE, "before": str(base)})

    def search(self, chat_id, query, cb, limit=200):
        guild = self.guild_of.get(chat_id)
        ch = self.channel_of.get(chat_id, chat_id)

        def got(res):
            _cid, raw = res
            out = [(int(r["id"]), _dt(r.get("timestamp")), self._nick(r.get("author") or {}),
                    dcformat.plain(r.get("content") or "", *self._names_map(r))) for r in raw]
            cb(out)
        self._cmd({"c": "search", "rid": self._next(got, lambda e: cb([])),
                   "channelId": ch, "guildId": str(guild) if guild else None, "query": query})

    def _send_header(self, cid, msgs):
        info = self.chats.get(cid)
        if info is None:
            return
        if info.type == "private":
            line = [(_("Username"), "@" + info.username if info.username else "–"), (_("Network"), "Discord")]
        elif getattr(info, "guild_id", None):
            line = [(_("Server"), info.title.split(" › ")[0]), (_("Network"), "Discord")]
        else:
            line = [(_("Members"), _("group")), (_("Network"), "Discord")]
        lines = [line]
        pin = next((m for m in reversed(msgs or []) if m.pinned), None)
        if pin is not None:
            lines.append([(_("Pinned"), f"pin:{cid}:{pin.id}:{pin.nick}: {pin.snippet(100)}")])
        self.ui.on_header(cid, lines)
        self.ui.on_reactions(cid, None)

    def _send_members(self, cid, msgs):
        seen, members = set(), []
        for m in msgs:
            if m.sender_id and m.sender_id not in seen:
                seen.add(m.sender_id)
                members.append(Member(m.nick, "member", False, m.sender_id, m.sender_id == self.me_id))
        if self.me_id not in seen:
            members.append(Member(self.my_name, "member", True, self.me_id, True))
        self.ui.on_members(cid, members)

    # ------------------------------------------------------ actions
    def send_text(self, chat_id, text, reply_to, cb, err, silent=False, schedule=None):
        if schedule is not None:
            err(_("Discord can't schedule messages."))
            return
        ch = self.channel_of.get(chat_id, chat_id)

        def got(raw):
            if raw:
                msgs = self._convert(raw, chat_id)
                if msgs:
                    cb(msgs[0])

        def failed(msg):
            err(_("Discord didn't send the message: {error}").format(error=msg))
        self._cmd({"c": "send", "rid": self._next(got, failed), "channelId": ch, "content": text,
                   "replyId": str(self._base_id(chat_id, reply_to)) if reply_to else None})

    def edit_text(self, chat_id, msg_id, text, cb):
        ch = self.channel_of.get(chat_id, chat_id)

        def got(raw):
            if raw:
                msgs = self._convert(raw, chat_id, live=False)
                if msgs:
                    cb(msgs[0])
        self._cmd({"c": "edit", "rid": self._next(got), "channelId": ch,
                   "messageId": str(self._base_id(chat_id, msg_id)), "content": text})

    def delete(self, chat_id, ids, cb):
        ch = self.channel_of.get(chat_id, chat_id)
        reals = list(dict.fromkeys(self._base_id(chat_id, i) for i in ids))
        out = []
        for r in reals:
            out.extend(self._part_ids(chat_id, r))

        def after(_r=None, n=[0]):
            n[0] += 1
            if n[0] >= len(reals):
                cb(out)
        for r in reals:
            self._cmd({"c": "delete", "rid": self._next(after, lambda e: after()), "channelId": ch, "messageId": str(r)})

    def react(self, chat_id, msg_id, emoji):
        ch = self.channel_of.get(chat_id, chat_id)
        real = self._base_id(chat_id, msg_id)
        shown = self.shown.get((chat_id, real))
        mine = [r[0] for r in (shown.reactions if shown else []) if r[2] and not r[0].startswith(":")]
        if emoji is None:
            for e in mine:
                self._cmd({"c": "react", "channelId": ch, "messageId": str(real), "emojiName": e, "add": False})
        elif any(e.rstrip("️") == emoji.rstrip("️") for e in mine):
            e = next(e for e in mine if e.rstrip("️") == emoji.rstrip("️"))
            self._cmd({"c": "react", "channelId": ch, "messageId": str(real), "emojiName": e, "add": False})
        else:
            self._cmd({"c": "react", "channelId": ch, "messageId": str(real), "emojiName": emoji, "add": True})

    def mark_read(self, chat_id, max_id):
        ch = self.channel_of.get(chat_id, chat_id)
        info = self.chats.get(chat_id)
        if info:
            info.unread = info.mentions = 0
        self._cmd({"c": "ack", "channelId": ch, "messageId": str(self._base_id(chat_id, max_id))})

    def typing(self, chat_id):
        import time
        now = time.monotonic()
        if now - self.typed.get(chat_id, -1e9) < 9:
            return
        self.typed[chat_id] = now
        self._cmd({"c": "typing", "channelId": self.channel_of.get(chat_id, chat_id)})

    def pin_message(self, chat_id, msg_id, pin, cb, notify=False):
        """Pin or unpin a message in Discord itself (in a server only if you may manage
        messages there). notify: Discord always posts its own "pinned a message" line."""
        ch = self.channel_of.get(chat_id, chat_id)
        real = self._base_id(chat_id, msg_id)

        def got(_r):
            import copy
            for mid in self._part_ids(chat_id, real):
                old = self.shown.get((chat_id, mid))
                if old is not None:
                    msg = copy.copy(old)
                    msg.pinned = pin and mid == real
                    self.shown[(chat_id, mid)] = msg
                    self.ui.on_edit(chat_id, msg)
            loaded = sorted((m for (c, _i), m in self.shown.items() if c == chat_id), key=lambda m: m.id)
            self._send_header(chat_id, loaded)
            cb(pin)

        def failed(msg):
            self.ui.on_error(_("Discord didn't pin the message: {error}").format(error=msg))
        self._cmd({"c": "pin", "rid": self._next(got, failed), "channelId": ch, "messageId": str(real), "pin": pin})

    def set_pinned(self, chat_id, pinned, cb):
        """Discord has no pinned chats: MultiZilla keeps them itself (discord_pins.json), so
        they stay at the top of your list here, not in the Discord app."""
        self.pins = [c for c in self.pins if c != chat_id]
        if pinned:
            self.pins.insert(0, chat_id)
        _save_pins(self.pins)
        info = self.chats.get(chat_id)
        if info is not None:
            info.pinned = pinned
        wx.CallAfter(cb, pinned)

    def set_muted(self, chat_id, seconds, cb):
        info = self.chats.get(chat_id)
        guild = self.guild_of.get(chat_id)
        until = None
        if seconds and seconds > 0 and seconds < 10 ** 8:
            until = (dt.datetime.now(dt.timezone.utc) + dt.timedelta(seconds=seconds)).isoformat()
        self._cmd({"c": "mute", "rid": self._next(lambda _r: cb(seconds != 0)),
                   "guildId": str(guild) if guild else None,
                   "channelId": str(self.channel_of.get(chat_id, chat_id)) if guild else None,
                   "muted": seconds != 0, "until": until})
        if info:
            info.muted = seconds != 0

    def shared(self, chat_id, cat, before_id, cb):
        guild = self.guild_of.get(chat_id)
        ch = self.channel_of.get(chat_id, chat_id)

        def got(res):
            _cid, raw = res
            msgs = []
            for r in raw:
                msgs.extend(self._convert(r, chat_id, live=False))
            kinds = {"media": ("photo", "video", "gif"), "files": ("file",), "music": ("audio",),
                     "voice": ("voice",)}.get(cat)
            if cat == "links":
                msgs = [m for m in msgs if m.links]
            else:
                msgs = [m for m in msgs if m.media and m.media.kind in kinds]
            cb(msgs, False)
        self._cmd({"c": "search", "rid": self._next(got, lambda e: cb([], False)),
                   "channelId": ch, "guildId": str(guild) if guild else None,
                   "query": "", "has": SHARED_HAS.get(cat)})

    def delete_chat(self, chat_id, revoke, cb):
        info = self.chats.get(chat_id)
        ch = self.channel_of.get(chat_id, chat_id)
        if info is not None and getattr(info, "guild_id", None):
            self._cmd({"c": "leave", "rid": self._next(lambda _r: self._left(chat_id, cb)), "guildId": str(info.guild_id)})
        elif info is not None and info.type == "group":
            self._cmd({"c": "closedm", "rid": self._next(lambda _r: self._left(chat_id, cb)), "channelId": str(ch)})
        else:
            self._cmd({"c": "closedm", "rid": self._next(lambda _r: self._left(chat_id, cb)), "channelId": str(ch)})

    def _left(self, chat_id, cb):
        self.open.discard(chat_id)
        self.chats.pop(chat_id, None)
        cb(chat_id)

    def find_chat(self, query, cb):
        q = query.strip().lstrip("@#").lower()
        hits = [c for c in self.chats.values() if q in c.title.lower() or (c.username and q == c.username.lower())]
        hits.sort(key=lambda c: (not c.title.lower().startswith(q), len(c.title)))
        wx.CallAfter(cb, hits[0] if hits else None)

    def chat_for_user(self, user_id, cb):
        if user_id in self.chats:
            wx.CallAfter(cb, self.chats[user_id])
            return

        def got(ch):
            if ch:
                info = self._dm_info(ch)
                self.chats[info.id] = info
                cb(info)
            else:
                cb(None)
        self._cmd({"c": "opendm", "rid": self._next(got, lambda e: cb(None)), "userId": str(user_id)})

    def common_chats(self, user_id, cb):
        wx.CallAfter(cb, [])

    def whois(self, query, cb):
        q = query.strip()
        if q.lstrip("-").isdigit():
            uid = int(q)
        else:
            ql = q.lstrip("@").lower()
            info = next((c for c in self.chats.values() if c.type == "private" and
                         (ql in c.title.lower() or (c.username or "").lower() == ql)), None)
            if info is None:
                wx.CallAfter(cb, ([_("No contact found for “{text}”.").format(text=q)], None))
                return
            uid = info.id

        def got(p):
            u = (p or {}).get("user") or {}
            if not u:
                cb(([_("No contact found for “{text}”.").format(text=q)], None))
                return
            lines = [f"{u.get('global_name') or u.get('username')} (@{u.get('username')}) · id {u.get('id')} · Discord"]
            created = snowflake_time(u.get("id"))
            if created:
                lines.append(_("Account created on {date}").format(
                    date=dt.datetime.fromtimestamp(created).astimezone().strftime("%d/%m/%Y")))
            cb((lines, None))
        self._cmd({"c": "user", "rid": self._next(got, lambda e: cb(([_("Discord error")], None))), "userId": str(uid)})

    def sent_times(self, chat_ids, days, each, done):
        import time
        since = time.time() - days * 86400
        for cid in chat_ids:
            info = self.chats.get(cid)
            friend = info is not None and info.contact and info.rank >= since
            wx.CallAfter(each, cid, [info.rank] if friend else [])
        wx.CallAfter(done)

    def refresh_dialogs(self, cb):
        wx.CallAfter(cb, list(self.chats.values()))

    def search_global(self, query, cb, limit=100):
        recent = sorted((c for c in self.chats.values() if not getattr(c, "guild_id", None)),
                        key=lambda c: -c.rank)[:15]
        hits, left = [], [len(recent)]
        if not recent:
            wx.CallAfter(cb, [])
            return

        def got_for(c):
            def got(res):
                _cid, raw = res
                for r in raw[:10]:
                    hits.append((c, int(r["id"]), _dt(r.get("timestamp")), self._nick(r.get("author") or {}),
                                 dcformat.plain(r.get("content") or "", *self._names_map(r))))
                left[0] -= 1
                if not left[0]:
                    hits.sort(key=lambda h: h[2], reverse=True)
                    cb(hits[:limit])
            return got
        for c in recent:
            self._cmd({"c": "search", "rid": self._next(got_for(c), lambda e: got_for(c)((c.id, []))),
                       "channelId": self.channel_of.get(c.id, c.id), "guildId": None, "query": query})


def _to_jpeg(src, dst):
    from PIL import Image
    with Image.open(src) as im:
        bg = Image.new("RGB", im.size, (255, 255, 255))
        im = im.convert("RGBA")
        bg.paste(im, mask=im.split()[-1])
        bg.save(dst, quality=90)
    os.remove(src)
