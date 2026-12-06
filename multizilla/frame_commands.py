"""/commands, /whois, /help, choosing a chat and changing your name.

Part of MainFrame (see ui.py)."""

import wx

from .avatars import make_round
from .config import APP
from .dialogs import ChatPicker
from .model import plain_to_html
from .render import SCHEME_LABELS, SCHEMES, file_url, scheme_label
from .i18n import _, N_, ngettext


class CommandsMixin:
    def show_whois(self, v, lines, photo):
        """Whois answer in the Telegram tab: profile photo on the left (click = open large), the details on the right."""
        if not photo:
            for ln in lines:
                self.add_info(None, ln, show=True)
            return
        px = self.FromDIP(96)
        rnd = make_round(None, "", photo, px)
        text = "<br>".join(plain_to_html(ln) for ln in lines)
        self.add_info(None, "\n".join(lines), show=True, html_text=(
            f'<table cellspacing="0" cellpadding="0"><tr>'
            f'<td valign="top"><a href="photo:{photo}"><img src="{file_url(rnd)}" width="{px}" height="{px}"></a></td>'
            f'<td width="10"></td><td valign="top">{text}</td></tr></table>'))

    # ------------------------------------------------------------ sidebar
    def nick_target(self, href):
        """Message whose name can be clicked (someone else, a real user)."""
        if not href:
            return None
        v, m = self.find_msg(href[2:])
        if (m is None or m.out or not m.sender_id or m.sender_id <= 0 or m.sender_id == self.me_id
                or m.kind not in ("msg", "action", "join", "part") or not v or not v.chat):
            return None
        return m

    def user_private_id(self, user_id):
        if self.backend:
            self.backend.chat_for_user(user_id, lambda info: self.open_chat(info))

    # ---------------------------------------------------------- commands
    def command(self, line):
        cmd, _sep, arg = line.partition(" ")
        cmd, arg = cmd.lower(), arg.strip()
        v = self.view
        b = self.backend
        need_backend = cmd not in ("help", "clear", "motif", "scheme", "quit", "exit")

        def out(text, html_text=None):        # output of commands: always in the Telegram tab
            self.add_info(None, text, html_text=html_text, show=True)

        def err(text):                        # error: in the Telegram tab and on the status bar
            self.add_info(None, text, "error")
            self.SetStatusText(text, 0)
        if need_backend and not b:
            err(_("Not connected."))
            return
        if need_backend and self.command_more(cmd, arg):   # frame_more.py
            return
        if cmd == "help":
            self.cmd_help()
        elif cmd == "me" and arg:
            self.send(f"__{arg}__")
        elif cmd == "clear":
            v.msgs, v.by_id = [], {}
            v.has_older = bool(v.chat)
            self.request_render()
        elif cmd in ("query", "msg") and arg:
            target, _sep, rest = arg.partition(" ")

            def opened(info):
                if not info:
                    err(_("Nobody found for “{text}”.").format(text=target))
                    return
                self.open_chat(info)
                if rest:
                    wx.CallLater(600, lambda: self.send(rest))
            b.find_chat(target, opened)
        elif cmd in ("join", "open"):
            if not arg:
                self.pick_chat()
            else:
                self.join_target(arg)                # asks whether you want to join (frame_groups.py)
        elif cmd in ("part", "close", "leave"):
            self.close_view(self.active)
        elif cmd in ("closeall", "partall"):
            self.close_tabs()
        elif cmd in ("motif", "scheme") and arg:
            q = arg.lower()             # Dutch key, English or translated name
            match = [n for n in SCHEMES if any(x.lower().startswith(q) for x in
                                               (n, SCHEME_LABELS.get(n, n), scheme_label(n)))]
            if match:
                self.set_scheme(match[0])
            else:
                err(_("Schemes: {list}").format(list=", ".join(scheme_label(n) for n in SCHEMES)))
        elif cmd == "nick" and arg:
            self.change_name(arg)
        elif cmd == "reply" and arg:
            others = [m for m in v.msgs if m.kind == "msg" and not m.out and m.id > 0]
            if others:
                self.reply_to = others[-1]
            self.send(arg)
        elif cmd == "edit" and arg:
            m = self.last_own()
            if m and not self.can_edit(v, m):
                err(_("Your last message is older than 48 hours; Telegram doesn't allow editing it any more."))
            elif m:
                self.do_edit(m, arg)
        elif cmd == "whois" and arg:
            b.whois(arg, lambda res: self.show_whois(v, *res))
        elif cmd == "names":
            names = ", ".join(("@" if m.role in ("owner", "admin") else "") + m.name for m in v.members)
            out(_("Members of {name}: {list}").format(name=v.title, list=names) if names else
                _("No member list available for {name}.").format(name=v.title))
        elif cmd == "list":
            q = arg.lower()
            chats = [c for c in self.chats.values() if q in c.title.lower()]
            links = ", ".join(f'<a href="chat:{c.id}">{plain_to_html(c.title)}</a>' + (f" ({c.unread})" if c.unread else "")
                              for c in chats[:150])
            out("", ngettext("{n} chat: {list}", "{n} chats: {list}", len(chats)).format(n=len(chats), list=links))
        elif cmd == "delete":
            if v.chat:
                self.delete_chat(self.chats.get(v.chat.id, v.chat))
        elif cmd in ("pin", "unpin"):
            if v.chat:
                self.set_pinned(self.chats.get(v.chat.id, v.chat), cmd == "pin")
        elif cmd in ("archive", "unarchive"):
            if v.chat:
                self.set_archived(self.chats.get(v.chat.id, v.chat), cmd == "archive")
        elif cmd == "archived":
            self.toggle_archived()
        elif cmd in ("files", "media", "shared"):
            if v.chat:
                self.open_shared(v.chat)
        elif cmd in ("file", "upload", "send"):
            self.choose_files()
        elif cmd == "older":
            self.load_older()
        elif cmd in ("quit", "exit"):
            self.quit()
        elif cmd in ("save", "log"):
            self.save_chat()
        elif cmd == "logout":
            self.logout()
        elif v.chat and v.can_send and (v.chat.bot or v.type in ("group", "supergroup")):
            self.send("/" + line)            # bot command (/start, /mybots, /cmd@bot …): just send it
        else:
            err(_("Unknown command or missing argument: /{command}. Try /help, "
                  "or type //{line} to send it literally.").format(command=cmd, line=line))

    def cmd_help(self):
        lines = [
            N_("Commands:"),
            N_("/query <name|@user> [text] — open a private conversation (alias /msg)"),
            N_("/join <name|@channel|t.me link> — open a chat; without an argument: chat picker (Ctrl+O or Ctrl+J)"),
            N_("/list [filter] — show all chats (clickable)"),
            N_("/reply <text> — reply to the last message from someone else"),
            N_("/edit <text> — edit your last message (or: right-click › Edit)"),
            N_("/me <action> — italic message"),
            N_("/whois <name|@user> — info about someone · /names — member list"),
            N_("/file — send a file (also: drag, paste with Ctrl+V or the Attach… button)"),
            N_("/older — load older messages · /clear — clear the window"),
            N_("/motif default|dark|light · /nick <name> — change your Telegram name"),
            N_("/pin · /unpin — pin or unpin the current chat (also: right-click in the sidebar)"),
            N_("/archive · /unarchive — archive or unarchive the current chat · /archived — show/hide archived chats (Ctrl+Shift+A, or click ► Archived)"),
            N_("/delete — delete the current chat (groups/channels: leave); asks for confirmation first"),
            N_("/files — shared photos, videos, files and links of this chat"),
            N_("/save — save the conversation as a text file (Ctrl+S)"),
            N_("/part — close the tab (the Telegram tab disappears until something new arrives) · /closeall — close all tabs except pinned ones (Ctrl+Shift+W) · /logout — log out · /quit — quit"),
            *self.HELP_MORE,
            *self.HELP_GROUPS,
            *self.HELP_WATCH,
            N_("Click a timestamp or right-click a message to reply, react, forward, …"),
            N_("Formatting: **bold**, __italic__, `code`, [text](https://link) · // at the start sends a literal /"),
            N_("Bot commands (/start, /mybots, …) that MultiZilla doesn't know go to the chat as usual in bot conversations and groups"),
            N_("Keys: Alt+1…9 choose a tab · Ctrl+Tab, Alt+←/→ or Ctrl+PgUp/PgDn switch · Ctrl+Shift+PgUp/PgDn move a tab (or drag it with the mouse) · Ctrl+Shift+U next unread · PgUp/PgDn scroll · Esc cancels reply/edit"),
        ]
        for ln in lines:                      # in the Telegram tab, and show it
            self.add_info(None, _(ln), show=True)

    def change_name(self, name=None):
        if not self.backend:
            return
        if name is None:
            with wx.TextEntryDialog(self, _("Your name on Telegram (first name and optionally last name):"),
                                    APP, self.me_name) as dlg:
                if dlg.ShowModal() != wx.ID_OK or not dlg.GetValue().strip():
                    return
                name = dlg.GetValue().strip()
        elif wx.MessageBox(_("Change your Telegram name to “{name}”? Everyone sees the new name.").format(name=name), APP,
                           wx.YES_NO | wx.ICON_QUESTION, self) != wx.YES:
            return

        def done(new):
            self.me_name = new
            self.nick_btn.SetLabel(new)
            self.root.Layout()
            self.add_info(None, _("Your name is now {name}").format(name=new))
        self.backend.set_name(name, done)

    def pick_chat(self):
        if not self.backend:
            self.connect()
            return
        with ChatPicker(self, list(self.chats.values())) as dlg:
            self.scale_dialog(dlg)
            if dlg.ShowModal() != wx.ID_OK:
                return
            sel, q = dlg.selection(), dlg.query()
        if sel:
            self.open_chat(sel)
        elif q:
            self.command(f"join {q}")
