"""Connecting, logging in and events from the backend (messages, status, members).

Part of MainFrame (see ui.py)."""
import json
import os
import time

import wx

from .config import APP, read_keyfile
from .dialogs import ID_DEMO, SetupDialog
from .model import Msg, plain_to_html
from .widgets import FRIENDS_FILE
from .i18n import _, N_, ngettext

# What the backend reports someone is doing (on_typing's verb) → status bar text
TYPING = {
    "typing": N_("{name} is typing"),
    "audio": N_("{name} is recording audio"),
    "video": N_("{name} is recording a video"),
    "file": N_("{name} is sending a file"),
}


class BackendMixin:
    # --------------------------------------------------------- connecting
    def connect(self, force_setup=False):
        if self.backend is not None:
            if not force_setup:
                return
            if wx.MessageBox(_("Reconnect? The current connection will be closed."), APP,
                             wx.YES_NO | wx.ICON_QUESTION, self) != wx.YES:
                return
            self.backend.shutdown()
            self.backend = None
        demo = self.demo_requested
        keys = None if demo else read_keyfile()
        if keys and not force_setup:
            path, self.cfg["api_id"], self.cfg["api_hash"] = keys
            self.add_info(None, _("API key read from {path}").format(path=path))
        elif not demo and (force_setup or not self.cfg["api_id"]):
            with SetupDialog(self, self.cfg["api_id"], self.cfg["api_hash"]) as dlg:
                self.scale_dialog(dlg)
                res = dlg.ShowModal()
                if res == ID_DEMO:
                    demo = True
                elif res == wx.ID_OK:
                    self.cfg["api_id"], self.cfg["api_hash"] = dlg.values()
                    self.cfg.save()
                else:
                    self.add_info(None, _("Not connected. Choose Telegram › Connect / log in… to start."))
                    return
        if demo:
            from .backend_demo import DemoBackend
            self.backend = DemoBackend(self)
        else:
            from .backend_tg import TelegramBackend
            from .frame_extras import session_path
            self.backend = TelegramBackend(self, self.cfg["api_id"], self.cfg["api_hash"],
                                           session=session_path(self.cfg.get("account") or ""))
        self.backend.start()

    def logout(self):
        if not self.backend:
            return
        if wx.MessageBox(_("Log out? The session on this computer will be removed and you will have "
                           "to log in again with a code."), APP, wx.YES_NO | wx.ICON_WARNING, self) != wx.YES:
            return

        def done():
            self.backend.shutdown()
            self.backend = None
            for i in range(len(self.views) - 1, 0, -1):
                del self.views[i]
            self.cfg["open_chats"] = []
            self.cfg["pinned_tabs"] = []
            self.cfg.save()
            self.switch_to(0)
            self.add_info(None, _("Logged out."))
            self.SetStatusText(_("Telegram: not connected"), 1)
        self.backend.logout(done)

    # ------------------------------------------------ backend → interface
    def prompt(self, kind, text):
        if kind == "password":
            dlg = wx.PasswordEntryDialog(self, text, _("{app} – log in").format(app=APP))
        else:
            dlg = wx.TextEntryDialog(self, text, _("{app} – log in").format(app=APP))
        with dlg:
            return dlg.GetValue().strip() if dlg.ShowModal() == wx.ID_OK else None

    def on_state(self, text, connected, log=True):
        """log=False: only the status bar (e.g. the periodic lag measurement)."""
        self.SetStatusText(_("Telegram: {state}").format(state=text), 1)
        if log:
            self.add_info(None, text)

    def on_status(self, text):
        self.SetStatusText(text, 0)

    def on_error(self, text):
        self.add_info(self.view.id if self.view.chat else None, text, "error")
        self.SetStatusText(text, 0)

    def on_ready(self, name, username, me_id, dialogs):
        self.me_name, self.me_id = name, me_id
        self.nick_btn.SetLabel(name)
        self.root.Layout()
        self.chats = {c.id: c for c in dialogs}
        self.load_contacts()
        for i, c in enumerate(dialogs):
            c.rank = c.rank or -i            # latest activity (or Telegram's order)
            c.pin_order = i                  # pinned chats in Telegram's order
        unread = [c for c in dialogs if c.unread and not c.muted and not c.archived]
        n_main = sum(1 for c in dialogs if not c.archived)     # archived chats don't count
        n_arch = len(dialogs) - n_main
        n_text = str(n_main) + (" " + _("(+{n} archived)").format(n=n_arch) if n_arch else "")
        net = self.views[0]
        net.header = [[(_("Account"), name + (f"  (@{username})" if username else "")),
                       (_("Status"), _("demo mode") if self.backend.is_demo else _("connected")),
                       (_("Chats"), ngettext("{chats} · {n} with unread messages", "{chats} · {n} with unread messages",
                                             len(unread)).format(chats=n_text, n=len(unread)))]]
        self.add_info(None, ngettext("Logged in as {name}. {chats} chat loaded.",
                                     "Logged in as {name}. {chats} chats loaded.", n_main).format(name=name, chats=n_text))
        if unread:
            links = ", ".join(f'<a href="chat:{c.id}">{plain_to_html(c.title)}</a> ({c.unread})' for c in unread[:25])
            net.msgs.append(Msg.info("", html_text=_("Unread: {list}").format(list=links)))
        self.add_info(None, _("Ctrl+O opens a chat, /list shows all chats, /help lists the commands."))

        last = self.cfg.get("active_chat")              # the tab that was active last time
        pinned = [cid for cid in self.cfg["pinned_tabs"] if cid in self.chats]
        wanted = [cid for cid in self.cfg["open_chats"] if cid in self.chats]
        for cid in dict.fromkeys(pinned + wanted):
            v = self.open_chat(self.chats[cid], focus=False)
            v.pinned_tab = cid in pinned
        self.save_open_chats()
        target = next((i for i, v in enumerate(self.views) if i and v.chat and v.chat.id == last), None)
        if last == 0:                                   # last time the Telegram tab was in front
            target = 0
        if target is None and len(self.views) > 1:
            target = 1
        if target is not None:
            self.switch_to(target)
        else:
            self.refresh_all()
        wx.CallLater(3000, self.check_friends)   # load the open chats first, then this in the background
        wx.CallLater(1500, self.load_folders)    # chat folders (frame_extras.py)

    # ------------------------------------------------- friends and acquaintances
    def load_sent(self):
        """When I last sent someone something (determined last time): the right order straight away."""
        try:
            with open(FRIENDS_FILE, encoding="utf-8") as f:
                return {int(k): v for k, v in json.load(f).items()}
        except (OSError, ValueError, AttributeError):
            return {}

    def check_friends(self):
        """Look up again for every private chat when I last sent something there."""
        b = self.backend
        if not self or not b or not hasattr(b, "sent_times"):
            return
        days = max(1, int(self.cfg["friend_days"]))
        since = time.time() - days * 86400
        todo = []
        for c in self.chats.values():
            if c.type != "private":
                continue
            stale = c.rank > 1e9 and c.rank < since    # rank is a time (otherwise a sequence number)
            if c.bot or c.id == self.me_id or stale:
                self.sent[c.id] = []          # bot, myself or quiet for a long time: certainly not a friend
            else:
                todo.append(c.id)
        todo.sort(key=lambda cid: -self.chats[cid].rank)    # most recent first
        b.sent_times(todo, days, self.on_sent_times, self.on_sent_done)

    def on_sent_times(self, chat_id, times):
        if self:
            self.sent[chat_id] = times
            self.request_sidebar()

    def on_sent_done(self):
        if not self or (self.backend and self.backend.is_demo):    # demo: don't overwrite real data
            return
        try:
            tmp = FRIENDS_FILE + ".tmp"
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump({str(k): v for k, v in self.sent.items()}, f)
            os.replace(tmp, FRIENDS_FILE)
        except OSError:
            pass

    def is_friend(self, info):
        """Real friend: I sent them something in the last friend_days days (14 by default).
        A pinned chat (Saved Messages too) is always among the friends."""
        if info.pinned:
            return True
        times = self.sent.get(info.id)
        if not times or info.bot or info.id == self.me_id:
            return False
        return max(times) >= time.time() - max(1, int(self.cfg["friend_days"])) * 86400

    def view_for(self, chat_id):
        """Plain tab of a chat (not a thread tab; see frame_extras)."""
        return next((v for v in self.views if v.chat and v.chat.id == chat_id and not v.thread), None)

    def on_message(self, info, msg):
        if not self:                         # window already closed
            return
        if not msg.mentioned:                # keyword (/stalk, frame_watch.py): counts as a mention
            msg.stalked = self.stalk_hit(msg)
            msg.mentioned = bool(msg.stalked)
        self.route_thread(info.id, msg)      # also in open thread tabs (frame_extras.py)
        known = self.chats.get(info.id)
        if known is None:
            self.chats[info.id] = known = info
        known.last = msg.snippet(80) if msg.kind == "msg" else known.last
        if msg.kind == "msg":
            known.rank = time.time()
            if msg.out and known.type == "private":    # counts towards friend or acquaintance
                self.sent.setdefault(info.id, []).append(time.time())
        self.request_sidebar()
        v = self.view_for(info.id)
        incoming = msg.kind == "msg" and not msg.out
        if v is None:
            if incoming:
                known.unread += 1
            if incoming and known.type == "private" and self.cfg["auto_open_private"] and not known.muted:
                v = self.open_chat(known, focus=False)
                v.activity, v.unread = 3, max(known.unread, 1)
                self.tabbar.Refresh()
            elif msg.mentioned:
                what = (_("Keyword “{word}”").format(word=plain_to_html(msg.stalked))
                        if getattr(msg, "stalked", None) else _("You were mentioned"))
                self.add_info(None, "", html_text=_("{what} in {chat} by {name}: {text}").format(
                    what=what, chat=f'<a href="chat:{info.id}">{plain_to_html(info.title)}</a>',
                    name=f"<b>{plain_to_html(msg.nick)}</b>", text=plain_to_html(msg.snippet(120))))
                if self.active != 0:
                    self.views[0].activity = 3
                    self.tabbar.Refresh()
            if incoming and (known.type == "private" or msg.mentioned) and not known.muted:
                self.notify(known, msg)
            return
        if not v.loaded:                     # chat is still loading: count it as unread already
            seen = v is self.view and self.in_foreground()    # you are looking at it: not unread
            if incoming and not seen and not any(m.id == msg.id for m in v.early):
                v.unread += 1
                v.activity = max(v.activity, 3 if (msg.mentioned or v.type == "private") else 2)
                self.tabbar.Refresh()
            v.early.append(msg)
            return
        if msg.out:
            for m in list(v.msgs):
                if m.local and m.status == "pending" and m.plain == msg.plain:
                    v.remove(m.id)
                    break
        self._keep_reply(v, msg)
        new = v.add(msg)
        v.typing.pop(msg.nick, None)
        is_active = v is self.view
        if is_active and self.in_foreground():
            self.schedule_read()
        elif new and incoming:
            v.unread += 1
            v.activity = max(v.activity, 3 if (msg.mentioned or v.type == "private") else 2)
        elif new and msg.kind in ("join", "part", "service") and not is_active:
            v.activity = max(v.activity, 1)
        if is_active:
            self.request_render()
        self.tabbar.Refresh()
        if incoming and (v.type == "private" or msg.mentioned) and not (is_active and self.in_foreground()) \
                and not (v.chat and v.chat.muted):
            self.notify(v.chat, msg)

    def _keep_reply(self, v, msg):
        if msg.reply and msg.reply[0] == "…":
            r = v.by_id.get(msg.reply[2])
            if r:
                msg.reply = (r.nick, r.snippet(60), r.id)
            else:
                old = v.by_id.get(msg.id)
                if old and old.reply:
                    msg.reply = old.reply

    def on_edit(self, chat_id, msg):
        self.route_thread(chat_id, msg, edited=True)
        v = self.view_for(chat_id)
        if v and msg.id in v.by_id:
            self._keep_reply(v, msg)
            before, kept = v.merge(msg)               # reaction: the existing message stays (model.py)
            self._announce_reactions(v, before, kept)
            if v is self.view:
                self.request_render()

    def _announce_reactions(self, v, old, new):
        """New reaction from someone else → line in the chat that links to the message."""
        before = {r[0]: (r[1], r[2]) for r in old.reactions}
        for r in new.reactions:
            emoji, n, mine = r[:3]
            n0, mine0 = before.get(emoji, (0, False))
            if n <= n0 or (mine and not mine0 and n - n0 == 1):
                continue                      # nothing added, or it was my own reaction
            names = [x for x in (r[3] if len(r) > 3 else []) if x != self.me_name]
            who = names[0] if names else _("Someone")
            snippet = new.snippet(50) or _("message")
            html_text = _("reacted with {emoji} to {message}").format(
                emoji=plain_to_html(emoji), message=f'<a href="goto:{v.id}:{new.id}">“{plain_to_html(snippet)}”</a>')
            line = Msg(kind="service", nick=who, html_text=html_text,
                       plain=_("{name} reacted with {emoji} to {message}").format(name=who, emoji=emoji, message=snippet))
            v.add(line)
            if v is not self.view:
                v.activity = max(v.activity, 2)
                self.tabbar.Refresh()
            if new.out and not (v is self.view and self.in_foreground()) and v.chat and not v.chat.muted:
                self.notify(v.chat, Msg(nick=who, plain=_("{emoji} to your message: {text}").format(emoji=emoji, text=snippet)))

    def on_delete(self, chat_id, ids, own=False):
        """Messages were deleted. With the keep_deleted option they stay in light grey
        (except what you delete here yourself)."""
        if chat_id:
            targets = [self.view_for(chat_id)] + self.thread_views(chat_id)
        else:
            targets = [v for v in self.views[1:] if v.type != "channel"]
        keep = self.cfg["keep_deleted"] and not own
        for v in targets:
            if not v:
                continue
            changed = False
            for i in ids:
                m = v.by_id.get(i)
                if m is None:
                    continue
                if keep and m.kind == "msg":
                    changed = changed or not m.deleted
                    m.deleted = True
                else:
                    v.remove(i)
                    changed = True
            if changed and v is self.view:
                self.request_render()

    def on_read_outbox(self, chat_id, max_id):
        v = self.view_for(chat_id)
        if not v:
            return
        changed = False
        for m in v.msgs:
            if m.out and m.status == "sent" and 0 < m.id <= max_id:
                m.status, changed = "read", True
        if changed and v is self.view:
            self.request_render()

    def on_read_inbox(self, chat_id, max_id, still_unread=None):
        """Incoming messages up to max_id were read, here or on another device (phone, web,
        …). Brings counters, tab colour, the "new messages" line, the tray badge and
        notifications in line, also for the tab you are looking at."""
        v = self.view_for(chat_id)
        left = v.read_elsewhere(max_id, still_unread) if v else (still_unread or 0)
        info = self.chats.get(chat_id)
        if info:
            info.unread = left
            if not left:
                info.mentions = 0
        if v and v.chat and v.chat is not info:
            v.chat.unread = left
        if not left:
            self.drop_notes(chat_id)
        if v is self.view:
            self.request_render()
        self.tabbar.Refresh()
        self.request_sidebar()
        self.update_tray()

    def on_typing(self, chat_id, name, verb):
        if not self:
            return
        v = self.view_for(chat_id)
        if v:
            v.typing[name] = (verb, time.time())
            if v is self.view:
                self.show_typing()

    def on_typing_tick(self, _evt):
        now = time.time()
        for v in self.views:
            for n in [n for n, (_verb, t) in v.typing.items() if now - t > 6]:
                del v.typing[n]
        self.show_typing()
        self.expire_online(now)

    def expire_online(self, now):
        """Whoever has not been online for more than 60 s no longer counts as online."""
        changed = False
        for c in self.chats.values():
            if c.online and c.online_until and c.online_until <= now:
                c.online = False
                changed = True
        for v in self.views:
            for m in v.members:
                if m.online and m.online_until and m.online_until <= now:
                    m.online = False
                    changed = True
        if changed:
            self.request_sidebar()

    def show_typing(self):
        t = self.view.typing
        if t:
            parts = [_(TYPING.get(verb, TYPING["typing"])).format(name=n) for n, (verb, _t) in t.items()]
            self._typing_text = ", ".join(parts) + "…"
            self.SetStatusText(self._typing_text, 0)
        elif getattr(self, "_typing_text", None):
            if self.GetStatusBar().GetStatusText(0) == self._typing_text:
                self.SetStatusText("", 0)
            self._typing_text = None

    def on_user_status(self, user_id, until, seen=None):
        """until: until when the person counts as online (see backend_tg.online_until);
        seen: time last seen when Telegram reports 'offline'."""
        online = until > time.time()
        if online and self.is_watched(user_id):     # /notify (frame_watch.py): was that person offline?
            c = self.chats.get(user_id)
            states = [m.online for v in self.views for m in v.members if m.user_id == user_id]
            was = c.online if c else any(states)
            if not was:
                self.came_online(user_id)
        for v in self.views:
            for m in v.members:
                if m.user_id == user_id and not m.is_me:
                    m.online, m.online_until = online, until
        c = self.chats.get(user_id)
        if c:
            c.online_until = until
            if c.online != online:
                c.online = online
                self.request_sidebar()
        v = self.view_for(user_id)             # update the "Last seen" header live
        if v and v.header:
            seen = (_("online now") if seen is None and online
                    else _("at {time}").format(time=time.strftime('%H:%M', time.localtime(seen or time.time()))))
            key = _("Last seen")
            v.header = [[(k, seen if k == key else val) for k, val in line] for line in v.header]
            if v is self.view:
                self.render_header()

    def on_media(self, chat_id, msg_id, upd):
        for v in self.views:                         # chat and possibly a shared-media tab
            if self.chat_id_of(v) != chat_id:
                continue
            m = v.by_id.get(msg_id)
            if m and m.media:
                for k, val in upd.items():
                    setattr(m.media, k, val)
                m.media.loading = False
                if v is self.view:
                    self.request_render()

    def on_members(self, chat_id, members):
        v = self.view_for(chat_id)
        if v:
            v.members = members
            if v is self.view:
                self.update_title()

    def on_reactions(self, chat_id, allowed):
        """None = all default reactions; otherwise the list the chat allows."""
        self.allowed_reactions[chat_id] = allowed

    def on_header(self, chat_id, lines):
        v = self.view_for(chat_id)
        if v:
            lines = [list(line) for line in lines] or [[]]
            lines[0].append((_("Shared"), f"shared:{chat_id}"))
            v.header = lines
            if v is self.view:
                self.render_header()
