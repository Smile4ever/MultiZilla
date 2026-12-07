"""Connecting, logging in and events from the backend (messages, status, members).

Part of MainFrame (see ui.py)."""
import json
import os
import time

import wx

from .config import APP, read_keyfile
from .dialogs import ID_DEMO, SetupDialog
from .model import Msg, View, plain_to_html
from .networks import forget_token, network_of, read_token
from .widgets import FRIENDS_FILE
from .i18n import _, N_, ngettext

# What the backend reports someone is doing (on_typing's verb) → status bar text
TYPING = {
    "typing": N_("{name} is typing"),
    "audio": N_("{name} is recording audio"),
    "video": N_("{name} is recording a video"),
    "file": N_("{name} is sending a file"),
}


NET_NAMES = {"tg": "Telegram", "dc": "Discord"}


class BackendMixin:
    # --------------------------------------------------------- connecting
    def wanted_networks(self):
        """The networks you use (chosen in the wizard, then kept up to date by logging in
        and out). Older settings without that choice: Telegram."""
        nets = self.cfg.get("networks")
        return set(nets) if nets is not None else {"tg"}

    def set_network(self, net, on):
        nets = self.wanted_networks()
        if (net in nets) != on:
            nets = nets | {net} if on else nets - {net}
            self.cfg["networks"] = sorted(nets, key=lambda n: n != "tg")
            self.cfg.save()

    def connect(self, force_setup=False):
        """The networks you use, side by side (backend_multi.py): Telegram if you chose it
        (force_setup: you asked to log in to it now), Discord if you chose it or are logged in.
        Without a Telegram key (and Cancel in the setup dialog) only Discord starts."""
        if self.backend is not None:
            if not force_setup:
                return
            if wx.MessageBox(_("Reconnect? The current connection will be closed."), APP,
                             wx.YES_NO | wx.ICON_QUESTION, self) != wx.YES:
                return
            self.backend.shutdown()
            self.backend = None
        self.ready_nets = set()
        self.net_states = {}
        demo = self.demo_requested
        nets = self.wanted_networks()
        token = None if demo else read_token()
        want_dc = not demo and bool(token or getattr(self, "want_discord", False) or "dc" in nets)
        self.want_discord = False
        want_tg = demo or force_setup or "tg" in nets
        if force_setup and not demo:
            self.set_network("tg", True)
        keys = None if demo or not want_tg else read_keyfile()
        if not want_tg:
            if not want_dc:
                self.add_info(None, _("Not connected. Choose MultiZilla › Accounts… to log in."))
                return
        elif keys and not force_setup:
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
                elif want_dc:
                    want_tg = False                  # no Telegram, but Discord yes
                else:
                    self.add_info(None, _("Not connected. Choose MultiZilla › Accounts… to log in."))
                    return
        if demo:
            from .backend_demo import DemoBackend
            self.backend = DemoBackend(self)
            self.backend.start()
            return
        from .backend_multi import MultiBackend
        self.backend = MultiBackend(self)
        if want_tg:
            from .backend_tg import TelegramBackend
            from .frame_extras import session_path
            api_id, api_hash = self.cfg["api_id"], self.cfg["api_hash"]
            self.backend.add("tg", lambda ui: TelegramBackend(ui, api_id, api_hash,
                                                              session=session_path(self.cfg.get("account") or "")))
        if want_dc:
            self.add_discord(token, start=False)     # token None on the first login
        self.update_net_title()
        self.backend.start()

    # ----------------------------------------------------------------- Discord
    def add_discord(self, token, start=True):
        """Discord runs in a hidden WebView with the real Discord web app (backend_dcweb).
        token None: the first login, where Discord's own login page is shown."""
        from . import backend_dcweb
        part = self.backend.add("dc", lambda ui: backend_dcweb.DiscordWebBackend(ui, token))
        if start:
            part.start()
        self.update_net_title()
        return True

    def discord_login(self):
        """Accounts › Discord › Log in…: opens the real Discord in a window; after you log in,
        MultiZilla keeps the session and shows your Discord chats next to Telegram."""
        if self.backend is not None and getattr(self.backend, "has", lambda n: False)("dc"):
            part = self.backend.part("dc")
            if part is not None and hasattr(part, "show_login"):
                part.show_login()          # already connecting: just show its window
            if self.backend.part("dc").ready and wx.MessageBox(
                    _("You are already logged in to Discord. Log in again (with another account)?"),
                    APP, wx.YES_NO | wx.ICON_QUESTION, self) == wx.YES:
                forget_token()
                self.discord_drop()
            else:
                return
        if self.backend is not None and self.backend.is_demo:
            self.add_info(None, _("Discord is not available in demo mode."), "error", show=True)
            return
        if not self._warn_discord():
            return
        self.set_network("dc", True)
        if self.backend is None:
            self.want_discord = True       # connect() then also starts Discord (login window)
            self.connect()
        else:
            self.add_discord(read_token())

    def discord_window(self):
        """Accounts › Discord › Show the Discord window: the real Discord page MultiZilla runs in the
        background, e.g. for a captcha or a warning from Discord."""
        part = self.backend.part("dc") if self.backend is not None and hasattr(self.backend, "part") else None
        if part is None or not hasattr(part, "show_login"):
            self.add_info(None, _("You are not logged in to Discord."), show=True)
            return
        part.show_login()

    def _warn_discord(self):
        return wx.MessageBox(_(
            "Discord doesn't allow other programs to use your account, and can block it for that "
            "without warning. You decide whether you take that risk.\n\n"
            "MultiZilla opens the real Discord in a window. Log in there as usual; MultiZilla then "
            "keeps your session and shows your Discord chats next to Telegram."), APP,
            wx.OK | wx.CANCEL | wx.ICON_WARNING, self) == wx.OK

    def discord_logout(self):
        if not read_token() and not (self.backend and getattr(self.backend, "has", lambda n: False)("dc")):
            self.add_info(None, _("You are not logged in to Discord."), show=True)
            return
        if wx.MessageBox(_("Log out of Discord? {app} forgets your Discord session; Telegram stays connected.").format(app=APP),
                         APP, wx.YES_NO | wx.ICON_QUESTION, self) != wx.YES:
            return
        forget_token()
        self.set_network("dc", False)
        self.discord_drop()
        self.add_info(None, _("Logged out of Discord."))

    def discord_drop(self):
        """Stop Discord and take its chats and tabs away."""
        self.drop_network("dc")

    def drop_network(self, net):
        """Close the tabs of one network, forget its chats and stop it; the other stays."""
        for i in range(len(self.views) - 1, 0, -1):
            cid = self.chat_id_of(self.views[i])
            if cid is not None and network_of(cid) == net:
                self.close_view(i, force=True)
        if self.backend is not None and getattr(self.backend, "has", lambda n: False)(net):
            self.backend.remove(net)
        self.ready_nets.discard(net)
        self.net_states.pop(net, None)
        self.net_accounts.pop(net, None)
        for cid in [c for c in self.chats if network_of(c) == net]:
            del self.chats[cid]
        self.views[0].header = [line for n, line in sorted(self.net_accounts.items(), key=lambda kv: kv[0] != "tg")]
        self.save_open_chats()
        self.update_net_title()
        self.show_net_state()
        self.request_sidebar()
        self.load_folders()

    def on_login_failed(self, net):
        if net == "dc":
            forget_token()
            self.add_info(None, _("Discord ended the session. That happens when you log out elsewhere or change your password, "
                                  "but also when Discord notices a program like MultiZilla. Look in the Discord app "
                                  "or your e-mail for a warning before you log in again via MultiZilla › Accounts…."), "error", show=True)
            wx.CallAfter(self.discord_drop)

    def update_net_title(self):
        """The first tab is called after the network(s): Telegram, Discord or MultiZilla."""
        nets = set(self.backend.parts) if self.backend is not None and hasattr(self.backend, "has") else {"tg"}
        View.network_title = "Telegram" if nets == {"tg"} else "Discord" if nets == {"dc"} else APP
        if hasattr(self, "tabbar"):
            self.tabbar.Refresh()

    def show_net_state(self):
        parts = [_("{network}: {state}").format(network=NET_NAMES[n], state=t)
                 for n, t in sorted(self.net_states.items(), key=lambda kv: kv[0] != "tg")]
        self.SetStatusWidths([-1, self.FromDIP(300 if len(parts) < 2 else 560)])
        self.SetStatusText("  ·  ".join(parts) or _("Telegram: not connected"), 1)

    def logout(self):
        if not self.backend:
            return
        if getattr(self.backend, "has", None) and not self.backend.has("tg"):
            self.discord_logout()
            return
        if wx.MessageBox(_("Log out? The session on this computer will be removed and you will have "
                           "to log in again with a code."), APP, wx.YES_NO | wx.ICON_WARNING, self) != wx.YES:
            return

        def done():
            self.set_network("tg", False)        # next start: no Telegram (log in again via Accounts)
            if getattr(self.backend, "has", None) and self.backend.has("dc"):
                self.drop_network("tg")              # Discord stays: only Telegram's chats and tabs go
            else:
                self.backend.shutdown()
                self.backend = None
                for i in range(len(self.views) - 1, 0, -1):
                    del self.views[i]
                self.SetStatusText(_("Telegram: not connected"), 1)
                self.save_open_chats()
            self.cfg.save()
            self.switch_to(0)
            self.add_info(None, _("Logged out."))
        self.backend.logout(done)

    # ------------------------------------------------ backend → interface
    def prompt(self, kind, text):
        if kind == "password":
            dlg = wx.PasswordEntryDialog(self, text, _("{app} – log in").format(app=APP))
        else:
            dlg = wx.TextEntryDialog(self, text, _("{app} – log in").format(app=APP))
        with dlg:
            return dlg.GetValue().strip() if dlg.ShowModal() == wx.ID_OK else None

    def on_state(self, text, connected, log=True, net="tg"):
        """log=False: only the status bar (e.g. the periodic lag measurement).
        net: which network it is about (see backend_multi.py); the status bar shows them all."""
        self.net_states[net] = text
        self.show_net_state()
        if log:
            several = self.backend is not None and len(getattr(self.backend, "parts", ())) > 1
            self.add_info(None, (NET_NAMES[net] + ": " + text) if several else text)

    def on_status(self, text):
        self.SetStatusText(text, 0)

    def on_error(self, text):
        self.add_info(self.view.id if self.view.chat else None, text, "error")
        self.SetStatusText(text, 0)

    def on_ready(self, name, username, me_id, dialogs, net="tg"):
        """A network is logged in and has its chat list. With Telegram and Discord side by
        side this comes once per network: the first one sets everything up, the next one
        adds its chats and reopens its tabs of last time without taking the focus away."""
        first = not self.ready_nets
        self.ready_nets.add(net)
        if not self.backend.is_demo:             # ready = connected (the lag measurement comes later)
            self.net_states[net] = _("connected")
            self.show_net_state()
        if net == "tg" and not self.backend.is_demo:
            part = self.backend.part("tg") if hasattr(self.backend, "part") else self.backend
            self.remember_account(getattr(part, "identity", lambda: None)())
        if first or net == "tg":                # Telegram's name and id ("Saved Messages") win
            self.me_name, self.me_id = name, me_id
            self.nick_btn.SetLabel(name)
            self.root.Layout()
        if first:
            self.chats = {}
        self.chats.update({c.id: c for c in dialogs})
        self.load_contacts()
        for i, c in enumerate(dialogs):
            c.rank = c.rank or -i            # latest activity (or Telegram's order)
            c.pin_order = i                  # pinned chats in Telegram's order
        unread = [c for c in dialogs if c.unread and not c.muted and not c.archived]
        n_main = sum(1 for c in dialogs if not c.archived)     # archived chats don't count
        n_arch = len(dialogs) - n_main
        n_text = str(n_main) + (" " + _("(+{n} archived)").format(n=n_arch) if n_arch else "")
        several = len(getattr(self.backend, "parts", ())) > 1
        self.net_accounts[net] = [
            (_("Account") if not several else NET_NAMES[net], name + (f"  (@{username})" if username else "")),
            (_("Status"), _("demo mode") if self.backend.is_demo else _("connected")),
            (_("Chats"), ngettext("{chats} · {n} with unread messages", "{chats} · {n} with unread messages",
                                  len(unread)).format(chats=n_text, n=len(unread)))]
        tab = self.views[0]
        tab.header = [line for n, line in sorted(self.net_accounts.items(), key=lambda kv: kv[0] != "tg")
                      if n in self.ready_nets]
        text = ngettext("Logged in as {name}. {chats} chat loaded.",
                        "Logged in as {name}. {chats} chats loaded.", n_main).format(name=name, chats=n_text)
        self.add_info(None, (NET_NAMES[net] + ": " + text) if several else text)
        if unread:
            links = ", ".join(f'<a href="chat:{c.id}">{plain_to_html(c.title)}</a> ({c.unread})' for c in unread[:25])
            tab.msgs.append(Msg.info("", html_text=_("Unread: {list}").format(list=links)))
        if first:
            self.add_info(None, _("Ctrl+O opens a chat, /list shows all chats, /help lists the commands."))

        if first:                                       # the tab that was active last time (switching
            self.want_active = self.cfg.get("active_chat")   # tabs meanwhile overwrites the setting)
        last = self.want_active
        mine = {c.id for c in dialogs}
        pinned = [cid for cid in self.cfg["pinned_tabs"] if cid in mine]
        wanted = [cid for cid in self.cfg["open_chats"] if cid in mine]
        order = self.cfg["pinned_tabs"] + self.cfg["open_chats"]
        for cid in dict.fromkeys(pinned + wanted):
            if self.view_for(cid) is None:
                v = self.open_chat(self.chats[cid], focus=False)
                v.pinned_tab = cid in pinned
        if not first:
            self.sort_restored_tabs(order)
        self.save_open_chats()
        target = next((i for i, v in enumerate(self.views) if i and v.chat and v.chat.id == last), None)
        if first:
            if last == 0:                               # last time the first tab was in front
                target = 0
            if target is None and len(self.views) > 1:
                target = 1
            self.auto_tab = self.views[target] if target is not None else None
            if target is not None:
                self.switch_to(target)
            else:
                self.refresh_all()
        elif target is not None and self.view is self.auto_tab:
            self.switch_to(target)                      # still on the tab chosen while waiting for this network
        else:
            self.tabbar.Refresh()
            self.request_sidebar()
        wx.CallLater(3000, lambda: self.check_friends(net))   # load the open chats first, then this in the background
        wx.CallLater(1500, self.load_folders)    # chat folders (frame_extras.py)

    def sort_restored_tabs(self, order):
        """Tabs that a later network reopened: back in last time's order among the others."""
        rank = {cid: i for i, cid in enumerate(dict.fromkeys(order))}
        tabs = self.views[1:]
        current = self.view
        keyed = [(rank.get(v.chat.id, len(rank) + n) if v.chat and not v.thread else None, n, v) for n, v in enumerate(tabs)]
        slots = [n for k, n, _v in keyed if k is not None]
        chats = sorted((x for x in keyed if x[0] is not None), key=lambda x: (not x[2].pinned_tab, x[0]))
        for n, (_k, _n, v) in zip(slots, chats):
            tabs[n] = v
        self.views[1:] = tabs
        self.active = self.views.index(current)

    def on_dialogs(self, dialogs, net="tg"):
        """A network reconnected from scratch (Discord after a long interruption): new list."""
        for c in dialogs:
            old = self.chats.get(c.id)
            if old is not None:
                c.rank = c.rank or old.rank
                c.pin_order = getattr(old, "pin_order", 0)
            self.chats[c.id] = c
        for v in self.views:
            if v.chat and v.chat.id in self.chats and network_of(v.chat.id) == net:
                v.chat = self.chats[v.chat.id]
        self.request_sidebar()

    # ------------------------------------------------- friends and acquaintances
    def load_sent(self):
        """When I last sent someone something (determined last time): the right order straight away."""
        try:
            with open(FRIENDS_FILE, encoding="utf-8") as f:
                return {int(k): v for k, v in json.load(f).items()}
        except (OSError, ValueError, AttributeError):
            return {}

    def check_friends(self, net=None):
        """Look up again for every private chat when I last sent something there
        (net: only the chats of that network)."""
        b = self.backend
        if not self or not b or not hasattr(b, "sent_times"):
            return
        days = max(1, int(self.cfg["friend_days"]))
        since = time.time() - days * 86400
        todo = []
        for c in self.chats.values():
            if c.type != "private" or net and network_of(c.id) != net:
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
            if not any(k == _("Network") for line in lines for k, _v in line):
                lines[0].append((_("Network"), NET_NAMES[network_of(chat_id)]))
            lines[0].append((_("Shared"), f"shared:{chat_id}"))
            v.header = lines
            if v is self.view:
                self.render_header()
