"""Threads (forum topics and comments under channel posts), emoji/stickers/GIFs,
recording voice messages, chat folders, stories and multiple accounts.

Part of MainFrame (see ui.py)."""
import copy
import os
import time

import wx

from .config import APP, APPDIR, CACHEDIR, SESSION
from .model import Msg, View, plain_to_html
from .render import time_stamp
from .i18n import _


def session_path(name):
    """Session file per account; the first account keeps the old name."""
    return SESSION if not name else os.path.join(APPDIR, f"telegram-{name}")


class ExtrasMixin:
    # ------------------------------------------------------------- links
    def on_link_extras(self, kind, rest):
        if kind == "topics":
            self.show_topics(int(rest))
        elif kind == "comments":
            v, m = self.find_msg(rest)
            if m:
                self.open_comments(v, m)
        elif kind == "story":
            peer, sid = rest.rsplit(":", 1)
            self.open_story(int(peer), int(sid))
        else:
            return False
        return True

    # ------------------------------------------------------------- threads
    def thread_views(self, chat_id):
        return [v for v in self.views if v.thread and v.chat and v.chat.id == chat_id]

    def open_thread(self, info, top_id, title, can_send=None):
        v = next((t for t in self.thread_views(info.id) if t.thread[0] == top_id), None)
        if v is None:
            chat = copy.copy(info)                   # own copy: whether you can write may differ from the group
            if can_send is not None:
                chat.can_send = can_send
            v = View(chat)
            v.thread = (top_id, title)
            v.header = [[(_("Thread"), title)]]
            v.msgs.append(Msg.info(_("Loading messages…")))
            self.views.append(v)

            def loaded(res, v=v):
                info2, msgs, more = res
                if can_send is not None:
                    info2 = copy.copy(info2)
                    info2.can_send = can_send
                self.chat_loaded(v, (info2, msgs, more))
            self.backend.open_thread(info.id, top_id, loaded)
        self.switch_to(self.views.index(v))
        return v

    def route_thread(self, chat_id, msg, edited=False):
        """Also put a new or changed message into open thread tabs."""
        for v in self.thread_views(chat_id):
            if msg.thread_id != v.thread[0] and msg.id != v.thread[0]:
                continue
            if not v.loaded:
                v.early.append(msg)
                continue
            if edited and msg.id not in v.by_id:
                continue
            if edited:
                v.merge(msg)
                if v is self.view:
                    self.request_render()
                continue
            new = v.add(msg)
            if v is self.view:
                self.request_render()
            elif new and not msg.out:
                v.activity = max(v.activity, 2)
                self.tabbar.Refresh()

    def show_topics(self, chat_id):
        info = self.chats.get(chat_id)
        if not (info and self.backend):
            return

        def done(topics):
            if not topics:
                self.SetStatusText(_("No topics found."), 0)
                return
            menu = wx.Menu()
            for tid, title, unread in topics:
                mi = menu.Append(wx.ID_ANY, title.replace("&", "&&") + (f"  ({unread})" if unread else ""))
                menu.Bind(wx.EVT_MENU, lambda _, t=tid, n=title: self.open_thread(info, t, n), id=mi.GetId())
            self.PopupMenu(menu)
            menu.Destroy()
        self.backend.topics(chat_id, done)

    def open_comments(self, v, m):
        self.SetStatusText(_("Loading comments…"), 0)

        def done(res):
            info, top = res
            self.SetStatusText("", 0)
            self.open_thread(info, top, _("comments: {text}").format(text=m.snippet(30)), can_send=True)
        self.backend.discussion(v.chat.id, m.id, done)

    # ---------------------------------------------- emoji, stickers, GIFs
    def pick_sticker(self, start="emoji"):
        v = self.view
        from .dialogs_more import StickerPicker
        with StickerPicker(self, start) as dlg:
            self.scale_dialog(dlg)
            if dlg.ShowModal() != wx.ID_OK or not dlg.choice:
                self.input.SetFocus()
                return
            key = dlg.choice
        if not (v.chat and v.can_send):
            self.add_info(v.id, _("You can't send anything here."), "error")
            return
        reply = self.reply_to
        self.cancel_context()

        def ok(msg):
            v.add(msg)
            if v is self.view:
                self.force_bottom = True
                self.request_render()
        self.backend.send_document(v.chat.id, key, reply.id if reply else v.thread_top, ok)

    # ------------------------------------------------------- voice message
    def toggle_record(self):
        """First click: record. Second click: send. Esc: cancel."""
        if getattr(self, "recorder", None):
            self.stop_record(send=True)
            return
        v = self.view
        if not (v.chat and v.can_send and self.backend):
            self.add_info(v.id, _("Open a chat you can write in first."), "error")
            return
        try:
            import sounddevice as sd
        except Exception as e:                       # noqa: BLE001 - PortAudio is missing
            self.on_error(_("Recording failed: {error}").format(error=e))
            return
        self.rec_frames, self.rec_view, self.rec_start = [], v, time.time()

        def callback(indata, frames, t, status):
            self.rec_frames.append(indata.copy())
        try:
            self.recorder = sd.InputStream(samplerate=48000, channels=1, dtype="float32", callback=callback)
            self.recorder.start()
        except Exception as e:                       # noqa: BLE001 - no microphone, no access
            self.recorder = None
            self.on_error(_("No microphone available: {error}").format(error=e))
            return
        self.rec_btn.SetLabel(_("■ Send"))
        self.rec_timer = wx.Timer(self)
        self.Bind(wx.EVT_TIMER, self.on_rec_tick, self.rec_timer)
        self.rec_timer.Start(250)
        self.on_rec_tick(None)

    def on_rec_tick(self, _evt):
        if getattr(self, "recorder", None):
            secs = int(time.time() - self.rec_start)
            self.strip.set(_("● Recording… {time} — click ■ Send, Esc cancels").format(time=f"{secs // 60}:{secs % 60:02d}"))

    def stop_record(self, send):
        import numpy as np
        import soundfile
        rec, self.recorder = self.recorder, None
        self.rec_timer.Stop()
        self.rec_btn.SetLabel(_("● Voice"))
        try:
            rec.stop()
            rec.close()
        except Exception:
            pass
        self.cancel_context()
        v = self.rec_view
        if not send or not self.rec_frames:
            self.SetStatusText(_("Recording cancelled"), 0)
            return
        data = np.concatenate(self.rec_frames)[:, 0]
        dur = len(data) / 48000
        if dur < 0.7:
            self.SetStatusText(_("Recording too short"), 0)
            return
        path = os.path.join(CACHEDIR, f"spraak_{time.strftime('%Y%m%d_%H%M%S')}.ogg")
        soundfile.write(path, data, 48000, format="OGG", subtype="OPUS")
        chunks = np.array_split(np.abs(data), 100)
        peak = max(float(c.max()) for c in chunks) or 1.0
        wave = [min(31, int(float(c.max()) / peak * 31)) for c in chunks]
        self.SetStatusText(_("Sending voice message ({seconds} s)…").format(seconds=f"{dur:.0f}"), 0)

        def ok(msg):
            self.SetStatusText("", 0)
            if msg.media and not msg.media.path:
                msg.media.path = path
            v.add(msg)
            if v is self.view:
                self.force_bottom = True
                self.request_render()
        self.backend.send_voice(v.chat.id, path, dur, wave, v.thread_top, ok, self.on_error)

    # ----------------------------------------------------------- chat folders
    def load_folders(self):
        if self.backend and hasattr(self.backend, "dialog_filters"):
            self.backend.dialog_filters(self.got_folders)

    def on_folders_changed(self):
        self.load_folders()

    def got_folders(self, folders):
        self.folders = folders
        names = [_("All chats")] + [f["title"] for f in folders]
        cur = self.folder_choice.GetStringSelection()
        self.folder_choice.Set(names)
        self.folder_choice.SetSelection(names.index(cur) if cur in names else 0)
        self.folder_choice.Show(bool(folders))
        self.side_box.Layout()
        self.request_sidebar()

    def in_folder(self, c):
        """Does this chat belong to the chosen chat folder (rules as in Telegram)?"""
        i = self.folder_choice.GetSelection() if self.folder_choice.IsShown() else 0
        if i <= 0 or i > len(self.folders):
            return True
        f = self.folders[i - 1]
        if c.id in f["exclude"]:
            return False
        if c.id in f["include"]:
            return True
        fl = f["flags"]
        if fl["exclude_muted"] and c.muted or fl["exclude_read"] and not c.unread or fl["exclude_archived"] and c.archived:
            return False
        if c.type == "private":
            if c.bot:
                return fl["bots"]
            return fl["contacts"] if c.contact else fl["non_contacts"]
        if c.type == "channel":
            return fl["broadcasts"]
        return fl["groups"]

    # -------------------------------------------------------------- stories
    def show_stories(self):
        if not self.backend:
            return

        def done(peers):
            if not peers:
                self.add_info(None, _("No stories from your contacts or channels."), show=True)
                return
            self.add_info(None, _("Stories (click to view; new ones are bold):"), show=True)
            for name, pid, items, read in peers:
                links = []
                for sid, date, kind, caption in items:
                    kind = {"photo": _("photo"), "video": _("video")}.get(kind, kind)
                    label = f"{kind} {time_stamp(date)}" if date else kind
                    if caption:
                        label += f" – {caption[:40]}"
                    a = f'<a href="story:{pid}:{sid}">{plain_to_html(label)}</a>'
                    links.append(f"<b>{a}</b>" if sid > read else a)
                self.add_info(None, "", html_text=f"<b>{plain_to_html(name)}</b>: " + " · ".join(links))
        self.backend.stories(done)

    def open_story(self, peer_id, story_id):
        self.SetStatusText(_("Downloading story…"), 0)

        def done(path):
            self.SetStatusText("", 0)
            if path:
                self.open_file(path)
        self.backend.story_file(peer_id, story_id, done)

    # -------------------------------------------------------------- accounts
    def accounts(self):
        return list(self.cfg.get("accounts") or [""])

    def account_center(self, net=None):
        """MultiZilla › Accounts…: Preferences, on the accounts (net: "tg" or "dc" for that network)."""
        self.on_prefs(None, net or "accounts")

    @staticmethod
    def _who(ident):
        return " · ".join(x for x in (ident.get("name"), ident.get("phone")) if x) if ident else ""

    def account_label(self, name):
        """How a Telegram account is shown: who it is (name · phone: live for the account that
        is connected, else remembered at its last login), with the short name you gave it."""
        who = None
        if name == (self.cfg.get("account") or "") and self.backend is not None:
            part = self.backend.part("tg") if hasattr(self.backend, "part") else self.backend
            who = self._who(getattr(part, "identity", lambda: None)())
        who = who or (self.cfg.get("account_labels") or {}).get(name)
        if who:
            return f"{who}  ({name})" if name else who
        return name or _("Not logged in yet")

    def remember_account(self, ident):
        """After logging in to Telegram: remember who this account is, for the account list."""
        who = self._who(ident)
        labels = self.cfg.setdefault("account_labels", {})
        if who and labels.get(self.cfg.get("account") or "") != who:
            labels[self.cfg.get("account") or ""] = who
            self.cfg.save()

    def build_account_menu(self, menu):
        if menu is None:                 # accounts are switched in the account center now
            return
        for item in list(menu.GetMenuItems()):
            menu.Delete(item)
        current = self.cfg.get("account") or ""
        for name in self.accounts():
            mi = menu.AppendRadioItem(wx.ID_ANY, self.account_label(name))
            mi.Check(name == current)
            menu.Bind(wx.EVT_MENU, lambda _, n=name: self.switch_account(n), id=mi.GetId())
        menu.AppendSeparator()
        mi = menu.Append(wx.ID_ANY, _("&Add account…"))
        menu.Bind(wx.EVT_MENU, lambda _: self.add_account(), id=mi.GetId())
        if current:
            mi = menu.Append(wx.ID_ANY, _("&Remove this account from the list…"))
            menu.Bind(wx.EVT_MENU, lambda _: self.remove_account(current), id=mi.GetId())

    def add_account(self):
        """Add a Telegram account: one window for phone number, code and password (tg_login);
        the account that is connected now stays connected meanwhile."""
        from .tg_login import add_telegram_account
        add_telegram_account(self)
        self.build_account_menu(self.account_menu)

    def remove_account(self, name):
        if wx.MessageBox(_("Remove account “{name}” from the list? Log out first (MultiZilla › Accounts… › Log out…) "
                           "if you also want to end the session at Telegram.").format(name=name), APP, wx.YES_NO | wx.ICON_QUESTION, self) != wx.YES:
            return
        self.cfg["accounts"] = [a for a in self.accounts() if a != name]
        (self.cfg.get("account_labels") or {}).pop(name, None)
        self.switch_account("")
        for ext in (".session", ".session-journal"):
            try:
                os.remove(session_path(name) + ext)
            except OSError:
                pass
        self.build_account_menu(self.account_menu)

    def switch_account(self, name):
        if self.backend and self.backend.is_demo:
            self.add_info(None, _("In demo mode there is only one account."), "error")
            return
        if (self.cfg.get("account") or "") == name and self.backend:
            return
        self.save_open_chats()
        tabs = self.cfg.setdefault("account_tabs", {})
        tabs[self.cfg.get("account") or ""] = [self.cfg["open_chats"], self.cfg["pinned_tabs"],
                                             self.cfg.get("active_chat")]
        if self.backend:
            self.backend.shutdown()
            self.backend = None
        self.cfg["account"] = name
        saved = tabs.get(name) or [[], []]
        self.cfg["open_chats"], self.cfg["pinned_tabs"] = saved[0], saved[1]
        self.cfg["active_chat"] = saved[2] if len(saved) > 2 else None
        self.cfg.save()
        del self.views[1:]
        self.chats = {}
        self.sent = {}
        self.folders = []
        self.folder_choice.Hide()
        self.switch_to(0)
        self.request_sidebar()
        self.add_info(None, _("Switching to {name}…").format(name=self.account_label(name)))
        self.build_account_menu(self.account_menu)
        self.connect()
