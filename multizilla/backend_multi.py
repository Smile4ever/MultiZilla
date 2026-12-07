"""Telegram and Discord at the same time, behind one backend interface.

The interface talks to one `backend` (see frame_backend.py). MultiBackend passes every
call to the network the chat belongs to (networks.network_of: Discord ids are much
larger than Telegram ids), and calls that are about the whole account (profile, privacy,
stories, …) to Telegram. Events come back from each network through a _NetUI, which
tells the interface which network they are from where that matters (state, ready).
"""
import wx

from .networks import network_of
from .i18n import _

NAMES = {"tg": "Telegram", "dc": "Discord"}

# Calls whose first argument is not a chat id: about the account, so for Telegram
ACCOUNT = {"profile", "set_name", "set_bio", "set_username", "set_photo", "delete_photo", "sessions",
           "end_session", "privacy_get", "privacy_set", "blocked_list", "stories", "story_file",
           "sticker_sources", "sticker_items", "picker_video", "create_chat", "add_contact",
           "check_invite", "join_invite", "logout"}

# Calls the interface makes by itself (switching tabs, opening a chat): if a network can't
# do them, nothing happens and nobody gets an error message
QUIET = {"save_draft", "shared_counts", "close_chat", "mark_read", "typing", "topics"}


class _NetUI:
    """What one network sees as its `ui`: the main window, plus the network's name."""

    def __init__(self, multi, net):
        self._multi, self._net = multi, net

    def __getattr__(self, name):
        return getattr(self._multi.ui, name)

    def __bool__(self):
        return bool(self._multi.ui)

    def on_ready(self, name, username, me_id, dialogs):
        self._multi.ui.on_ready(name, username, me_id, dialogs, net=self._net)

    def on_state(self, text, connected, log=True):
        self._multi.ui.on_state(text, connected, log, net=self._net)

    def on_dialogs(self, dialogs):
        self._multi.ui.on_dialogs(dialogs, net=self._net)

    def on_login_failed(self):
        self._multi.ui.on_login_failed(self._net)


