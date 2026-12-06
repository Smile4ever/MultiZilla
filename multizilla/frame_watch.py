"""Keeping watch, as in ChatZilla: keywords (/stalk) and a notification when someone comes online (/notify).

Part of MainFrame (see ui.py)."""

from .cmdparse import stalk_regex
from .model import ChatInfo, plain_to_html
from .widgets import fold
from .i18n import _, N_


class WatchMixin:
    # ------------------------------------------------------- keywords
    @property
    def stalk_re(self):
        """Regex for the keywords (None if there are none); recalculated when the list changes."""
        words = tuple(self.cfg["stalk_words"])
        if getattr(self, "_stalk_cache", (None,))[0] != words:
            self._stalk_cache = (words, stalk_regex(words))
        return self._stalk_cache[1]

    def stalk_hit(self, msg):
        """The keyword in an incoming message, or None."""
        rx = self.stalk_re
        if rx is None or msg.kind != "msg" or msg.out:
            return None
        hit = rx.search(msg.plain or "")
        return hit.group(0) if hit else None

    def set_stalk_words(self, words):
        seen, out = set(), []
        for w in words:
            w = " ".join(w.split())
            if w and w.lower() not in seen:
                seen.add(w.lower())
                out.append(w)
        self.cfg["stalk_words"] = out
        self.request_render()

    def stalk_cmd(self, arg, add=True):
        words = self.cfg["stalk_words"]
        if not arg:
            self.add_info(None, _("Keywords: {list}").format(list=", ".join(f"“{w}”" for w in words)) if words else
                          _("No keywords. /stalk <word> adds one: messages with that word "
                            "are highlighted and you get a notification."))
            return
        if add:
            if any(w.lower() == arg.lower() for w in words):
                self.add_info(None, _("“{word}” is already a keyword.").format(word=arg))
                return
            self.set_stalk_words(words + [arg])
            self.add_info(None, _("Keyword “{word}” added. Messages with that word are highlighted.").format(word=arg))
        else:
            left = [w for w in words if w.lower() != arg.lower()]
            if len(left) == len(words):
                self.add_info(None, _("“{word}” is not a keyword.").format(word=arg), "error")
                return
            self.set_stalk_words(left)
            self.add_info(None, _("Keyword “{word}” removed.").format(word=arg))

    # ------------------------------------------ notify when someone comes online
    def watched(self):
        """{user_id: name} of the people you want a notification for when they come online."""
        w = self.cfg["notify_online"]
        if isinstance(w, list):                      # old/empty form
            w = self.cfg["notify_online"] = {}
        return {int(k): v for k, v in w.items()}

    def set_watch(self, user_id, name, on):
        w = {str(k): v for k, v in self.watched().items()}
        if on:
            w[str(user_id)] = name
        else:
            w.pop(str(user_id), None)
        self.cfg["notify_online"] = w

    def is_watched(self, user_id):
        return user_id in self.watched()

    def toggle_watch(self, info):
        on = not self.is_watched(info.id)
        self.set_watch(info.id, info.title, on)
        self.SetStatusText((_("Notify when {name} comes online: on") if on else _("Notify when {name} comes online: off")).format(name=info.title), 0)

    def find_person(self, text):
        """Person (user_id, name) for a name or @username: private chats and the members
        of the current tab. Returns (result, error message)."""
        q = fold(text.strip().lstrip("@"))
        people = {}
        for c in self.chats.values():
            if c.type == "private" and not c.bot and c.id != self.me_id:
                people[c.id] = (c.title, c.username or "")
        for m in self.view.members:
            if m.user_id and not m.is_me:
                people.setdefault(m.user_id, (m.name, ""))
        exact = [(i, n) for i, (n, u) in people.items() if q in (fold(n), fold(u))]
        part = [(i, n) for i, (n, u) in people.items() if q in fold(n) or (u and q in fold(u))]
        hits = exact or part
        if len(hits) > 1:                            # same name: whoever has a private chat with you
            chatted = [h for h in hits if h[0] in self.chats]
            hits = chatted if len(chatted) == 1 else hits
        if len(hits) == 1:
            return hits[0], None
        if not hits:
            return None, _("Nobody found with the name “{name}”.").format(name=text)
        return None, _("Several people: {names}. Type more of the name.").format(names=", ".join(n for _i, n in hits[:8]))

    def notify_cmd(self, arg, add=None):
        """/notify: list · /notify name: on/off (like ChatZilla) · /unnotify name: off."""
        if not arg:
            w = self.watched()
            self.add_info(None, _("Notify when online: {list}").format(list=", ".join(
                f"{n} ({_('online') if self.chats.get(i) and self.chats[i].online else _('offline')})"
                for i, n in w.items())) if w else
                _("Nobody in the list. /notify <name> notifies you when that person comes online."))
            return
        found, err = self.find_person(arg)
        if not found:
            self.add_info(None, err, "error")
            return
        uid, name = found
        on = not self.is_watched(uid) if add is None else add
        self.set_watch(uid, name, on)
        self.add_info(None, (_("You'll get a notification when {name} comes online.") if on else
                      _("No more notification when {name} comes online.")).format(name=name))

    def came_online(self, user_id):
        """Someone from the /notify list came online: notification + line in the Telegram tab."""
        name = self.watched().get(user_id)
        if name is None:
            return
        chat = self.chats.get(user_id)
        name = chat.title if chat else name
        self.add_info(None, "", html_text=_("{name} came online.").format(name=f'<a href="chat:{user_id}">{plain_to_html(name)}</a>'))
        if self.active != 0:
            self.views[0].activity = max(self.views[0].activity, 2)
            self.tabbar.Refresh()
        if self.cfg["notify"]:
            self._show_note(chat or ChatInfo(user_id, name, "private"), _("{name} is online").format(name=name), _("Click to open the chat"))

    HELP_WATCH = [
        N_("/stalk [word] · /unstalk <word> — keywords: messages with that word are highlighted "
           "and notify you (without a word: the list)"),
        N_("/notify [name] · /unnotify <name> — notify when someone comes online (without a name: the list)"),
    ]
