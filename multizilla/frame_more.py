"""Muting, pinning messages, polls, sending silently or later, blocking, profile,
searching all chats and bot buttons.

Part of MainFrame (see ui.py)."""
import datetime as dt

import wx

from .cmdparse import parse_duration, parse_poll, parse_when
from .config import APP
from .model import plain_to_html
from .render import time_stamp
from .i18n import _, N_, ngettext

MUTE_CHOICES = [(N_("1 &hour"), 3600), (N_("&8 hours"), 8 * 3600), (N_("2 &days"), 2 * 86400), (N_("&Forever"), None)]


class MoreMixin:
    # ------------------------------------------------------------ links
    def on_link_more(self, href):
        """New kinds of links in the message window. True if handled here."""
        kind, _, rest = href.partition(":")
        if kind in ("vote", "votesend", "unvote"):
            ref, _, idx = rest.rpartition(":") if kind == "vote" else (rest, "", "")
            v, m = self.find_msg(ref)
            if m and m.media and m.media.poll:
                self.poll_click(v, m, kind, int(idx) if idx else None)
            return True
        if kind == "btn":
            chat, mid, r, c = rest.split(":")
            v, m = self.find_msg(f"{chat}:{mid}")
            if m:
                self.button_click(v, m, int(r), int(c))
            return True
        if kind == "jump":
            chat, mid = rest.rsplit(":", 1)
            info = self.chats.get(int(chat))
            if info:
                self.open_and_jump(info, int(mid))
            return True
        if self.on_link_extras(kind, rest):          # frame_extras.py
            return True
        if kind == "sess":
            self.end_session(rest)
            return True
        if kind == "sched":
            chat, mid, what = rest.split(":")
            self.scheduled_action(int(chat), int(mid), what)
            return True
        return False

    def open_and_jump(self, info, mid):
        v = self.open_chat(info)
        if v.loaded:
            self.jump_to_message(v, mid)
        else:
            v.pending_jump = mid                 # see chat_loaded

    # -------------------------------------------------------- commands
    def command_more(self, cmd, arg):
        """Commands from this part. True if the command belongs here."""
        v = self.view
        b = self.backend
        chat = self.chats.get(v.chat.id, v.chat) if v.chat else None

        def need_chat():
            if not chat:
                self.add_info(None, _("/{command} only works in a chat.").format(command=cmd), "error")
            return bool(chat)

        if cmd == "mute":
            if need_chat():
                try:
                    secs = parse_duration(arg) if arg else None
                except ValueError as e:
                    self.add_info(v.id, str(e), "error")
                    return True
                self.mute_chat(chat, secs)
        elif cmd == "unmute":
            if need_chat():
                self.mute_chat(chat, 0)
        elif cmd in ("silent", "stil") and arg:
            self.send(arg, silent=True)
        elif cmd in ("schedule", "later"):
            if need_chat():
                try:
                    when, text = parse_when(arg)
                except ValueError as e:
                    self.add_info(v.id, str(e), "error")
                    return True
                if not text:
                    self.add_info(v.id, _("Usage: /schedule <time> <text>, e.g. /schedule 18:30 Dinner is ready"), "error")
                    return True
                self.send(text, schedule=when)
        elif cmd == "scheduled":
            if need_chat():
                self.show_scheduled(chat)
        elif cmd in ("block", "unblock"):
            if arg:
                b.find_chat(arg, lambda info: self.block_user(info, cmd == "block") if info else
                            self.add_info(None, _("Nobody found for “{text}”.").format(text=arg), "error"))
            elif need_chat():
                self.block_user(chat, cmd == "block")
        elif cmd == "blocked":
            self.show_blocked()
        elif cmd == "bio":
            self.set_bio(arg if arg else None)
        elif cmd == "username":
            self.set_username(arg if arg else None)
        elif cmd in ("photo", "avatar"):
            self.choose_profile_photo()
        elif cmd in ("search", "find", "zoek"):
            self.search_all(arg or None)
        elif cmd == "poll":
            if need_chat():
                self.send_poll(arg)
        elif cmd == "pinmsg":
            if need_chat():
                m = self.last_msg()
                if m:
                    self.pin_msg(v, m, True)
        elif cmd == "unpinmsg":
            if need_chat():
                m = next((x for x in reversed(v.msgs) if x.pinned), None)
                if m:
                    self.pin_msg(v, m, False)
                else:
                    self.add_info(v.id, _("No pinned message in what is loaded. Right-click the message › Unpin message."), "error")
        else:
            return self.command_groups(cmd, arg)      # frame_groups.py
        return True

    HELP_MORE = [
        N_("/mute [1h|8h|2d|forever] · /unmute — mute the current chat (no notifications) or unmute it"),
        N_("/silent <text> — send without a notification for the recipient"),
        N_("/schedule <time> <text> — send later (18:30, +30m, tomorrow 9:00, 24/12 18:00) · "
           "/scheduled — show scheduled messages"),
        N_("/poll [-m] [-o] Question? | option 1 | option 2 — poll (-m: multiple answers, -o: public, "
           "*option: quiz with the correct answer)"),
        N_("/pinmsg · /unpinmsg — pin the last message / unpin the pinned message (also via right-click)"),
        N_("/block · /unblock [name] — block or unblock someone · /blocked — blocked people"),
        N_("/bio <text> · /username <name> · /photo — change your profile (also: Telegram › Edit profile…)"),
        N_("/search <text> — search in all your chats (Ctrl+Shift+F)"),
    ]

    def last_msg(self):
        return next((m for m in reversed(self.view.msgs) if m.kind == "msg" and m.id > 0), None)

    # -------------------------------------------------------------- muting
    def mute_chat(self, info, seconds):
        if not self.backend:
            return

        def done(muted):
            self.on_muted(info.id, muted)
            if not muted:
                what = _("{name} no longer muted")
            elif seconds is None:
                what = _("{name} muted")
            else:
                until = dt.datetime.now().astimezone() + dt.timedelta(seconds=seconds)
                what = _("{name} muted until {time}")
            self.SetStatusText(what.format(name=info.title, time=time_stamp(until) if muted and seconds else ""), 0)
        self.backend.set_muted(info.id, seconds, done)

    def on_muted(self, chat_id, muted):
        c = self.chats.get(chat_id)
        if c:
            c.muted = muted
        v = self.view_for(chat_id)
        if v and v.chat is not c:
            v.chat.muted = muted
        self.request_sidebar()

    def chat_menu_more(self, info):
        """Extra lines for the right-click menu of a chat in the sidebar: [(label, fn or submenu)]."""
        return self.manage_menu(info)

    def mute_menu(self, info):
        """[(label, fn)] for the Mute submenu in the sidebar."""
        if info.muted:
            return [(_("&Unmute"), lambda: self.mute_chat(info, 0))]
        return [(_(label), lambda s=secs: self.mute_chat(info, s)) for label, secs in MUTE_CHOICES]

    # -------------------------------------------------- pinning messages
    def pin_msg(self, v, m, pin):
        if not (self.backend and v.chat):
            return
        notify = False
        if pin and v.type in ("group", "supergroup"):
            dlg = wx.RichMessageDialog(self, _("Pin this message in {name}?\n\n{text}").format(name=v.title, text=m.snippet(120)),
                                       _("Pin message"), wx.YES_NO | wx.ICON_QUESTION)
            dlg.SetYesNoLabels(_("&Pin message"), _("&Cancel"))
            dlg.ShowCheckBox(_("Notify all members"), False)
            try:
                if dlg.ShowModal() != wx.ID_YES:
                    return
                notify = dlg.IsCheckBoxChecked()
            finally:
                dlg.Destroy()

        def done(_res):
            self.SetStatusText(_("Message pinned") if pin else _("Message unpinned"), 0)
        self.backend.pin_message(v.chat.id, m.id, pin, done, notify=notify)

    # ------------------------------------------------------------ polls
    def poll_click(self, v, m, kind, idx):
        p = m.media.poll
        if kind == "unvote":
            self.backend.vote(v.chat.id, m.id, [], lambda _r: self.SetStatusText(_("Vote retracted"), 0))
            return
        if kind == "votesend":
            pick = sorted(p.get("pick") or ())
            if pick:
                self.backend.vote(v.chat.id, m.id, pick, lambda _r: self.SetStatusText(_("Voted"), 0))
            return
        if p["closed"] or p["voted"]:
            return
        if p["multiple"]:                        # tick first, then "vote"
            pick = set(p.get("pick") or ())
            pick ^= {idx}
            p["pick"] = pick
            self.request_render()
            return
        self.backend.vote(v.chat.id, m.id, [idx], lambda _r: self.SetStatusText(_("Voted"), 0))

    def send_poll(self, arg):
        v = self.view
        try:
            question, opts, multiple, correct, anonymous = parse_poll(arg)
        except ValueError as e:
            self.add_info(v.id, str(e), "error")
            return
        if not v.can_send:
            self.add_info(v.id, _("You can't write in this chat."), "error")
            return

        def ok(msg):
            v.add(msg)
            if v is self.view:
                self.force_bottom = True
                self.request_render()
        self.backend.send_poll(v.chat.id, question, opts, ok, multiple=multiple,
                               quiz_answer=correct, anonymous=anonymous)

    # ------------------------------------------------------------ bot buttons
    def button_click(self, v, m, r, c):
        try:
            text, kind, url = m.buttons[r][c]
        except (IndexError, TypeError):
            return
        if kind == "text":                       # plain keyboard: send the text
            self.send(text)
            return
        if kind == "copy":
            self._clip(url or text)
            return
        self.SetStatusText(f"„{text}”…", 0)

        def done(res):
            self.SetStatusText("", 0)
            if not res:
                return
            what, val = res
            if what == "url":
                if wx.MessageBox(_("The bot wants to open this link:\n\n{url}\n\nOpen it in your browser?").format(url=val), APP,
                                 wx.YES_NO | wx.ICON_QUESTION, self) == wx.YES:
                    wx.LaunchDefaultBrowser(val)
            elif what == "alert":
                wx.MessageBox(val, v.title, wx.OK | wx.ICON_INFORMATION, self)
            else:
                self.SetStatusText(val, 0)
                self.add_info(v.id, f"{v.title}: {val}")
        self.backend.press_button(v.chat.id, m.id, r, c, done)

    # --------------------------------------------------- scheduled messages
    def show_scheduled(self, info):
        def done(items):
            if not items:
                self.add_info(info.id, _("No scheduled messages in this chat."))
                return
            self.add_info(info.id, ngettext("{n} scheduled message:", "{n} scheduled messages:", len(items)).format(n=len(items)))
            for mid, date, text in items:
                snippet = " ".join(text.split())[:100]
                self.add_info(info.id, "", html_text=(
                    f"{time_stamp(date.astimezone())} — {plain_to_html(snippet)} "
                    f'· <a href="sched:{info.id}:{mid}:send">{_("send now")}</a> '
                    f'· <a href="sched:{info.id}:{mid}:del">{_("delete")}</a>'))
        self.backend.scheduled(info.id, done)

    def scheduled_action(self, chat_id, mid, what):
        if not self.backend:
            return
        if what == "del":
            if wx.MessageBox(_("Delete this scheduled message?"), APP, wx.YES_NO | wx.ICON_QUESTION, self) != wx.YES:
                return
            self.backend.delete_scheduled(chat_id, [mid], lambda _r: self.add_info(chat_id, _("Scheduled message deleted.")))
        else:
            self.backend.send_scheduled_now(chat_id, [mid], lambda _r: self.add_info(chat_id, _("Scheduled message sent now.")))

    # ------------------------------------------------------------ blocking
    def block_user(self, info, block):
        if not self.backend or info.type != "private" or info.id == self.me_id:
            self.add_info(None, _("You can only block people."), "error")
            return
        if block and wx.MessageBox(
                _("Block {name}?\n\nThat person can then no longer send you messages and "
                  "no longer sees your profile photo and online status.").format(name=info.title), APP, wx.YES_NO | wx.ICON_WARNING, self) != wx.YES:
            return

        def done(blocked):
            info.blocked = blocked
            text = (_("{name} is blocked.") if blocked else _("{name} is unblocked.")).format(name=info.title)
            self.add_info(None, text)
            self.SetStatusText(text, 0)
        self.backend.set_blocked(info.id, block, done)

    def show_blocked(self):
        def done(users):
            if not users:
                self.add_info(None, _("You haven't blocked anyone."), show=True)
                return
            links = ", ".join(f'<a href="tg://user?id={uid}">{plain_to_html(name)}</a>'
                              + (f" (@{plain_to_html(un)})" if un else "") for uid, name, un in users)
            self.add_info(None, "", html_text=_("Blocked ({n}): {list} · /unblock name to unblock").format(n=len(users), list=links),
                          show=True)
        self.backend.blocked_list(done)

    # -------------------------------------------------------------- profile
    def edit_profile(self):
        if not self.backend:
            return
        from .dialogs_more import ProfileDialog

        def got(prof):
            with ProfileDialog(self, *prof) as dlg:
                self.scale_dialog(dlg)
                if dlg.ShowModal() != wx.ID_OK:
                    return
                first, last, username, bio, photo = dlg.values()
            name = f"{first} {last}".strip()
            if name and (first, last) != tuple(prof[:2]):
                def renamed(new):
                    self.me_name = new
                    self.nick_btn.SetLabel(new)
                    self.root.Layout()
                    self.add_info(None, _("Your name is now {name}").format(name=new))
                self.backend.set_name(name, renamed)
            if username != prof[2]:
                self.set_username(username, ask=False)
            if bio != prof[3]:
                self.set_bio(bio, ask=False)
            if photo == "":
                self.backend.delete_photo(lambda ok: self.add_info(None, _("Profile photo removed.") if ok else
                                                                   _("You had no profile photo.")))
            elif photo:
                self.backend.set_photo(photo, lambda _r: self.add_info(None, _("New profile photo set.")))
        self.backend.profile(got)

    def set_bio(self, text=None, ask=True):
        if text is None:
            self.edit_profile()
            return
        if len(text) > 70:
            self.add_info(None, _("Your bio can be at most 70 characters long (now {n}).").format(n=len(text)), "error")
            return
        self.backend.set_bio(text, lambda t: self.add_info(None, _("Your bio is now: {text}").format(text=t) if t else _("Your bio was cleared.")))

    def set_username(self, name=None, ask=True):
        if name is None:
            self.edit_profile()
            return

        def done(new):
            self.add_info(None, _("Your username is now @{name}.").format(name=new) if new else _("Your username was cleared."))
        self.backend.set_username(name.strip().lstrip("@"), done)

    def choose_profile_photo(self):
        if not self.backend:
            return
        with wx.FileDialog(self, _("New profile photo"), wildcard=_("Images") + "|*.jpg;*.jpeg;*.png;*.webp|" + _("All files") + "|*.*",
                           style=wx.FD_OPEN | wx.FD_FILE_MUST_EXIST) as dlg:
            if dlg.ShowModal() != wx.ID_OK:
                return
            path = dlg.GetPath()
        self.backend.set_photo(path, lambda _r: self.add_info(None, _("New profile photo set.")))

    # ------------------------------------------------- searching all chats
    def search_all(self, query=None):
        if not self.backend:
            return
        if query is None:
            with wx.TextEntryDialog(self, _("Search in all your chats:"), APP) as dlg:
                if dlg.ShowModal() != wx.ID_OK or not dlg.GetValue().strip():
                    return
                query = dlg.GetValue().strip()
        self.SetStatusText(_("Searching for “{text}” in all your chats…").format(text=query), 0)

        def done(hits):
            self.SetStatusText("", 0)
            if not hits:
                self.add_info(None, _("Nothing found for “{text}”.").format(text=query), show=True)
                return
            self.add_info(None, ngettext("{n} result for “{text}” in all your chats (click to go there):",
                                          "{n} results for “{text}” in all your chats (click to go there):",
                                          len(hits)).format(n=len(hits), text=query), show=True)
            for info, mid, date, nick, text in hits:
                self.chats.setdefault(info.id, info)
                snippet = " ".join((text or "").split())
                if len(snippet) > 120:
                    snippet = snippet[:119] + "…"
                self.add_info(None, "", html_text=(
                    f'<a href="jump:{info.id}:{mid}">{time_stamp(date)} · <b>{plain_to_html(info.title)}</b></a> '
                    f'— {plain_to_html(nick)}: {plain_to_html(snippet)}'))
        self.backend.search_global(query, done)