class MultiBackend:
    is_demo = False

    def __init__(self, ui):
        self.ui = ui
        self.parts = {}                       # "tg" / "dc" -> backend

    def add(self, net, factory):
        """factory(ui) builds the backend for that network; it starts right away if we
        are already running."""
        part = factory(_NetUI(self, net))
        part.network = net
        self.parts[net] = part
        return part

    def has(self, net):
        return net in self.parts

    def remove(self, net):
        part = self.parts.pop(net, None)
        if part is not None:
            part.shutdown()

    def start(self):
        for p in self.parts.values():
            p.start()

    def shutdown(self):
        for p in self.parts.values():
            p.shutdown()

    def part(self, net):
        return self.parts.get(net)

    # ------------------------------------------------------------- routing
    def _for(self, name, chat_id=None):
        net = "tg" if chat_id is None or name in ACCOUNT else network_of(chat_id)
        p = self.parts.get(net)
        if (p is None or not hasattr(p, name)) and name in QUIET:
            return None
        if p is None or not hasattr(p, name):
            what = NAMES.get(net, net)
            if p is None:
                self.ui.on_error(_("{network} is not connected.").format(network=what))
            else:
                self.ui.on_error(_("This isn't possible in {network} chats.").format(network=what))
            return None
        return getattr(p, name)

    def __getattr__(self, name):
        if name.startswith("_"):
            raise AttributeError(name)

        def call(*args, **kw):
            first = args[0] if args else None
            fn = self._for(name, first if isinstance(first, int) else None)
            if fn is not None:
                return fn(*args, **kw)
        return call

    def logout(self, cb):
        fn = self._for("logout")
        if fn:
            fn(cb)

    def stream_url(self, chat_id, msg_id):
        p = self.parts.get(network_of(chat_id))
        return p.stream_url(chat_id, msg_id) if p is not None and hasattr(p, "stream_url") else None

    def avatar(self, chat_id, cb):
        p = self.parts.get(network_of(chat_id))
        if p is not None and hasattr(p, "avatar"):
            p.avatar(chat_id, cb)

    def forward(self, from_chat, msg_ids, to_chat, cb):
        if network_of(from_chat) != network_of(to_chat):
            self.ui.on_error(_("Messages can't be forwarded between Telegram and Discord."))
            return
        fn = self._for("forward", from_chat)
        if fn:
            fn(from_chat, msg_ids, to_chat, cb)

    def whois(self, query, cb):
        q = query.strip()
        if q.lstrip("-").isdigit():
            net = network_of(int(q))
        else:
            ql = q.lstrip("@").lower()
            dc = self.parts.get("dc")
            tg_hit = any(c.type == "private" and ql in c.title.lower() for c in getattr(self.parts.get("tg"), "chats", {}).values())
            dc_hit = dc is not None and any(c.type == "private" and (ql in c.title.lower() or (c.username or "").lower() == ql)
                                            for c in dc.chats.values())
            net = "dc" if dc_hit and (not tg_hit or "tg" not in self.parts) else "tg"
        p = self.parts.get(net) or next(iter(self.parts.values()))
        p.whois(query, cb)

    # --------------------------------------------- calls that go to every network
    def _all(self, name):
        return [getattr(p, name) for p in self.parts.values() if hasattr(p, name)]

    def find_chat(self, query, cb):
        """First the network whose way of writing it is (@name, t.me, +phone: Telegram),
        then the other one if nothing was found."""
        order = [p for n, p in sorted(self.parts.items(), key=lambda kv: kv[0] != "tg")]
        q = query.strip()
        if not q.startswith(("@", "https://t.me/", "t.me/", "+")):
            order.sort(key=lambda p: not any(q.lower() in c.title.lower() for c in getattr(p, "chats", {}).values()))

        def attempt(i):
            if i >= len(order):
                cb(None)
                return

            def got(info):
                if info is None:
                    attempt(i + 1)
                else:
                    cb(info)
            order[i].find_chat(query, got) if hasattr(order[i], "find_chat") else attempt(i + 1)
        attempt(0)

    def sent_times(self, chat_ids, days, each, done):
        by_net = {}
        for cid in chat_ids:
            by_net.setdefault(network_of(cid), []).append(cid)
        todo = [n for n in by_net if n in self.parts and hasattr(self.parts[n], "sent_times")]
        if not todo:
            wx.CallAfter(done)
            return
        left = [len(todo)]

        def one_done():
            left[0] -= 1
            if not left[0]:
                done()
        for n in todo:
            self.parts[n].sent_times(by_net[n], days, each, one_done)

    def _gather(self, name, args, cb, merge, after=()):
        """Call `name` on every network and give cb the merged results once all have
        answered. A network whose call fails never answers (its error is shown); that is
        acceptable for these lists (refresh, global search)."""
        fns = self._all(name)
        if not fns:
            wx.CallAfter(cb, merge([]))
            return
        results, left = [], [len(fns)]

        def got(res):
            results.append(res)
            left[0] -= 1
            if not left[0]:
                cb(merge(results))
        for fn in fns:
            fn(*args, got, *after)

    def refresh_dialogs(self, cb):
        self._gather("refresh_dialogs", (), cb, lambda rs: [c for r in rs if r for c in r])

    def search_global(self, query, cb, limit=100):
        def merge(rs):
            hits = [h for r in rs if r for h in r]
            hits.sort(key=lambda h: h[2], reverse=True)
            return hits[:limit]
        self._gather("search_global", (query,), cb, merge, (limit,))

    def dialog_filters(self, cb):
        """Telegram's chat folders, then one per Discord server."""
        dc = self.parts.get("dc")
        extra = dc.folders() if dc is not None and getattr(dc, "ready", False) else []
        tg = self.parts.get("tg")
        if tg is not None and hasattr(tg, "dialog_filters"):
            tg.dialog_filters(lambda folders: cb(list(folders or []) + extra))
        else:
            wx.CallAfter(cb, extra)
