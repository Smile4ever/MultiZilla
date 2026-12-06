"""Media: downloading, playing, media tabs, shared media and opening files.

Part of MainFrame (see ui.py)."""
import os
import threading

import wx

from .config import APP
from .mediautil import AudioPlayer, duration_str
from .model import View
from .osutil import is_risky, open_path, reveal_path
from .viewer import kind_of
from .i18n import _


class MediaMixin:
    def download(self, v, m, then):
        if not self.backend:
            return
        m.media.loading = True
        self.SetStatusText(_("Downloading: {name}…").format(name=m.media.label), 0)
        if v is self.view:
            self.request_render()

        def done(path):
            m.media.loading = False
            m.media.path = path
            self.SetStatusText("", 0)
            if v is self.view:
                self.request_render()
            if path:
                then(path)
        self.backend.download(m.chat_id or self.chat_id_of(v), m.id, done)

    def play(self, v, m):
        if not (m and m.media):
            return
        key = f"{m.chat_id or self.chat_id_of(v)}:{m.id}"
        if self.player.key == key and self.player.active:
            self.playerbar.toggle()
            return
        title = f"{m.nick} – {m.media.label}" + (f" ({duration_str(m.media.duration)})" if m.media.duration else "")

        def start(path):
            self.SetStatusText(_("Preparing playback: {name}…").format(name=m.media.label), 0)

            def decode():                    # decode in the background, not in the GUI thread
                try:
                    data = AudioPlayer.decode(path)
                except Exception as e:      # unknown format → system player
                    wx.CallAfter(failed, e)
                    return
                wx.CallAfter(ready, data)

            def failed(e):
                self.SetStatusText(_("Can't play this in MultiZilla ({error}); opening the system player.").format(error=e), 0)
                self.open_file(path)

            def ready(data):
                if not self:
                    return
                self.player.start(data, key, title)
                self.SetStatusText("", 0)
                self.playerbar.start(title)
                self.request_render()
            threading.Thread(target=decode, daemon=True).start()
        if m.media.path and os.path.exists(m.media.path):
            start(m.media.path)
        else:
            self.download(v, m, start)

    # ------------------------------------------------------ media tabs
    def viewable(self, m):
        md = m.media
        if not md:
            return False
        if md.kind in ("photo", "sticker", "video", "gif", "videonote"):
            return True
        return md.kind == "file" and kind_of(md.label) is not None

    def viewer_items(self, v):
        return [m for m in v.msgs if m.kind == "msg" and self.viewable(m)]

    def open_media_tab(self, v, m):
        """Photo/video/PDF in a tab of its own at the bottom (reusing an existing tab)."""
        for i, t in enumerate(self.views):
            if t.media_src and t.media_src[1] is m:
                self.switch_to(i)
                return
        t = View()
        t.media_src = (v, m)
        self.views.append(t)
        self.switch_to(len(self.views) - 1)

    def show_media_view(self, t):
        """Shows the content of media tab t in the panel (only if it is active)."""
        v, m = t.media_src
        md = m.media
        title = f"{m.nick} · {md.label}"
        items = self.viewer_items(v)
        i = next((k for k, x in enumerate(items) if x is m), -1)
        self.media.set_nav(i > 0, 0 <= i < len(items) - 1)

        def show(path):
            if self.view is t and t.media_src == (v, m) and path:
                if kind_of(path) is None and md.kind in ("photo", "sticker"):
                    path = md.thumb or path         # e.g. a webp sticker without an extension
                self.media.show(path, title, gif=md.kind == "gif")
        def downloaded(path):
            if self.view is t and t.media_src == (v, m) and path:
                self.media.downloaded(path, title, gif=md.kind == "gif")
        if md.kind == "sticker" and md.thumb:
            show(md.thumb)
        elif md.path and os.path.exists(md.path):
            show(md.path)
        else:
            stream = None                   # a video can already play while it downloads
            if md.kind == "video" and self.backend and hasattr(self.backend, "stream_url"):
                stream = self.backend.stream_url(m.chat_id or self.chat_id_of(v), m.id)
            self.media.loading(title, md.thumb, md.size, stream)
            self.download(v, m, downloaded)

    def on_download_progress(self, chat_id, msg_id, done, total):
        """Backend: progress of a download that was asked for; shown in the viewer."""
        t = self.view
        if t.media_src:
            v, m = t.media_src
            if m.id == msg_id and (m.chat_id or self.chat_id_of(v)) == chat_id:
                self.media.progress(done, total)

    def open_shared(self, info):
        """Tab with all photos/videos, files, links, music and voice of a chat."""
        for i, t in enumerate(self.views):
            if t.shared_chat and t.shared_chat.id == info.id:
                self.switch_to(i)
                return
        t = View()
        t.shared_chat = info
        t.loaded = True
        self.views.append(t)
        self.switch_to(len(self.views) - 1)
        self.load_shared(t, "media")

        def counts(c):
            t.shared_counts = c or {}
            if t is self.view:
                self.request_render()
        self.backend.shared_counts(info.id, counts)

    def load_shared(self, t, cat, more=False):
        t.shared_cat = cat
        t.msgs = t.shared.get(cat, [])
        if cat in t.shared and not more:
            self.request_render()
            return
        if cat in t.shared_loading:
            return
        t.shared_loading.add(cat)
        self.request_render()
        have = t.shared.get(cat) or []
        before = min(x.id for x in have) if more and have else 0

        def done(msgs, has_more):
            t.shared_loading.discard(cat)
            lst = t.shared.setdefault(cat, [])
            have_ids = {x.id for x in lst}            # duplicates per category: the same message
            for x in msgs:                            # can be in both "files" and "links"
                if x.id not in have_ids:
                    lst.append(x)
                    have_ids.add(x.id)
                    t.by_id[x.id] = x
            t.shared_more[cat] = has_more
            if t.shared_cat == cat:
                t.msgs = lst
            if t is self.view:
                self.request_render()
        self.backend.shared(t.shared_chat.id, cat, before, done)

    def viewer_step(self, step):
        """◀ ▶ in a media tab: previous/next photo or video from the same chat."""
        t = self.view
        if not t.media_src:
            return
        v, m = t.media_src
        items = self.viewer_items(v)
        if m in items:
            j = items.index(m) + step
            if 0 <= j < len(items):
                t.media_src = (v, items[j])
                self.update_title()
                self.tabbar.Refresh()
                self.show_media_view(t)

    def close_viewer(self):
        if self.view.media_src or self.view.shared_chat or self.view.map_tab:
            self.close_view(self.active)

    def open_external(self, v, m):
        if m.media.path and os.path.exists(m.media.path):
            self.open_file(m.media.path, from_other=not m.out)
        else:
            self.download(v, m, lambda p: self.open_file(p, from_other=not m.out))

    def open_file(self, path, from_other=True):
        """Open an attachment with the default program. Programs and scripts (.exe, .bat,
        .js, .app, .sh, …) that someone else sent are not opened without a warning:
        such a file can take over your computer."""
        if from_other and is_risky(path):
            name = os.path.basename(path)
            dlg = wx.MessageDialog(
                self, _("“{name}” is a program or script.\n\nOnly open it if you trust the sender "
                        "and expected this file: attachments like this can take over your computer.").format(name=name),
                _("{app} – possibly dangerous attachment").format(app=APP), wx.YES_NO | wx.CANCEL | wx.NO_DEFAULT | wx.ICON_WARNING)
            dlg.SetYesNoCancelLabels(_("&Open anyway"), _("Show in &folder"), _("Cancel"))
            res = dlg.ShowModal()
            dlg.Destroy()
            if res == wx.ID_NO:
                reveal_path(path)
            if res != wx.ID_YES:
                return
        try:
            open_path(path)
        except OSError as e:
            self.SetStatusText(_("Can't open: {error}").format(error=e), 0)

    def stop_audio(self):
        self.player.stop()
        self.playerbar.stop()
        self.request_render()
