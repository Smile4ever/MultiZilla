"""Sidebar with friends and groups: list, search, archive, pinning, deleting.

Part of MainFrame (see ui.py)."""

import wx

from .networks import is_discord
from .widgets import fold, ARCHIVE_ROW, KNOWN_ROW, SPECIAL_ROWS
from .i18n import _


class SidebarMixin:
    def request_sidebar(self):
        if not self.sidebar_pending:
            self.sidebar_pending = True
            wx.CallAfter(self.render_sidebar)

    def split_sidebar(self):
        """Friends and groups on the left (default) or right, cfg["sash"] DIP wide."""
        w = self.FromDIP(self.cfg["sash"])
        if self.cfg["sidebar_right"]:
            self.splitter.SetSashGravity(1.0)        # window wider: the chat grows, the sidebar doesn't
            self.splitter.SplitVertically(self.inner, self.side_box, -w)
        else:
            self.splitter.SetSashGravity(0.0)
            self.splitter.SplitVertically(self.side_box, self.inner, w)

    def sash_moved(self, pos):
        """Remember the width of the sidebar (also when it is on the right)."""
        if self.cfg["sidebar_right"]:
            pos = self.splitter.GetClientSize().width - pos - self.splitter.GetSashSize()
        self.cfg["sash"] = self.ToDIP(pos)

    def set_sidebar_right(self, on):
        self.cfg["sidebar_right"] = on
        if self.splitter.IsSplit():
            self.splitter.Unsplit(self.side_box)
            self.split_sidebar()

    def unread_of(self, info):
        v = self.view_for(info.id)
        return v.unread if v else info.unread

    def render_sidebar(self):
        """Friends (private chats) at the top, groups and channels below; most recent first."""
        self.sidebar_pending = False
        if not self:
            return
        self.update_tray()
        want = self.cfg["show_users"]
        if want and not self.splitter.IsSplit():
            self.side_box.Show()
            self.split_sidebar()
        elif not want and self.splitter.IsSplit():
            self.splitter.Unsplit(self.side_box)
        if not want:
            return
        s = self.scheme
        # pinned first (in Telegram's order), then latest activity; the archive at the very bottom
        chats = sorted(self.chats.values(),
                       key=lambda c: (c.archived, not c.pinned, getattr(c, "pin_order", 0) if c.pinned else 0, -c.rank))
        q = fold(self.search.GetValue().strip())
        if not q:                             # chat folder chosen (frame_extras.py)
            chats = [c for c in chats if self.in_folder(c)]
        if q:                                 # searching also finds archived chats
            qu = q.lstrip("@")
            chats = [c for c in chats if q in fold(c.title) or (c.username and qu in c.username.lower())]
        active = self.view.chat.id if self.view.chat else None
        colours = (s["list_fg"], s["list_off"])

        def with_archive(rows):
            """Hide archived chats behind a "► Archived (n)" row (not when searching)."""
            normal = [r for r in rows if not r[0].archived]
            archived = [r for r in rows if r[0].archived]
            if q:
                return normal + [(c, u, o, (t + " · " if t else "") + "archief") for c, u, o, t in archived]
            if not archived:
                return normal
            head = (ARCHIVE_ROW, sum(r[1] for r in archived), self.show_archived, len(archived))
            return normal + [head] + (archived if self.show_archived else [])

        friends = []
        both = len(getattr(self.backend, "parts", ())) > 1     # Telegram and Discord: say which is which

        def network(c):
            return ("Discord" if is_discord(c.id) else "Telegram") if both else ""
        for c in (c for c in chats if c.type == "private"):
            is_online = bool(c.online) and c.id != self.me_id and not c.bot
            tag = ", ".join(t for t in (network(c), "bot" if c.bot else "",
                                        _("muted") if c.muted else "") if t)
            friends.append((c, self.unread_of(c), is_online, tag))
        if self.sent:                         # real friends first, below them "Acquaintances (n)"
            real = [r for r in friends if not r[0].archived and self.is_friend(r[0])]
            ids = {r[0].id for r in real}
            rest = [r for r in friends if r[0].id not in ids]
            n_known = sum(1 for r in rest if not r[0].archived)
            friends = real + ([(KNOWN_ROW, 0, False, n_known)] if real and n_known else []) + rest
            online = sum(1 for r in real if r[2])
            shown = len(real)
        else:                                 # not determined yet: everything together, as before
            online = sum(1 for r in friends if r[2] and not r[0].archived)
            shown = sum(1 for r in friends if not r[0].archived)
        self.friends.set_rows(_("Friends ({n}, {online} online)").format(n=shown, online=online) if online
                              else _("Friends ({n})").format(n=shown),
                              with_archive(friends), active, colours)

        groups = []
        for c in (c for c in chats if c.type != "private"):
            tag = ", ".join(t for t in (network(c), _("channel") if c.type == "channel" else "",
                                        _("muted") if c.muted else "") if t)
            groups.append((c, self.unread_of(c), False, tag))
        shown = sum(1 for r in groups if not r[0].archived)
        self.groups.set_rows(_("Groups ({n})").format(n=shown), with_archive(groups), active, colours)

    def delete_label(self, info):
        if info.type == "channel":
            return _("&Leave channel…")
        if info.type in ("group", "supergroup"):
            return _("&Leave and delete group…")
        return _("&Delete chat…")

    def delete_chat(self, info):
        """Delete a chat / leave a group or channel, after confirmation."""
        if not self.backend:
            return
        name = info.title
        if info.id == self.me_id:
            title, text = _("Clear saved messages"), \
                _("All your saved messages will be deleted. This can't be undone.")
        elif info.type == "private":
            title, text = _("Delete chat"), \
                _("Delete the chat with {name}?\n\nAll messages disappear from your list. This can't be undone.").format(name=name)
        elif info.type == "channel":
            title, text = _("Leave channel"), \
                _("Leave the channel “{name}”?\n\nIt disappears from your list.").format(name=name)
        else:
            title, text = _("Leave group"), \
                _("Leave and delete the group “{name}”?\n\nYou won't get messages any more and the group disappears from your list.").format(name=name)
        dlg = wx.RichMessageDialog(self, text, title, wx.YES_NO | wx.NO_DEFAULT | wx.ICON_WARNING)
        dlg.SetYesNoLabels(_("&Delete") if info.type == "private" else _("&Leave"), _("&Cancel"))
        if info.type == "private" and info.id != self.me_id and not info.bot:
            dlg.ShowCheckBox(_("Also delete for {name}").format(name=name), False)
        try:
            if dlg.ShowModal() != wx.ID_YES:
                return
            revoke = dlg.IsCheckBoxChecked()
        finally:
            dlg.Destroy()

        def done(chat_id):
            self.remove_chat(chat_id)
            self.SetStatusText((_("{name} left.") if info.type != "private" else _("{name} deleted.")).format(name=name), 0)
        self.backend.delete_chat(info.id, revoke, done)

    def remove_chat(self, chat_id):
        """Remove a chat from the list and close all its tabs (photo/shared too)."""
        self.chats.pop(chat_id, None)
        current = self.view

        def belongs(v):
            src = v.media_src[0] if v.media_src else v
            return self.chat_id_of(src) == chat_id
        old_index = self.active
        self.views = [v for v in self.views if not belongs(v)] or self.views[:1]
        if current in self.views:
            self.active = self.views.index(current)
        else:                                 # deleted chat was open → the tab before it
            self.active = max(0, min(old_index - 1, len(self.views) - 1))
        if self.active == 0 and self.net_hidden and len(self.views) > 1:
            self.active = 1                   # Telegram tab stays hidden
        self.save_open_chats()                # only now: active points to an existing tab again
        self.switch_to(self.active)
        self.request_sidebar()

    def set_pinned(self, info, pinned):
        if not self.backend:
            return

        def done(_res):
            self.on_pinned(info.id, pinned)
            self.SetStatusText((_("{name} pinned") if pinned else _("{name} unpinned")).format(name=info.title), 0)
        self.backend.set_pinned(info.id, pinned, done)

    def on_pinned(self, chat_id, pinned):
        """Also when it happened on another device: update the list."""
        c = self.chats.get(chat_id)
        if c is None:
            return
        if pinned and not c.pinned:          # newly pinned → at the top of the pinned ones
            c.pin_order = min((getattr(x, "pin_order", 0) for x in self.chats.values() if x.pinned), default=0) - 1
        c.pinned = pinned
        v = self.view_for(chat_id)
        if v and v.chat is not c:
            v.chat.pinned = pinned
        self.request_sidebar()

    def set_archived(self, info, archived):
        """Move a chat to the archive (hidden in the sidebar) or out of it. An open tab stays open."""
        if not self.backend:
            return

        def done(_res):
            self.on_archived(info.id, archived)
            self.SetStatusText((_("{name} archived") if archived else _("{name} unarchived")).format(name=info.title), 0)
        self.backend.set_archived(info.id, archived, done)

    def on_archived(self, chat_id, archived):
        """Also when it happened on another device, or when Telegram unarchives a chat itself."""
        c = self.chats.get(chat_id)
        if c is None or c.archived == archived:
            return
        c.archived = archived
        if archived:
            c.pinned = False                 # Telegram unpins a chat when it goes to the archive
        v = self.view_for(chat_id)
        if v and v.chat is not c:
            v.chat.archived, v.chat.pinned = archived, c.pinned
        self.request_sidebar()

    def toggle_archived(self, show=None):
        """Show or hide archived chats in the sidebar."""
        self.show_archived = (not self.show_archived) if show is None else show
        self.mi_archived.Check(self.show_archived)
        if self.show_archived and not self.cfg["show_users"]:
            self.set_opt("show_users", True)
            self.mi_users.Check(True)
        self.request_sidebar()

    def clear_search(self):
        self.search.SetValue("")
        self.render_sidebar()

    def on_search_key(self, e):
        if e.GetKeyCode() == wx.WXK_ESCAPE:
            self.clear_search()
            self.input.SetFocus()
        else:
            e.Skip()

    def search_open(self):
        """Enter in the search bar: open the first result, or look up @username at Telegram."""
        q = self.search.GetValue().strip()
        if not q:
            return
        rows = [r for r in self.friends.rows + self.groups.rows if r[0] not in SPECIAL_ROWS]
        exact = [r[0] for r in rows if fold(r[0].title).startswith(fold(q))]
        hit = (exact or [r[0] for r in rows] or [None])[0]
        self.clear_search()
        if hit:
            self.open_chat(hit)
        elif self.backend:
            self.backend.find_chat(q, lambda info: self.open_chat(info) if info else
                                   self.SetStatusText(_("Nothing found for “{text}”.").format(text=q), 0))

    def show_common(self, user_id):
        """Menu with the groups this person and I are both in."""
        if not self.backend:
            return
        self.SetStatusText(_("Looking up groups in common…"), 0)

        def done(chats):
            self.SetStatusText("", 0)
            if not chats:
                self.SetStatusText(_("No groups in common."), 0)
                return
            menu = wx.Menu()
            for info in chats:
                mi = menu.Append(wx.ID_ANY, info.title.replace("&", "&&"))
                menu.Bind(wx.EVT_MENU, lambda _, i=info: self.open_chat(self.chats.setdefault(i.id, i)),
                          id=mi.GetId())
            self.PopupMenu(menu)
            menu.Destroy()
        self.backend.common_chats(user_id, done)

    def mark_chat_read(self, info):
        v = self.view_for(info.id)
        if v:
            self.mark_view_read(self.views.index(v))
        elif self.backend:
            self.backend.mark_read(info.id, 0)      # 0 = everything read
        info.unread = 0
        self.request_sidebar()
