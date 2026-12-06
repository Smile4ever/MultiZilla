"""Message window: links, older messages, scrolling, hover bar and message menu.

Part of MainFrame (see ui.py)."""
import os
import shutil

import wx

from .config import APP
from .dialogs import ChatPicker
from .model import View
from .osutil import open_path
from .widgets import REACTIONS
from .i18n import _


class MessagesMixin:
    # ------------------------------------------------------------- links
    @staticmethod
    def chat_id_of(v):
        if v.chat:
            return v.chat.id
        return v.shared_chat.id if v.shared_chat else None

    def find_msg(self, ref):
        chat, mid = ref.rsplit(":", 1)
        chat, mid = int(chat), int(mid)
        for v in [self.view] + self.views:          # the active tab first
            if self.chat_id_of(v) == chat and mid in v.by_id:
                return v, v.by_id[mid]
        return self.view_for(chat), None

    def on_link(self, href):
        if self.on_link_more(href):                  # polls, bot buttons, … (frame_more.py)
            return
        kind, _, rest = href.partition(":")
        if kind == "m":
            self.msg_menu(*self.find_msg(rest))
        elif kind in ("img", "open"):
            v, m = self.find_msg(rest)
            if m and m.media:
                if self.viewable(m):
                    self.open_media_tab(v, m)
                else:
                    self.open_external(v, m)
        elif kind == "play":
            self.play(*self.find_msg(rest))
        elif kind == "goto":
            chat, mid = rest.rsplit(":", 1)
            v = self.view if self.chat_id_of(self.view) == int(chat) else self.view_for(int(chat))
            if v:
                self.jump_to_message(v, int(mid))
        elif kind == "older":
            self.load_older()
        elif kind == "shared":
            info = self.chats.get(int(rest)) or (self.view_for(int(rest)) or View()).chat
            if info:
                self.open_shared(info)
        elif kind == "common":
            self.show_common(int(rest.split(":")[0]))
        elif kind == "map":
            self.open_map(focus_chat=int(rest))
        elif kind == "contact":
            self.toggle_contact(int(rest))
        elif kind == "sharedcat" and self.view.shared_chat:
            self.load_shared(self.view, rest)
        elif kind == "sharedmore" and self.view.shared_chat:
            self.load_shared(self.view, rest, more=True)
        elif kind == "chat":
            info = self.chats.get(int(rest))
            if info:
                self.open_chat(info)
        elif href.startswith("tg://user?id="):
            self.user_private_id(int(href.split("=", 1)[1]))
        elif kind == "photo":                        # profile photo from /whois: open large
            if os.path.exists(rest):
                open_path(rest)
        elif href.startswith("tg://") or href.startswith(("http://", "https://", "mailto:")):
            if href.startswith("https://t.me/") and self.backend:
                self.join_target(href)
            else:
                wx.LaunchDefaultBrowser(href)

    def load_older(self):
        v = self.view
        hidden = len(v.msgs) - v.render_limit
        if v.chat and hidden > 0:                    # first what is loaded already but hidden
            first_shown = v.msgs[-v.render_limit]
            v.render_limit += 200
            self.scroll_anchor = f"m{first_shown.id}"
            self.request_render()
            return
        if not (v.chat and v.has_older and not v.loading_older and self.backend):
            return
        v.loading_older = True
        oldest = v.oldest_id()
        self.request_render()

        def done(msgs, has_more):
            v.loading_older = False
            v.has_older = has_more
            v.prepend(msgs)
            if v is self.view:
                self.scroll_anchor = f"m{oldest}"
                self.request_render()
        self.backend.load_older(v.chat.id, oldest, done, thread=v.thread_top)

    def output_at_bottom(self):
        ow = self.output
        _, vy = ow.GetViewStart()
        ppu = ow.GetScrollPixelsPerUnit()[1] or 1
        return vy * ppu + ow.GetClientSize().height >= ow.GetVirtualSize().height - max(ppu, self.FromDIP(6))

    def update_stick_later(self):
        wx.CallAfter(self._update_stick)          # after the scrolling itself

    def _update_stick(self):
        """User scrolled: up = let go, all the way down = stick to the bottom again."""
        if self and self.view.chat and not self.view.shared_chat:
            self.view.stick_bottom = self.output_at_bottom()

    def keep_bottom_later(self):
        """Window got smaller/larger (header, player, reply bar, …): stay at the bottom."""
        if self.view.chat and self.view.stick_bottom:
            wx.CallAfter(lambda: self and self.view.stick_bottom and
                         self.output.Scroll(-1, self.output.GetScrollRange(wx.VERTICAL)))

    def scroll_check_later(self):
        if not getattr(self, "_scroll_check_pending", False):
            self._scroll_check_pending = True
            wx.CallLater(120, self.scroll_check)

    def scroll_check(self):
        """Infinite scrolling: a shared-media tab loads more at the end, the chat loads older
        messages when you are all the way at the top."""
        self._scroll_check_pending = False
        if not self:
            return
        ow, v = self.output, self.view
        _, vy = ow.GetViewStart()
        ppu = ow.GetScrollPixelsPerUnit()[1] or 1
        top, ch, total = vy * ppu, ow.GetClientSize().height, ow.GetVirtualSize().height
        if v.shared_chat:
            cat = v.shared_cat
            near_end = top + ch >= total - ch           # less than a screen from the end
            if v.shared_more.get(cat) and cat not in v.shared_loading and v.shared.get(cat) and near_end:
                self.load_shared(v, cat, more=True)
        elif v.chat and v.loaded and not v.loading_older and top <= ppu:
            if len(v.msgs) > v.render_limit or v.has_older:
                self.load_older()

    # -------------------------------------------------- reacting on hover
    def on_output_hover(self, pos):
        v = self.view
        if not v.chat or v.media_src or not self.backend:
            self.hover.hide()
            return
        res = self.output.href_at(pos, with_cell=True)
        if not res:
            self.hover.hide()
            return
        href, cell = res
        hv, m = self.find_msg(href[2:])
        if not m or m.kind != "msg" or m.id < 0 or m.deleted:
            self.hover.hide()
            return
        if self.hover.IsShown() and self.hover.target == (hv, m):
            return
        allowed = self.allowed_reactions.get(hv.chat.id)
        emojis = REACTIONS[:6] if allowed is None else allowed[:6]
        mine = next((r[0] for r in m.reactions if r[2]), None)
        self.hover.build(emojis, mine, hv.can_send)
        abs_y, c = 0, cell
        while c is not None:                 # absolute y = sum of the positions of all parents
            abs_y += c.GetPosY()
            c = c.GetParent()
        row_y = self.output.CalcScrolledPosition(0, abs_y)[1]
        try:
            box = self.output.row_box(cell)
        except Exception:                    # noqa: BLE001 - then just the old position
            box = None
        self.hover.show_for(hv, m, row_y, box)

    def hover_check_later(self):
        wx.CallLater(220, self.hover_check)

    def hover_check(self):
        """Hide when the mouse is no longer over the message or the bar."""
        if not (self and self.hover.IsShown()):
            return
        mp = wx.GetMousePosition()
        if self.hover.GetScreenRect().Contains(mp):
            return
        if self.output.GetScreenRect().Contains(mp):
            self.on_output_hover(self.output.ScreenToClient(mp))
        else:
            self.hover.hide()

    def hover_react(self, emoji):
        if not self.hover.target:
            return
        v, m = self.hover.target
        mine = next((r[0] for r in m.reactions if r[2]), None)
        self.backend.react(v.chat.id, m.id, None if emoji == mine else emoji)
        self.hover.hide()

    def hover_action(self, what):
        if not self.hover.target:
            return
        v, m = self.hover.target
        self.hover.hide()
        if what == "reply":
            self.start_reply(m)
        else:
            self.msg_menu(v, m)

    # ------------------------------------------------------- message menu
    def on_output_menu(self, pos):
        href = self.output.href_at(pos)
        if href:
            self.msg_menu(*self.find_msg(href[2:]))

    def msg_menu(self, v, m):
        if not (v and m and v.chat):
            return
        menu = wx.Menu()
        if m.deleted:                                # deleted: only copying is left
            mi = menu.Append(wx.ID_ANY, _("&Copy text"))
            mi.Enable(bool(m.plain))
            menu.Bind(wx.EVT_MENU, lambda _: self._clip(m.plain), id=mi.GetId())
            self.PopupMenu(menu)
            menu.Destroy()
            return

        def add(label, fn, enabled=True, sub=None):
            target = sub or menu
            mi = target.Append(wx.ID_ANY, label)
            mi.Enable(enabled)
            # bind to the (sub)menu itself: a window binding on reused menu ids
            # could run an action of a previous message
            target.Bind(wx.EVT_MENU, lambda _: fn(), id=mi.GetId())

        if m.kind == "msg":
            add(_("&Reply"), lambda: self.start_reply(m), v.can_send)
            rsub = wx.Menu()
            mine = next((r[0] for r in m.reactions if r[2]), None)
            allowed = self.allowed_reactions.get(v.chat.id)
            choices = REACTIONS if allowed is None else allowed[:12]
            if not choices:
                add(_("(reactions are disabled in this chat)"), lambda: None, False, sub=rsub)
            for emo in choices:
                add(emo + ("  ✓" if emo == mine else ""), lambda e=emo: self.backend.react(v.chat.id, m.id, None if e == mine else e), sub=rsub)
            if mine:
                rsub.AppendSeparator()
                add(_("Remove my reaction"), lambda: self.backend.react(v.chat.id, m.id, None), sub=rsub)
            menu.AppendSubMenu(rsub, _("R&eact"))
        add(_("&Copy text"), lambda: self._clip(m.plain), bool(m.plain))
        if v.chat.username:
            add(_("Copy &link to message"), lambda: self._clip(f"https://t.me/{v.chat.username}/{m.id}"))
        if m.kind == "msg":
            add(_("&Forward to…"), lambda: self.forward(v, m))
            add(_("&Unpin message") if m.pinned else _("&Pin message"), lambda: self.pin_msg(v, m, not m.pinned))
        if m.media and m.media.poll and m.media.poll["voted"] and not m.media.poll["closed"] and not m.media.poll["quiz"]:
            add(_("Retract &vote"), lambda: self.poll_click(v, m, "unvote", None))
        if m.media and m.media.kind not in ("poll", "location", "contact", "webpage", "dice", "other"):
            menu.AppendSeparator()
            if m.media.kind in ("voice", "audio"):
                add(_("&Play"), lambda: self.play(v, m))
            if self.viewable(m):
                add(_("Open in new &tab"), lambda: self.open_media_tab(v, m))
            add(_("&Open with default program"), lambda: self.open_external(v, m))
            add(_("Save &as…"), lambda: self.save_as(v, m))
        if m.out and m.kind == "msg":
            menu.AppendSeparator()
            if self.can_edit(v, m):                  # Telegram: only the first 48 hours (frame_groups.py)
                add(_("&Edit"), lambda: self.start_edit(m))
            add(_("&Delete for everyone"), lambda: self.delete(v, m))
        elif m.kind in ("msg", "join") and v.type in ("group", "supergroup") and self.is_admin(v):
            menu.AppendSeparator()                   # admin: messages and members of others
            if m.kind == "msg":
                add(_("&Delete message for everyone"), lambda: self.delete(v, m))
            if m.sender_id and m.sender_id > 0:
                info = self.chats.get(v.chat.id, v.chat)
                add(_("Remove {name} from the group…").format(name=m.nick),
                    lambda: self.member_action(info, "kick", m.nick, m.sender_id))
                add(_("Ban {name}…").format(name=m.nick), lambda: self.member_action(info, "ban", m.nick, m.sender_id))
        self.PopupMenu(menu)
        menu.Destroy()

    def _clip(self, text):
        if wx.TheClipboard.Open():
            wx.TheClipboard.SetData(wx.TextDataObject(text))
            wx.TheClipboard.Close()
            self.SetStatusText(_("Copied"), 0)

    def save_as(self, v, m):
        def save(path):
            with wx.FileDialog(self, _("Save as"), defaultFile=os.path.basename(path),
                               style=wx.FD_SAVE | wx.FD_OVERWRITE_PROMPT) as dlg:
                if dlg.ShowModal() == wx.ID_OK:
                    shutil.copyfile(path, dlg.GetPath())
                    self.SetStatusText(_("Saved: {path}").format(path=dlg.GetPath()), 0)
        if m.media.path and os.path.exists(m.media.path):
            save(m.media.path)
        else:
            self.download(v, m, save)

    def delete(self, v, m):
        if wx.MessageBox(_("Delete this message for everyone?\n\n{text}").format(text=m.snippet(120)), APP,
                         wx.YES_NO | wx.ICON_QUESTION, self) == wx.YES:
            self.backend.delete(v.chat.id, [m.id], lambda ids: self.on_delete(v.chat.id, ids, own=True))

    def forward(self, v, m):
        with ChatPicker(self, list(self.chats.values()), _("Forward to…")) as dlg:
            self.scale_dialog(dlg)
            if dlg.ShowModal() != wx.ID_OK or not dlg.selection():
                return
            target = dlg.selection()

        def done(to_chat, msgs):
            tv = self.view_for(to_chat)
            if tv and tv.loaded:
                for x in msgs:
                    tv.add(x)
                if tv is self.view:
                    self.request_render()
            self.SetStatusText(_("Forwarded to {name}").format(name=target.title), 0)
        self.backend.forward(v.chat.id, [m.id], target.id, done)
