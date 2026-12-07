"""Tabs: opening, switching, closing, moving, pinning, marking as read.

Part of MainFrame (see ui.py)."""

import time

import wx

from .config import APP
from .model import Msg, View
from .render import SCHEMES, TYPE_LABEL
from .i18n import _, ngettext, fmt_int


class TabsMixin:
    # ------------------------------------------------------------- tabs
    @property
    def scheme(self):
        return SCHEMES.get(self.cfg["scheme"], SCHEMES["Standaard"])

    @property
    def view(self):
        if not 0 <= self.active < len(self.views):   # safety net: tab gone and active not updated yet
            self.active = max(0, min(self.active, len(self.views) - 1))
        return self.views[self.active]

    def open_chat(self, info, focus=True):
        v = self.view_for(info.id)
        if v is None:
            v = View(info)
            v.draft = info.draft or ""     # draft from Telegram (also from your other devices)
            v.header = []                  # filled in as soon as the data has arrived
            v.unread = info.unread
            v.msgs.append(Msg.info(_("Loading messages…")))
            self.views.append(v)
            self.save_open_chats()
            self.backend.open_chat(info.id, lambda res, v=v: self.chat_loaded(v, res))
        if focus:
            self.switch_to(self.views.index(v))
        else:
            self.tabbar.Refresh()
        return v

    def chat_loaded(self, v, res):
        info, msgs, has_older = res
        if v not in self.views:
            return
        v.chat = info
        v.msgs, v.by_id = [], {}
        for m in msgs + v.early:
            v.add(m)
        v.early = []
        v.loaded, v.has_older = True, has_older
        self.request_sidebar()
        if v is self.view and self.in_foreground():
            v.unread = 0
        if v is self.view:
            self.force_bottom = True
            self.place_new_marker(v)
            self.refresh_all()
            self.schedule_read()
        else:
            self.tabbar.Refresh()
        jump = getattr(v, "pending_jump", None)      # search result from "all chats" (frame_more.py)
        if jump:
            v.pending_jump = None
            wx.CallAfter(self.jump_to_message, v, jump)

    def switch_to(self, i):
        if not (0 <= i < len(self.views)):
            return
        if i == 0 and self.net_hidden:               # chosen explicitly: show it again
            self.net_hidden = False
        owner = self.input_owner                     # draft: keep half-typed text per tab
        if owner is not self.views[i] and owner in self.views and self.editing is None:
            owner.draft = self.input.GetValue()
            self.sync_draft(owner)
        if self.active != i:
            self.cancel_context()
            old = self.views[self.active] if 0 <= self.active < len(self.views) else None
            if old is not None and old.shared_chat and self.inner.a is self.right:
                old.saved_top = self.output.top      # coming back: same place in the grid
        self.active = i
        self.tabbar.ensure_visible(i)
        v = self.view
        if v is not owner:
            self.input.ChangeValue(v.draft)          # ChangeValue: don't send "… is typing" to the other person
            self.input.SetInsertionPointEnd()
            if hasattr(self.input, "update_hint"):
                self.input.update_hint()
            wx.CallAfter(self.input.fit_height)
            self.input_owner = v
        if v.unread and v.chat:                      # "new messages" line at the first unread one
            v.new_count, v.new_from = v.unread, None
        elif v is not owner:
            v.new_from = None                        # nothing new since you were here: line gone
        v.unread, v.activity = 0, 0
        if v.map_tab:                                # friends map
            if self.inner.a is self.media:
                self.media.stop()
            self.inner.Initialize(self.mappanel)
            self.update_title()
            self.input.SetHint(_("Esc or Ctrl+W closes this tab"))
            self.render_sidebar()
            self.tabbar.Refresh()
            self.map_refresh(fit=not self.map_had_points)
            self.mappanel.SetFocus()
            return
        if v.media_src:                              # media tab
            self.inner.Initialize(self.media)
            self.update_title()
            self.input.SetHint(_("Esc or Ctrl+W closes this tab"))
            self.render_sidebar()
            self.tabbar.Refresh()
            self.show_media_view(v)
            self.media.focus()
            return
        if v.shared_chat:
            v.header = []
        if self.inner.a is self.media:               # back to a chat: stop the video
            self.media.stop()
            self.inner.Initialize(self.right)
        elif self.inner.a is self.mappanel:
            self.inner.Initialize(self.right)
        if v.chat:
            v.chat.unread = 0
            if v.chat.id in self.chats:
                self.chats[v.chat.id].unread = 0
        self.update_title()
        if v.shared_chat:
            self.input.SetHint(_("Esc or Ctrl+W closes this tab"))
        elif v.chat is None:
            self.input.SetHint(_("/help for commands"))
        elif not v.can_send:
            self.input.SetHint(_("Read only"))
        else:
            self.input.SetHint(_("Message to {name}").format(name=v.title))
        self.force_bottom = True
        self.place_new_marker(v)                     # jumps to "new messages" if there is one
        self.refresh_all()
        self.input.SetFocus()
        self.schedule_read()
        self.show_typing()

    def place_new_marker(self, v):
        """Put the "new messages" line above the first unread message and start reading
        there (as in Telegram), as soon as the messages are loaded."""
        if not v.new_count or not v.loaded:
            return
        others = [m for m in v.msgs if m.id > 0 and m.kind not in ("info", "error") and not m.out]
        n, v.new_count = v.new_count, 0
        if not others:
            return
        first = others[-n] if n <= len(others) else others[0]
        v.new_from = first.id
        idx = v.msgs.index(first)
        v.render_limit = max(v.render_limit, len(v.msgs) - idx + 20)
        if v is self.view:
            self.force_bottom = False
            v.stick_bottom = False
            self.scroll_anchor = "new"

    def update_title(self):
        v = self.view
        extra = ngettext(", {n} member", ", {n} members", len(v.members)).format(n=fmt_int(len(v.members))) \
            if v.type in ("group", "supergroup") and v.members else ""
        if v.type in ("media", "shared", "map"):
            self.SetTitle(f"{v.title} — {APP}")
        else:
            self.SetTitle(f"{v.title} ({_(TYPE_LABEL[v.type])}{extra}) — {APP}")

    def close_view(self, i, force=False):
        if i == 0:                                   # Telegram tab: hide until something new arrives
            if len(self.views) == 1:
                self.SetStatusText(_("The Telegram tab is the only tab"), 0)
                return
            self.net_hidden = True
            self.views[0].activity = self.views[0].unread = 0
            if self.active == 0:
                self.switch_to(1)
            else:
                self.tabbar.Refresh()
            return
        if self.views[i].pinned_tab and not force:
            self.SetStatusText(_("This tab is pinned. Right-click the tab › Unpin tab to be able to close it."), 0)
            return
        v = self.views.pop(i)
        if self.backend and v.chat and not self.view_for(v.chat.id) and not self.thread_views(v.chat.id):
            self.backend.close_chat(v.chat.id)
        self.save_open_chats()
        back = v.media_src[0] if v.media_src else (self.view_for(v.shared_chat.id) if v.shared_chat else None)
        if back is not None and self.active == i and back in self.views:
            self.active = self.views.index(back)     # back to the chat of the photo/video/shared tab
        elif self.active == i:                       # the next tab (moved up to position i);
            self.active = min(i, len(self.views) - 1)  # if it was the last one, the previous one
        elif self.active > i:
            self.active -= 1                         # tab to the left of it closed: the current tab stays active
        if self.active == 0 and self.net_hidden and len(self.views) > 1:
            self.active = 1                          # Telegram tab stays hidden
        self.switch_to(self.active)

    def close_tabs(self, keep=None, right_of=None):
        """Close several tabs at once. Pinned tabs and the Telegram tab stay.
        keep: this tab stays open too; right_of: only tabs to the right of that position."""
        current = self.view
        gone = [v for j, v in enumerate(self.views)
                if j > 0 and not v.pinned_tab and v is not keep and (right_of is None or j > right_of)]
        if not gone:
            self.SetStatusText(_("No tabs to close (pinned tabs stay open)"), 0)
            return
        for v in gone:
            self.views.remove(v)
            if self.backend and v.chat and not self.view_for(v.chat.id) and not self.thread_views(v.chat.id):
                self.backend.close_chat(v.chat.id)
        self.save_open_chats()
        if current in self.views:
            target = self.views.index(current)
        elif keep in self.views:
            target = self.views.index(keep)
        else:                                        # active tab is gone: the last one that remains
            target = len(self.views) - 1
        if len(self.views) == 1:
            self.net_hidden = False                  # only the Telegram tab is left: show it then
        if target == 0 and self.net_hidden:
            target = 1
        self.active = min(self.active, len(self.views) - 1)
        self.switch_to(target)
        self.SetStatusText(ngettext("{n} tab closed", "{n} tabs closed", len(gone)).format(n=len(gone)), 0)

    def visible_tabs(self):
        """Indexes of the tabs in the tab bar (without a hidden Telegram tab)."""
        return [i for i in range(len(self.views)) if not (i == 0 and self.net_hidden)]

    def step_tab(self, step):
        shown = self.visible_tabs()
        pos = shown.index(self.active) if self.active in shown else 0
        self.switch_to(shown[(pos + step) % len(shown)])

    def move_tab(self, i, j):
        """Move tab i to position j; the active tab stays active."""
        if not (0 < i < len(self.views) and 0 < j < len(self.views)) or i == j:
            return
        current = self.view
        v = self.views.pop(i)
        self.views.insert(j, v)
        self.active = self.views.index(current)
        self.tabbar.ensure_visible(j)

    def shift_tab(self, step):
        """Move the active tab one place left/right (Ctrl+Shift+PgUp/PgDn), within its group."""
        i, j = self.active, self.active + step
        if i == 0 or not (0 < j < len(self.views)) or self.views[j].pinned_tab != self.views[i].pinned_tab:
            return
        self.move_tab(i, j)
        self.save_open_chats()

    def next_unread(self):
        n = len(self.views)
        for k in range(1, n + 1):
            j = (self.active + k) % n
            if j == 0 and self.net_hidden:
                continue
            if self.views[j].unread or self.views[j].activity >= 2:
                self.switch_to(j)
                return

    def mark_view_read(self, i):
        v = self.views[i]
        v.unread = v.activity = 0
        if v.chat:
            v.chat.unread = 0
        if v.chat and self.backend and v.newest_id() and not v.thread:
            self.backend.mark_read(v.chat.id, v.newest_id())
        self.tabbar.Refresh()
        self.request_sidebar()

    def save_open_chats(self):
        """Also keeps the tabs of a network that is still connecting: they come back when it's ready."""
        parts = getattr(self.backend, "parts", None) or {}
        waiting = set(parts) - self.ready_nets
        opened = [v.chat.id for v in self.views[1:] if v.chat and not v.thread]
        pinned = [v.chat.id for v in self.views[1:] if v.chat and v.pinned_tab and not v.thread]
        if waiting:
            from .networks import network_of
            opened += [c for c in self.cfg["open_chats"] if network_of(c) in waiting and c not in opened]
            pinned += [c for c in self.cfg["pinned_tabs"] if network_of(c) in waiting and c not in pinned]
        self.cfg["open_chats"], self.cfg["pinned_tabs"] = opened, pinned
        if not 0 <= self.active < len(self.views):  # tabs are being rearranged: don't remember anything
            return
        if self.active == 0:                         # remember the active tab (0 = Telegram tab)
            self.cfg["active_chat"] = 0
        elif self.chat_id_of(self.view) in self.cfg["open_chats"]:
            self.cfg["active_chat"] = self.chat_id_of(self.view)  # thread/photo/shared: the chat behind it

    def toggle_pin(self, i):
        """Pin a tab (to the front, after the other pinned ones) or unpin it (right behind them)."""
        if not (0 < i < len(self.views)):
            return
        current = self.view
        v = self.views.pop(i)
        v.pinned_tab = not v.pinned_tab
        n_pinned = sum(1 for t in self.views[1:] if t.pinned_tab)
        self.views.insert(1 + n_pinned, v)
        self.active = self.views.index(current)
        self.save_open_chats()
        self.tabbar.ensure_visible(self.views.index(v))
        self.SetStatusText((_("Tab pinned: {name}") if v.pinned_tab else _("Tab unpinned: {name}")).format(name=v.title), 0)

    def schedule_read(self):
        v = self.view
        if not (v.chat and v.loaded and self.backend and self.in_foreground()) or v.thread:
            return
        if self.read_timer:
            self.read_timer.Stop()

        def go():
            if v is self.view and v.newest_id():
                self.backend.mark_read(v.chat.id, v.newest_id())
                # what came in while MultiZilla was in the background has now been seen too
                v.unread = v.activity = 0
                v.chat.unread = 0
                if v.chat.id in self.chats:
                    self.chats[v.chat.id].unread = 0
                self.drop_notes(v.chat.id)
                self.tabbar.Refresh()
                self.request_sidebar()
                self.update_tray()
        self.read_timer = wx.CallLater(700, go)

    def on_activate(self, e):
        e.Skip()
        self.last_active = time.monotonic()      # see NotifyMixin.recently_active
        if e.GetActive():
            self.schedule_read()
