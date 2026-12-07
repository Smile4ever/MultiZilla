"""Creating and managing groups and channels, joining, adding contacts, sending a location
and a contact, drafts on all your devices, active sessions and privacy.

Part of MainFrame (see ui.py)."""
import threading
import time

import wx

from .cmdparse import parse_coords
from .config import APP
from .model import plain_to_html
from .networks import is_discord
from .render import time_stamp
from .i18n import _, N_, ngettext, fmt_int

# IRC-like commands for managing groups: command → (backend method, extra argument, message)
MEMBER_CMDS = {
    "kick": ("kick", (), N_("{name} was removed from the group.")),
    "ban": ("ban", (True,), N_("{name} is banned.")),
    "unban": ("ban", (False,), N_("{name} is no longer banned.")),
    "op": ("set_admin", (True,), N_("{name} is now an admin.")),
    "deop": ("set_admin", (False,), N_("{name} is no longer an admin.")),
}


def invite_hash(link):
    from .backend_tg_more import invite_hash as h       # not needed in the demo, without Telethon
    return h(link)


class GroupsMixin:
    def command_groups(self, cmd, arg):
        v = self.view
        chat = self.chats.get(v.chat.id, v.chat) if v.chat else None
        group = chat if chat and chat.type in ("group", "supergroup", "channel") else None

        def need_group():
            if not group:
                self.add_info(v.id if v.chat else None, _("/{command} only works in a group or channel.").format(command=cmd), "error")
            return bool(group)

        if cmd in ("newgroup", "newchannel"):
            self.new_chat(cmd == "newchannel", arg)
        elif cmd in ("invite", "add") and arg and not arg.startswith("+"):
            if need_group():
                self.backend.add_members(group.id, [a.strip() for a in arg.split(",") if a.strip()],
                                         self.members_added(group))
        elif cmd in ("invite", "add") and not arg:
            if need_group():
                self.pick_members(group)
        elif cmd == "add" and arg.startswith("+"):
            self.add_contact(arg)
        elif cmd in MEMBER_CMDS and arg:
            if need_group():
                self.member_action(group, cmd, arg)
        elif cmd == "title" and arg:
            if need_group():
                self.backend.set_chat_title(group.id, arg, lambda t: self.on_renamed(group.id, t))
        elif cmd in ("topic", "about", "description"):
            if need_group():
                self.backend.set_chat_about(group.id, arg, lambda t: self.add_info(
                    group.id, _("New description: {text}").format(text=t) if t else _("Description cleared.")))
        elif cmd == "link":
            if need_group():
                self.copy_invite_link(group)
        elif cmd in ("location", "loc"):
            if chat:
                self.send_location(arg)
        elif cmd == "contact" and arg:
            if chat:
                self.send_contact_card(arg)
        elif cmd == "sessions":
            self.show_sessions()
        elif cmd == "privacy":
            self.edit_privacy()
        elif cmd in ("sticker", "emoji"):
            self.pick_sticker()
        elif cmd == "gif":
            self.pick_sticker("gifs")
        elif cmd in ("record", "voice"):
            self.toggle_record()
        elif cmd == "stories":
            self.show_stories()
        elif cmd == "topics":
            if chat and chat.forum:
                self.show_topics(chat.id)
            else:
                self.add_info(v.id if v.chat else None, _("This is not a group with topics (forum)."), "error")
        elif cmd == "account":
            main = ("", "main", "hoofdaccount")
            if arg in self.accounts() or arg in main:
                self.switch_account("" if arg in main else arg)
            else:
                self.add_info(None, _("Accounts: {list}. You add a new account via MultiZilla › Accounts….").format(
                    list=", ".join(f"{a or 'main'} ({self.account_label(a)})" for a in self.accounts())), "error")
        elif cmd in ("stalk", "unstalk"):
            self.stalk_cmd(arg, cmd == "stalk")
        elif cmd in ("notify", "unnotify"):
            self.notify_cmd(arg, None if cmd == "notify" else False)
        else:
            return False
        return True

    HELP_GROUPS = [
        N_("/newgroup [name] · /newchannel [name] — new group or new channel"),
        N_("/join <@channel|t.me link> — join, also via invite links (t.me/+…)"),
        N_("/invite [name, @user, …] — add members (without a name: choose from a list)"),
        N_("/kick · /ban · /unban · /op · /deop <name> — remove, ban, make admin or not"),
        N_("/title <name> · /topic <description> · /link — name, description or invite link of the group"),
        N_("/add +32470… First name [Last name] — add a phone number as a contact and open the chat"),
        N_("/location <lat, lon | address> — send a location · /contact <name> — send a contact card"),
        N_("/sessions — active sessions (devices) · /privacy — who may see what of you"),
        N_("/sticker · /gif — choose an emoji, sticker or GIF (Ctrl+E) · /record — record a voice message (Ctrl+R; "
           "again to send, Esc cancels)"),
        N_("/topics — topics of a forum group · click “💬 comments” under a channel post to comment"),
        N_("/stories — stories of your contacts · /account [name] — switch account (MultiZilla › Accounts…)"),
    ]

    # -------------------------------------------------------- new chats
    def people(self):
        return [c for c in self.chats.values() if c.type == "private" and not c.bot and c.id != self.me_id]

    def new_chat(self, channel=False, name=""):
        if not self.backend:
            return
        from .dialogs_more import PeoplePicker
        kind = "channel" if channel else "group"
        title = _("New channel – choose members") if channel else _("New group – choose members")
        with PeoplePicker(self, self.people(), title, with_name=True, kind=kind) as dlg:
            self.scale_dialog(dlg)
            if name:
                dlg.name.SetValue(name)
            if dlg.ShowModal() != wx.ID_OK:
                return
            name, about, ids = dlg.values()
        self.SetStatusText((_("Creating channel “{name}”…") if channel else _("Creating group “{name}”…")).format(name=name), 0)

        def done(info, failed):
            self.chats[info.id] = info
            self.request_sidebar()
            self.open_chat(info)
            text = (_("Channel “{name}” created.") if channel else _("Group “{name}” created.")).format(name=info.title)
            if failed:
                text += " " + ngettext("{n} person couldn't be added (privacy settings); send them the invite link (/link).",
                                       "{n} people couldn't be added (privacy settings); send them the invite link (/link).",
                                       len(failed)).format(n=len(failed))
            self.add_info(info.id, text)
        self.backend.create_chat(name, about, ids, channel, done)

    def pick_members(self, group):
        from .dialogs_more import PeoplePicker
        with PeoplePicker(self, self.people(), _("Add members to {name}").format(name=group.title)) as dlg:
            self.scale_dialog(dlg)
            if dlg.ShowModal() != wx.ID_OK:
                return
            ids = dlg.values()[2]
        if ids:
            self.backend.add_members(group.id, ids, self.members_added(group))

    def members_added(self, group):
        return lambda n: self.add_info(group.id, ngettext("{n} member added.", "{n} members added.", n).format(n=n))

    # ------------------------------------------------------- managing members
    def member_target(self, group, name):
        """Looks a name up in the member list of the open group first (exact, then prefix)."""
        v = self.view_for(group.id)
        q = name.strip().lstrip("@").lower()
        if v and v.members and not name.startswith(("@", "+")) and not q.isdigit():
            exact = [m for m in v.members if m.name.lower() == q]
            start = [m for m in v.members if m.name.lower().startswith(q)]
            hit = (exact or start or [None])[0]
            if hit and hit.user_id:
                return hit.user_id, hit.name
        return name, name

    def member_action(self, group, cmd, name, user_id=None):
        method, extra, done = MEMBER_CMDS[cmd]
        target, label = (user_id, name) if user_id else self.member_target(group, name)
        if cmd in ("kick", "ban") and wx.MessageBox(
                (_("Remove {name} from {group}?") if cmd == "kick" else _("Ban {name} from {group}?")).format(
                    name=label, group=group.title), APP,
                wx.YES_NO | wx.ICON_WARNING, self) != wx.YES:
            return
        getattr(self.backend, method)(group.id, target, *extra,
                                      lambda who: self.add_info(group.id, _(done).format(name=who)))

    def is_admin(self, v):
        """Am I the owner or an admin of this chat (according to the member list)?"""
        return any(mm.is_me and mm.role in ("owner", "admin") for mm in v.members)

    EDIT_LIMIT = 48 * 3600          # Telegram: own messages can be edited for 48 hours

    def can_edit(self, v, m):
        if not (m.out and m.kind == "msg" and m.id > 0):
            return False
        if m.media and m.media.kind in ("sticker", "poll", "dice", "location", "contact"):
            return False
        if not (m.plain or m.media):
            return False
        if v.chat and v.chat.id == self.me_id:      # Saved Messages: always
            return True
        if v.chat and is_discord(v.chat.id):        # Discord: always, but only the text
            return bool(m.plain) and (m.grouped_id is None or m.id == m.grouped_id)
        return time.time() - m.date.timestamp() < self.EDIT_LIMIT

    def remove_member(self, info):
        """Choose a member from the member list and remove them from the group."""
        v = self.view_for(info.id)
        people = [mm for mm in (v.members if v else []) if not mm.is_me and mm.user_id and mm.role != "owner"]
        if not people:
            self.add_info(info.id if v else None, _("Open the group first, so the member list is loaded "
                                                   "(or use /kick name)."), "error")
            return
        with wx.SingleChoiceDialog(self, _("Who do you want to remove from the group?"),
                                   _("Remove member from {name}").format(name=info.title),
                                   [mm.name + (" " + _("(admin)") if mm.role == "admin" else "") for mm in people]) as dlg:
            if dlg.ShowModal() != wx.ID_OK:
                return
            who = people[dlg.GetSelection()]
        self.member_action(info, "kick", who.name, who.user_id)

    def on_renamed(self, chat_id, title):
        c = self.chats.get(chat_id)
        if c:
            c.title = title
        v = self.view_for(chat_id)
        if v:
            v.chat.title = title
            if v is self.view:
                self.update_title()
        self.tabbar.Refresh()
        self.request_sidebar()

    def copy_invite_link(self, group):
        def done(link):
            self._clip(link)
            self.add_info(group.id, _("Invite link (copied): {link}").format(link=link))
        self.backend.invite_link(group.id, done)

    def rename_chat(self, info):
        with wx.TextEntryDialog(self, _("New name:"), APP, info.title) as dlg:
            if dlg.ShowModal() == wx.ID_OK and dlg.GetValue().strip():
                self.backend.set_chat_title(info.id, dlg.GetValue().strip(), lambda t: self.on_renamed(info.id, t))

    def edit_about(self, info):
        with wx.TextEntryDialog(self, _("Description (empty = clear):"), APP, style=wx.OK | wx.CANCEL | wx.TE_MULTILINE) as dlg:
            if dlg.ShowModal() == wx.ID_OK:
                self.backend.set_chat_about(info.id, dlg.GetValue().strip(), lambda t: self.add_info(
                    info.id, _("Description changed.")))

    def chat_photo(self, info):
        with wx.FileDialog(self, _("New photo for {name}").format(name=info.title), wildcard=_("Images") + "|*.jpg;*.jpeg;*.png;*.webp",
                           style=wx.FD_OPEN | wx.FD_FILE_MUST_EXIST) as dlg:
            if dlg.ShowModal() == wx.ID_OK:
                self.backend.set_chat_photo(info.id, dlg.GetPath(), lambda _r: self.add_info(info.id, _("Photo changed.")))

    def manage_menu(self, info):
        """Manage submenu for groups and channels (sidebar)."""
        if info.type not in ("group", "supergroup", "channel"):
            return []
        return [(_("&Manage"), [
            (_("&Add members…"), lambda: self.pick_members(info)),
            (_("&Remove member…"), lambda: self.remove_member(info)),
            (_("Copy &invite link"), lambda: self.copy_invite_link(info)),
            (_("Re&name…"), lambda: self.rename_chat(info)),
            (_("Change &description…"), lambda: self.edit_about(info)),
            (_("Change &photo…"), lambda: self.chat_photo(info)),
        ])]

    # --------------------------------------------------------- joining
    def join_target(self, arg):
        """/join and t.me links: open the chat; if you are not a member yet, ask whether to join."""
        b = self.backend
        if invite_hash(arg):
            def checked(res):
                if res[0] == "member":
                    self.chats.setdefault(res[1].id, res[1])
                    self.open_chat(res[1])
                    return
                title, count, h, kind = res[1:]
                ask = (ngettext("Join the channel “{name}” ({n} member)?", "Join the channel “{name}” ({n} members)?", count)
                       if kind == "channel" else
                       ngettext("Join the group “{name}” ({n} member)?", "Join the group “{name}” ({n} members)?", count))
                if wx.MessageBox(ask.format(name=title, n=fmt_int(count)), APP,
                                 wx.YES_NO | wx.ICON_QUESTION, self) == wx.YES:
                    b.join_invite(h, self.joined)
            b.check_invite(arg, checked)
            return

        def found(info):
            if not info:
                self.add_info(None, _("No chat found for “{text}”.").format(text=arg), "error")
                return
            if info.left and info.type in ("channel", "supergroup"):
                self.open_chat(info)
                ask = (_("You're not a member of the channel “{name}”. Join now?") if info.type == "channel"
                       else _("You're not a member of the group “{name}”. Join now?"))
                if wx.MessageBox(ask.format(name=info.title), APP,
                                 wx.YES_NO | wx.ICON_QUESTION, self) == wx.YES:
                    b.join_public(info.id, self.joined)
                return
            self.open_chat(info)
        b.find_chat(arg, found)

    def joined(self, info):
        info.left = False
        self.chats[info.id] = info
        v = self.view_for(info.id)
        if v:
            v.chat = info
        self.request_sidebar()
        self.open_chat(info)
        self.add_info(info.id, _("You're now a member of {name}.").format(name=info.title))
        if v is self.view:
            self.switch_to(self.active)              # input line: now you can write

    # ----------------------------------------------------------- contacts
    def add_contact(self, arg=""):
        if not self.backend:
            return
        phone, _sep, name = arg.partition(" ")
        if not phone:
            with wx.TextEntryDialog(self, _("Phone number (international, e.g. +32470123456) and name:\n"
                                            "+32470123456 First name Last name"), APP) as dlg:
                if dlg.ShowModal() != wx.ID_OK:
                    return
                phone, _sep, name = dlg.GetValue().strip().partition(" ")
        first, _sep, last = name.strip().partition(" ")
        if not phone.startswith("+") or not first:
            self.add_info(None, _("Usage: /add +32470123456 First name [Last name]"), "error")
            return

        def done(info):
            if info is None:
                self.add_info(None, _("{phone} doesn't have Telegram, or can't be found by phone number.").format(phone=phone),
                              "error")
                return
            self.chats.setdefault(info.id, info)
            self.add_info(None, _("{name} was added to your contacts.").format(name=info.title))
            self.open_chat(self.chats[info.id])
        self.backend.add_contact(phone, first, last, done)

    def send_location(self, arg):
        v = self.view
        if not v.can_send:
            self.add_info(v.id, _("You can't write in this chat."), "error")
            return

        def send(lat, lon):
            def ok(msg):
                v.add(msg)
                if v is self.view:
                    self.force_bottom = True
                    self.request_render()
            self.backend.send_location(v.chat.id, lat, lon, ok)

        coords = parse_coords(arg)
        if coords:
            send(*coords)
            return
        if not arg:
            self.add_info(v.id, _("Usage: /location 51.054, 3.721 or /location Korenmarkt 1, Gent"), "error")
            return
        if wx.MessageBox(_("To find “{address}” on the map, the address is sent to OpenStreetMap (Nominatim). "
                           "Continue?").format(address=arg), APP, wx.YES_NO | wx.ICON_QUESTION, self) != wx.YES:
            return
        from .contacts import Geocoder
        self.SetStatusText(_("Looking up address…"), 0)

        def lookup():
            res = Geocoder()._query(arg)
            wx.CallAfter(found, res)

        def found(res):
            self.SetStatusText("", 0)
            if not res:
                self.add_info(v.id, _("Address not found: {address}").format(address=arg), "error")
            elif wx.MessageBox(_("Found: {place}\n\nSend this location to {name}?").format(place=f"{res[0]:.5f}, {res[1]:.5f}", name=v.title),
                               APP, wx.YES_NO | wx.ICON_QUESTION, self) == wx.YES:
                send(*res)
        threading.Thread(target=lookup, daemon=True).start()

    def send_contact_card(self, name):
        """Send a contact card: from Google Contacts (with a phone number) or a Telegram friend."""
        v = self.view
        q = name.strip().lower()
        hits = [c for c in self.contacts if q in c.get("name", "").lower() and c.get("phones")]
        if hits:
            c = hits[0]
            first, _sep, last = c["name"].partition(" ")
            phone = c["phones"][0]
        else:
            info = next((c for c in self.people() if q in c.title.lower() and c.phone), None)
            if not info:
                self.add_info(v.id, _("No contact with a phone number found for “{text}”.").format(text=name), "error")
                return
            first, _sep, last = info.title.partition(" ")
            phone = "+" + info.phone
        if wx.MessageBox(_("Send the contact card of {person} ({phone}) to {name}?").format(
            person=f"{first} {last}".strip(), phone=phone, name=v.title), APP,
                         wx.YES_NO | wx.ICON_QUESTION, self) != wx.YES:
            return

        def ok(msg):
            v.add(msg)
            if v is self.view:
                self.force_bottom = True
                self.request_render()
        self.backend.send_contact(v.chat.id, phone, first, last, ok)

    # ------------------------------------------------------------ drafts
    def sync_draft(self, v):
        """Send the draft to Telegram if it changed (when switching or closing a tab)."""
        if not (self.backend and v and v.chat and self.is_chat_view(v) and v.can_send):
            return
        old = getattr(v, "synced_draft", v.chat.draft or "")
        if v.draft != old:
            v.synced_draft = v.draft
            v.chat.draft = v.draft
            self.backend.save_draft(v.chat.id, v.draft)

    def on_draft(self, chat_id, text):
        """Draft changed on another device."""
        c = self.chats.get(chat_id)
        if c:
            c.draft = text
        v = self.view_for(chat_id)
        if not v or getattr(v, "synced_draft", None) == text:
            return
        v.synced_draft = text
        if v is self.view:
            if not self.input.GetValue().strip():
                self.input.ChangeValue(text)
                self.input.SetInsertionPointEnd()
        else:
            v.draft = text

    # ----------------------------------------------------- sessions, privacy
    def show_sessions(self):
        def done(items):
            self.add_info(None, _("Active sessions ({n}):").format(n=len(items)), show=True)
            for a in sorted(items, key=lambda a: (not a["current"], -(a["active"].timestamp() if a["active"] else 0))):
                when = _("this session") if a["current"] else (
                    _("active {when}").format(when=time_stamp(a["active"])) if a["active"] else "")
                text = (f"<b>{plain_to_html(a['device'])}</b> · {plain_to_html(a['platform'])} {plain_to_html(a['system'])}"
                        f" · {plain_to_html(a['app'])} · {plain_to_html(a['place'])} ({plain_to_html(a['ip'])}) · {when}")
                if not a["current"]:
                    text += f' · <a href="sess:{a["hash"]}">{_("log out")}</a>'
                self.add_info(None, "", html_text=text)
            if len(items) > 1:
                self.add_info(None, "", html_text=f'<a href="sess:others">{_("Log out all other sessions")}</a>')
        self.backend.sessions(done)

    def end_session(self, h):
        ask = (_("Log out all other sessions? Those devices will have to log in again.") if h == "others"
               else _("Log out this session? That device will have to log in again."))
        done = _("All other sessions logged out.") if h == "others" else _("Session logged out.")
        if wx.MessageBox(ask, APP, wx.YES_NO | wx.ICON_WARNING, self) != wx.YES:
            return
        self.backend.end_session(h if h == "others" else int(h), lambda _r: self.add_info(None, done))

    def edit_privacy(self):
        if not self.backend:
            return
        from .backend_tg_more import PRIVACY_KEYS
        from .dialogs_more import PrivacyDialog
        self.SetStatusText(_("Fetching privacy settings…"), 0)

        def got(current):
            self.SetStatusText("", 0)
            with PrivacyDialog(self, PRIVACY_KEYS, current) as dlg:
                self.scale_dialog(dlg)
                if dlg.ShowModal() != wx.ID_OK:
                    return
                changes = dlg.changes()
            labels = {k[0]: k[1] for k in PRIVACY_KEYS}
            values = {"all": _("everybody"), "contacts": _("my contacts"), "nobody": _("nobody")}
            for key, val in changes.items():
                self.backend.privacy_set(key, val, lambda r: self.add_info(
                    None, _("Privacy: {setting} → {value}").format(setting=_(labels[r[0]]), value=values[r[1]])))
        self.backend.privacy_get(got)
