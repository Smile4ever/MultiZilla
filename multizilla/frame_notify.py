"""Notifications, the system tray and bringing the window to the front.

Part of MainFrame (see ui.py)."""

import time

import wx
import wx.adv

from .tray import TrayIcon
from .widgets import EVT_NOTE_CLICK, EVT_NOTE_DISMISSED
from .i18n import _, ngettext


class NotifyMixin:
    NOTE_WINDOW_MS = 10000               # notifications from the same chat within 10 s are bundled
    RECENT_S = 10                        # app used less than 10 s ago: you're still at the computer
    HOLD_MS = 3000                       # then wait until it's 3 s quiet and show only the last one
    HOLD_MAX_MS = 15000                  # ... but never hold a notification back longer than 15 s

    def recently_active(self):
        return self.in_foreground() or time.monotonic() - self.last_active < self.RECENT_S

    def notify(self, chat, msg):
        """First message: a notification right away. If more arrive from the same chat within 10 s,
        one summary follows afterwards ("3 new messages") instead of a flood.
        If you were just using MultiZilla, the notifications are held back until it's quiet
        for a moment, and then only one comes (the last message)."""
        if not self.cfg["notify"]:
            return
        self.RequestUserAttention()
        if self.note_hold is not None or self.recently_active():
            self._hold_note(chat, msg)
            return
        batch = self.note_batch.get(chat.id)
        if batch is not None:
            batch["count"] += 1
            batch["last"] = msg
            return
        title = chat.title if chat.type == "private" else _("{name} in {chat}").format(name=msg.nick, chat=chat.title)
        self._show_note(chat, title, msg.snippet(160) or _("(message)"))
        self.note_batch[chat.id] = {"count": 0, "last": None,
                                    "timer": wx.CallLater(self.NOTE_WINDOW_MS, self._flush_notes, chat)}

    def _flush_notes(self, chat):
        if not self:
            return
        batch = self.note_batch.pop(chat.id, None)
        if not batch or not batch["count"]:
            return
        n, last = batch["count"], batch["last"]
        if n == 1:
            title = chat.title if chat.type == "private" else _("{name} in {chat}").format(name=last.nick, chat=chat.title)
            body = last.snippet(160) or _("(message)")
        else:
            title = ngettext("{n} new message in {chat}", "{n} new messages in {chat}", n).format(n=n, chat=chat.title)
            body = (f"{last.nick}: " if chat.type != "private" else "") + (last.snippet(140) or _("(message)"))
        self._show_note(chat, title, body)
        self.note_batch[chat.id] = {"count": 0, "last": None,        # still busy: keep bundling
                                    "timer": wx.CallLater(self.NOTE_WINDOW_MS, self._flush_notes, chat)}

    def _hold_note(self, chat, msg):
        now = time.monotonic()
        h = self.note_hold
        if h is None:
            h = self.note_hold = {"msgs": [], "start": now, "timer": None}
        h["msgs"].append((chat, msg))
        if h["timer"]:
            h["timer"].Stop()
        wait = min(self.HOLD_MS, self.HOLD_MAX_MS - (now - h["start"]) * 1000)
        h["timer"] = wx.CallLater(max(1, int(wait)), self._flush_hold)

    def _flush_hold(self):
        if not self:
            return
        h, self.note_hold = self.note_hold, None
        if not h or not h["msgs"]:
            return
        msgs = h["msgs"]
        chat, last = msgs[-1]
        n, ids = len(msgs), {c.id for c, _m in msgs}
        if n == 1:
            title = chat.title if chat.type == "private" else _("{name} in {chat}").format(name=last.nick, chat=chat.title)
            body = last.snippet(160) or _("(message)")
        elif len(ids) == 1:
            title = ngettext("{n} new message in {chat}", "{n} new messages in {chat}", n).format(n=n, chat=chat.title)
            body = (f"{last.nick}: " if chat.type != "private" else "") + (last.snippet(140) or _("(message)"))
        else:
            title = ngettext("{n} new message in {k} chats", "{n} new messages in {k} chats", n).format(n=n, k=len(ids))
            who = last.nick if chat.type == "private" else _("{name} in {chat}").format(name=last.nick, chat=chat.title)
            body = f"{who}: " + (last.snippet(120) or _("(message)"))
        self._show_note(chat, title, body)
        for c, _m in msgs:                    # more from these chats soon after: bundle as usual
            if c.id not in self.note_batch:
                self.note_batch[c.id] = {"count": 0, "last": None,
                                         "timer": wx.CallLater(self.NOTE_WINDOW_MS, self._flush_notes, c)}

    def _show_note(self, chat, title, body):
        try:
            note = wx.adv.NotificationMessage(title, body, self)
            try:                              # profile photo of the friend or group in the notification
                note.SetIcon(self.avatars.icon(self.chats.get(chat.id, chat), self.FromDIP(64)))
            except Exception:
                pass
            cid = chat.id
            note.Bind(EVT_NOTE_CLICK, lambda e: self.on_notify_click(cid, note))
            note.Bind(EVT_NOTE_DISMISSED, lambda e: self._drop_note(note))
            # keep it: otherwise Python cleans the notification up at once and a click never arrives
            self.notes = (self.notes + [note])[-10:]
            self.note_chats[note] = cid
            note.Show(timeout=8)
        except Exception:
            pass

    def in_foreground(self):
        """Is MultiZilla in front? Asks Windows: wx's IsActive() looks at the focus,
        which is sometimes nowhere (after the tray or a notification) or in a dialog of our own
        (search, preferences). Then too you can see the chat, so a new message is not unread."""
        if not self or not self.IsShown() or self.IsIconized():
            return False
        try:
            import ctypes
            user32 = ctypes.windll.user32
            user32.GetForegroundWindow.restype = ctypes.c_void_p
            user32.GetAncestor.argtypes = [ctypes.c_void_p, ctypes.c_uint]
            user32.GetAncestor.restype = ctypes.c_void_p
            fg = user32.GetForegroundWindow()
            if not fg:
                return False
            root = user32.GetAncestor(fg, 3)          # GA_ROOTOWNER: dialog → its main window
            return self.GetHandle() in (fg, root)
        except Exception:
            return self.IsActive()

    def bring_to_front(self):
        """Show the window (also from the tray or minimised) and bring it to the front."""
        if not self:
            return
        self.Show()
        if self.IsIconized():
            self.Iconize(False)
        self.Raise()
        try:
            import ctypes
            ctypes.windll.user32.SetForegroundWindow(ctypes.c_void_p(self.GetHandle()))
        except Exception:
            pass

    # ------------------------------------------------------- system tray
    def set_tray(self, on):
        if on and not self.tray:
            self.tray = TrayIcon(self)
            self.update_tray()
        elif not on and self.tray:
            self.tray.RemoveIcon()
            self.tray.Destroy()
            self.tray = None
            if not self.IsShown():               # otherwise MultiZilla can't be reached
                self.bring_to_front()

    def update_tray(self):
        """Unread messages (without muted and archived chats) as a badge on the icon."""
        if not self.tray:
            return
        counts = [self.unread_of(c) for c in self.chats.values() if not c.muted and not c.archived]
        counts = [n for n in counts if n]
        self.tray.update(sum(counts), len(counts))

    def set_pref(self, key, val):
        """Setting from the tray menu."""
        self.cfg[key] = val
        if not (self.backend and self.backend.is_demo):
            try:
                self.cfg.save()
            except OSError:
                pass

    def on_iconize(self, e):
        e.Skip()
        if e.IsIconized() and self.tray and self.cfg["minimize_to_tray"]:
            wx.CallAfter(self.Hide)               # no taskbar button, only the icon

    def quit(self):
        self.quitting = True
        self.Close()

    def _drop_note(self, note):
        if note in self.notes:
            self.notes.remove(note)
        self.note_chats.pop(note, None)

    def drop_notes(self, chat_id):
        """The chat has been read (here or on another device): no summary notification
        afterwards any more, and close the notifications of that chat that are still showing."""
        batch = self.note_batch.pop(chat_id, None)
        if batch and batch.get("timer"):
            batch["timer"].Stop()
        h = self.note_hold
        if h:                                 # held back but read in the meantime: never shown
            h["msgs"] = [(c, m) for c, m in h["msgs"] if c.id != chat_id]
        for note in [n for n, cid in self.note_chats.items() if cid == chat_id]:
            try:
                note.Close()
            except Exception:
                pass
            self._drop_note(note)

    def on_notify_click(self, chat_id, note=None):
        """Click on a notification: MultiZilla to the front and to the right chat."""
        if note is not None:
            self._drop_note(note)
        if not self:
            return
        self.bring_to_front()
        v = self.view_for(chat_id)
        info = self.chats.get(chat_id) or (v.chat if v else None)
        if info:
            self.open_chat(info)
            self.input.SetFocus()
