"""Searching a chat, jumping to a message and saving a conversation as text.

Part of MainFrame (see ui.py)."""

import wx

from .config import APP
from .dialogs import SearchDialog
from .model import Msg
from . import export
from .i18n import _, ngettext


class SearchMixin:
    def add_info(self, chat_id, text, kind="info", html_text=None, show=False):
        """Info message in a chat, or with chat_id None in the Telegram tab.
        show: show that tab right away too. A hidden Telegram tab comes back."""
        v = self.view_for(chat_id) if chat_id else self.views[0]
        v = v or self.views[0]
        v.msgs.append(Msg.info(text, kind, html_text))
        if v is self.views[0] and self.net_hidden:
            self.net_hidden = False
            self.tabbar.Refresh()
        if show and v is not self.view:
            self.switch_to(self.views.index(v))
        elif v is self.view:
            self.request_render()
        elif kind == "error" or v is self.views[0]:
            v.activity = max(v.activity, 1)
            self.tabbar.Refresh()

    def copy_selection(self):
        text = self.output.SelectionToText() or self.input.GetStringSelection()
        if text and wx.TheClipboard.Open():
            wx.TheClipboard.SetData(wx.TextDataObject(text))
            wx.TheClipboard.Close()

    def find_in_view(self):
        """Search the whole history of the chat (Ctrl+F): Telegram searches on the server,
        supplemented with literal matches in what is loaded already."""
        v = self.view
        if not v.chat:
            self.SetStatusText(_("You can only search in a chat"), 0)
            return
        if self.search_dlg:
            self.search_dlg.Destroy()
        self.search_dlg = SearchDialog(self, v)
        self.scale_dialog(self.search_dlg)
        self.search_dlg.Show()

    def search_chat(self, v, query, cb):
        """Results [(id, date, sender, text)], newest first."""
        q = query.lower()
        local = {m.id: (m.id, m.date, m.nick or "", m.plain or "") for m in v.msgs
                 if m.id > 0 and m.kind == "msg" and q in (m.plain or "").lower()}

        def done(hits):
            merged = dict(local)
            merged.update({h[0]: h for h in hits})
            cb(sorted(merged.values(), key=lambda h: h[0], reverse=True))
        if self.backend and v.chat:
            self.backend.search(v.chat.id, query, done)
        else:
            done([])

    def jump_to_message(self, v, mid):
        """Jump to a message; load missing older messages first (without a gap)."""
        if v not in self.views:
            return
        if self.view is not v:
            self.switch_to(self.views.index(v))
        if mid in v.by_id:
            idx = v.msgs.index(v.by_id[mid])
            v.render_limit = max(v.render_limit, len(v.msgs) - idx + 20)
            v.stick_bottom = False
            v.flash_id = mid
            self.scroll_anchor = f"m{mid}"
            self.request_render()

            def unflash():
                if self and v.flash_id == mid:
                    v.flash_id = None
                    if v is self.view:
                        self.request_render()
            wx.CallLater(2500, unflash)
            return
        oldest = v.oldest_id()
        if not (self.backend and v.chat and v.has_older and oldest and mid < oldest) or v.thread:
            self.SetStatusText(_("That message no longer exists or is not available."), 0)
            return
        if v.loading_older:
            return
        v.loading_older = True
        self.SetStatusText(_("Loading older messages up to the message you're looking for…"), 0)
        self.request_render()

        def loaded(msgs, has_more, capped):
            v.loading_older = False
            v.has_older = has_more
            v.prepend(msgs)
            if mid in v.by_id:
                self.SetStatusText("", 0)
                self.jump_to_message(v, mid)
            elif capped:
                self.SetStatusText(_("The message is very far back; 5000 messages have been loaded. "
                                     "Double-click again to load further."), 0)
                self.request_render()
            else:
                self.SetStatusText(_("That message no longer exists."), 0)
                self.request_render()
        self.backend.load_range(v.chat.id, oldest, mid, loaded)

    @staticmethod
    def is_chat_view(v):
        return bool(v.chat) and not (v.media_src or v.shared_chat or v.map_tab)

    def save_chat(self, v=None):
        """Save the conversation as .txt: only what is loaded, or the full history."""
        v = v or self.view
        if not self.is_chat_view(v):
            self.SetStatusText(_("Choose a conversation to save first"), 0)
            return
        full = False
        if self.backend and v.has_older:
            dlg = wx.MessageDialog(self, _("What do you want to save of “{name}”?").format(name=v.title), _("Save conversation"),
                                   wx.YES_NO | wx.CANCEL | wx.ICON_QUESTION)
            dlg.SetYesNoCancelLabels(_("&Full history"), _("&Loaded messages ({n})").format(n=len(v.msgs)), _("Cancel"))
            dlg.SetExtendedMessage(_("The full history is fetched from Telegram; "
                                     "for large groups that can take a while."))
            res = dlg.ShowModal()
            dlg.Destroy()
            if res == wx.ID_CANCEL:
                return
            full = res == wx.ID_YES
        with wx.FileDialog(self, _("Save conversation as"), defaultFile=export.safe_filename(v.title),
                           wildcard=_("Text files (*.txt)|*.txt|All files (*.*)|*.*"),
                           style=wx.FD_SAVE | wx.FD_OVERWRITE_PROMPT) as fd:
            if fd.ShowModal() != wx.ID_OK:
                return
            path = fd.GetPath()
        self.write_chat(v, path, full)

    def write_chat(self, v, path, full=False):
        title = v.title

        def write(rows):
            try:
                with open(path, "w", encoding="utf-8-sig", newline="") as f:
                    f.write(export.format_log(title, rows))
            except OSError as e:
                wx.MessageBox(_("Saving failed:\n{error}").format(error=e), APP, wx.OK | wx.ICON_ERROR, self)
                return
            self.SetStatusText(_("Conversation saved: {path}").format(path=path), 0)
        if full:
            self.SetStatusText(_("Fetching the history of {name}…").format(name=title), 0)
            self.backend.export_history(
                v.chat.id, lambda n: self and self.SetStatusText(ngettext("Fetching the history of {name}… {n} message",
                                                                 "Fetching the history of {name}… {n} messages", n).format(name=title, n=n), 0),
                write)
        else:
            write([export.row_of(m) for m in v.msgs])
