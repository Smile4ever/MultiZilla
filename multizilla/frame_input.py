"""Input line: keys, completion, sending, replying, editing and attachments.

Part of MainFrame (see ui.py)."""
import os
import time

import wx

from .config import APP, CACHEDIR
from .model import Msg, plain_to_html
from .spelling import default_languages
from .i18n import _, ngettext


class InputMixin:
    # ------------------------------------------------------------ input
    def on_char_hook(self, e):
        k = e.GetKeyCode()
        if k == wx.WXK_ESCAPE and getattr(self, "recorder", None):
            self.stop_record(send=False)                 # cancel recording
            return
        if k == wx.WXK_ESCAPE and (self.reply_to or self.editing):
            self.cancel_context()
            return
        if k == wx.WXK_ESCAPE and (self.view.media_src or self.view.shared_chat or self.view.map_tab):
            self.close_viewer()
            return
        if (self.view.media_src and k in (wx.WXK_LEFT, wx.WXK_RIGHT, wx.WXK_NUMPAD_LEFT, wx.WXK_NUMPAD_RIGHT)
                and not e.HasAnyModifiers()
                and not (self.FindFocus() is self.input and self.input.GetValue())):
            self.viewer_step(-1 if k in (wx.WXK_LEFT, wx.WXK_NUMPAD_LEFT) else 1)   # ← → in the viewer
            self.media.focus()
            return
        if k == ord("J") and e.GetModifiers() == wx.MOD_CONTROL:
            self.pick_chat()                         # Ctrl+J keeps working (J of /join), next to Ctrl+O
            return
        mods = e.GetModifiers()
        if k == wx.WXK_TAB and mods in (wx.MOD_CONTROL, wx.MOD_CONTROL | wx.MOD_SHIFT):
            self.step_tab(-1 if mods & wx.MOD_SHIFT else 1)   # Ctrl+Tab / Ctrl+Shift+Tab
            return
        if k in (wx.WXK_LEFT, wx.WXK_RIGHT, wx.WXK_NUMPAD_LEFT, wx.WXK_NUMPAD_RIGHT) and mods == wx.MOD_ALT:
            self.step_tab(-1 if k in (wx.WXK_LEFT, wx.WXK_NUMPAD_LEFT) else 1)   # Alt+← / Alt+→
            return
        if e.AltDown() and not e.ControlDown() and ord("1") <= k <= ord("9"):
            shown = self.visible_tabs()              # Alt+1 = first visible tab
            if k - ord("1") < len(shown):
                self.switch_to(shown[k - ord("1")])
            return
        e.Skip()

    def spell_languages(self):
        """Languages for spell checking: set in Preferences, otherwise those of Windows."""
        want = self.cfg["spell_langs"] or default_languages()
        return [t for t in want if self.speller.is_supported(t)]

    def on_key(self, e):
        k = e.GetKeyCode()
        multi = "\n" in self.input.GetValue()
        if k in (wx.WXK_RETURN, wx.WXK_NUMPAD_ENTER):
            if e.ShiftDown():
                e.Skip()                          # Shift+Enter: new line
            elif not e.AltDown():
                self.on_enter(None)
        elif k == wx.WXK_TAB:
            self.complete_nick()
        elif k == wx.WXK_UP and multi and self.input.caret_line()[0] > 0:
            e.Skip()                              # move within a message of several lines
        elif k == wx.WXK_DOWN and multi and self.input.caret_line()[0] < self.input.caret_line()[1] - 1:
            e.Skip()
        elif k == wx.WXK_UP and not e.HasAnyModifiers() and self.history:
            self.hist_pos = max(0, self.hist_pos - 1)
            self.input.SetValue(self.history[self.hist_pos])
            self.input.SetInsertionPointEnd()
        elif k == wx.WXK_DOWN and not e.HasAnyModifiers() and self.history:
            self.hist_pos = min(len(self.history), self.hist_pos + 1)
            self.input.SetValue(self.history[self.hist_pos] if self.hist_pos < len(self.history) else "")
            self.input.SetInsertionPointEnd()
        elif k in (wx.WXK_PAGEUP, wx.WXK_PAGEDOWN) and not e.ControlDown():
            self.output.ScrollPages(-1 if k == wx.WXK_PAGEUP else 1)
            self.scroll_check_later()
            self.update_stick_later()
        elif k == ord("V") and e.ControlDown() and self.paste_files():
            return
        else:
            e.Skip()

    def on_input_text(self, e):
        e.Skip()
        v = self.view
        txt = self.input.GetValue()
        if v.chat and v.can_send and txt and not txt.startswith("/") and self.backend \
                and time.time() - self.last_typing_sent > 5:
            self.last_typing_sent = time.time()
            self.backend.typing(v.chat.id)

    def complete_nick(self):
        text = self.input.GetValue()
        pos = self.input.GetInsertionPoint()
        start = text.rfind(" ", 0, pos) + 1
        word = text[start:pos].lstrip("@")
        if not word:
            return
        names = {m.name for m in self.view.members}
        names |= {m.nick for m in self.view.msgs[-200:] if m.kind == "msg" and m.nick}
        hits = sorted(n for n in names if n.lower().startswith(word.lower()))
        if len(hits) == 1:
            suffix = ": " if start == 0 else " "
            self.input.SetValue(text[:start] + hits[0] + suffix + text[pos:])
            self.input.SetInsertionPoint(start + len(hits[0]) + len(suffix))
        elif hits:
            common = os.path.commonprefix([h.lower() for h in hits])
            if len(common) > len(word):
                self.input.SetValue(text[:start] + hits[0][:len(common)] + text[pos:])
                self.input.SetInsertionPoint(start + len(common))
            self.SetStatusText(_("Possibilities: {list}").format(list=", ".join(hits[:15])), 0)

    def on_enter(self, _):
        text = self.input.GetValue().strip()
        if not text:
            return
        self.input.SetValue("")
        self.history.append(text)
        self.hist_pos = len(self.history)
        if text.startswith("/") and not text.startswith("//"):
            self.command(text[1:])
        elif self.editing is not None:
            self.do_edit(self.editing, text)
        else:
            self.send(text[1:] if text.startswith("//") else text)

    def send(self, text, silent=False, schedule=None):
        """silent: without a notification for the recipient; schedule: datetime to send it later."""
        v = self.view
        if not (v.chat and self.backend):
            self.add_info(None, _("Open a chat first (Ctrl+O) or use /query name."), "error")
            return
        if not v.can_send:
            self.add_info(v.id, _("You can't write in this chat."), "error")
            return
        v.new_from = None                            # you are replying: everything above has been read
        reply = self.reply_to
        if schedule is not None:                     # scheduled: only appears in the chat later
            self.cancel_context()

            def planned(res):
                self.add_info(v.id, _("Scheduled for {when}: {text} · /scheduled shows all scheduled messages").format(when=res[1], text=text[:80]))
            self.backend.send_text(v.id, text, reply.id if reply else v.thread_top, planned, self.on_error,
                                   schedule=schedule)
            return
        local = Msg(chat_id=v.id, nick=self.me_name, html_text=plain_to_html(text), plain=text,
                    out=True, status="pending", sender_id=self.me_id,
                    reply=(reply.nick, reply.snippet(60), reply.id) if reply else None)
        v.add(local)
        v.chat.rank = time.time()            # latest activity: to the top of the list
        if v.chat.id in self.chats:
            self.chats[v.chat.id].rank = v.chat.rank
        self.request_sidebar()
        self.cancel_context()
        self.force_bottom = True
        self.request_render()

        def ok(msg):
            v.remove(local.id)
            if not msg.reply:                        # don't lose the quote (already in via an update, or local)
                known = v.by_id.get(msg.id)
                msg.reply = (known.reply if known else None) or local.reply
            self._keep_reply(v, msg)
            v.add(msg)
            if v is self.view:
                self.force_bottom = True
                self.request_render()

        def err(e):
            local.status = "failed"
            self.on_error(e)
            if v is self.view:
                self.request_render()
        self.backend.send_text(v.id, text, reply.id if reply else v.thread_top, ok, err, silent=silent)

    def do_edit(self, msg, text):
        v = self.view
        self.cancel_context()
        self.backend.edit_text(v.id, msg.id, text, lambda m: self.on_edit(v.id, m))

    def last_own(self):
        return next((m for m in reversed(self.view.msgs) if m.out and m.id > 0 and m.kind == "msg"), None)

    def cancel_context(self):
        self.reply_to = self.editing = None
        if self.strip.IsShown():
            self.strip.Hide()
            self.root.Layout()

    def start_reply(self, msg):
        self.editing = None
        self.reply_to = msg
        self.strip.set(_("↳ Reply to {name}: {text}").format(name=msg.nick, text=msg.snippet(80)))
        self.input.SetFocus()

    def start_edit(self, msg):
        self.reply_to = None
        self.editing = msg
        self.strip.set(_("✎ Editing message – Enter saves, Esc cancels"))
        self.input.SetValue(msg.plain)
        self.input.SetInsertionPointEnd()
        self.input.SetFocus()

    # ---------------------------------------------------------- files
    def choose_files(self):
        if not self.view.can_send:
            self.add_info(self.view.id, _("Open a chat you can write in first."), "error")
            return
        with wx.FileDialog(self, _("Send files"), style=wx.FD_OPEN | wx.FD_MULTIPLE | wx.FD_FILE_MUST_EXIST,
                           wildcard=_("All files (*.*)|*.*|Images|*.jpg;*.jpeg;*.png;*.gif;*.webp")) as dlg:
            if dlg.ShowModal() == wx.ID_OK:
                self.send_files(dlg.GetPaths())

    def paste_files(self):
        """Ctrl+V: pastes an image or files from the clipboard as an attachment."""
        cb = wx.TheClipboard
        if not cb.Open():
            return False
        try:
            if cb.IsSupported(wx.DataFormat(wx.DF_FILENAME)):
                data = wx.FileDataObject()
                cb.GetData(data)
                files = data.GetFilenames()
                if files:
                    wx.CallAfter(self.send_files, list(files))
                    return True
            if cb.IsSupported(wx.DataFormat(wx.DF_BITMAP)) and not cb.IsSupported(wx.DataFormat(wx.DF_UNICODETEXT)):
                data = wx.BitmapDataObject()
                cb.GetData(data)
                path = os.path.join(CACHEDIR, f"plakken_{time.strftime('%Y%m%d_%H%M%S')}.png")
                data.GetBitmap().SaveFile(path, wx.BITMAP_TYPE_PNG)
                wx.CallAfter(self.send_files, [path])
                return True
        finally:
            cb.Close()
        return False

    def send_files(self, paths):
        v = self.view
        if not (v.chat and v.can_send and self.backend):
            self.add_info(v.id, _("You can't send files here."), "error")
            return
        paths = [p for p in paths if os.path.isfile(p)]
        if not paths:
            return
        names = ", ".join(os.path.basename(p) for p in paths[:4]) + (" …" if len(paths) > 4 else "")
        with wx.TextEntryDialog(self, ngettext("Send {n} file to {chat}:\n{names}\n\nCaption (optional):",
                                               "Send {n} files to {chat}:\n{names}\n\nCaption (optional):",
                                               len(paths)).format(n=len(paths), chat=v.title, names=names), APP, self.input.GetValue()) as dlg:
            if dlg.ShowModal() != wx.ID_OK:
                return
            caption = dlg.GetValue().strip()
        self.input.SetValue("")
        reply = self.reply_to
        self.cancel_context()
        self.SetStatusText(_("Sending: {names}…").format(names=names), 0)     # temporary, disappears when it is done

        def ok(msgs):
            for m in msgs:
                v.add(m)
            done = _("Sent: {names}").format(names=names)
            self.SetStatusText(done, 0)
            wx.CallLater(4000, lambda: self and self.GetStatusBar().GetStatusText(0) == done
                         and self.SetStatusText("", 0))
            if v is self.view:
                self.force_bottom = True
                self.request_render()
        self.backend.send_files(v.id, paths, caption, reply.id if reply else v.thread_top, ok, self.on_error)
