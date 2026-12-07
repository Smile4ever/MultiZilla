"""Data model shared by the backend and the interface.

The backend creates these objects (in its own thread) and hands them to the interface
via wx.CallAfter. After that only the interface changes them.
"""
import datetime as dt
import html
import itertools
import re
from .i18n import _

_local_ids = itertools.count(-1, -1)   # temporary ids for messages that are still being sent

URL_RE = re.compile(r"(https?://[^\s<]+)")


def plain_to_html(text):
    out = html.escape(text or "")
    out = URL_RE.sub(lambda m: f'<a href="{m.group(1)}">{m.group(1)}</a>', out)
    return out.replace("\n", "<br>")


class Media:
    """kind: photo, sticker, voice, audio, video, videonote, gif, file,
    location, poll, contact, webpage, dice, other"""

    def __init__(self, kind, label="", **kw):
        self.kind = kind
        self.label = label
        self.thumb = None        # path to the inline image (already scaled)
        self.w = self.h = None   # display size of thumb
        self.path = None         # path to the fully downloaded file
        self.duration = None     # seconds (audio/video)
        self.waveform = None     # list of 0..31 (voice messages)
        self.url = None
        self.size = None         # bytes
        self.loading = False
        self.poll = None         # poll: dict(question, options=[(text, votes, chosen, correct)], …)
        self.__dict__.update(kw)


class Msg:
    def __init__(self, id=None, chat_id=None, date=None, nick=None, html_text="",
                 kind="msg", sender_id=None, out=False, mentioned=False, reply=None,
                 media=None, reactions=None, edited=False, views=None, fwd=None,
                 status=None, plain="", grouped_id=None, links=None, pinned=False, buttons=None,
                 comments=None, thread_id=None):
        self.id = id if id is not None else next(_local_ids)
        self.chat_id = chat_id
        self.date = date or dt.datetime.now().astimezone()
        self.nick = nick
        self.html = html_text          # already safe HTML
        self.plain = plain             # plain text (copying, editing, quoting)
        self.kind = kind               # msg, action, info, error, join, part, service
        self.sender_id = sender_id
        self.out = out
        self.mentioned = mentioned
        self.reply = reply             # (name, snippet, reply_id)
        self.media = media
        self.reactions = reactions or []   # [(emoji, count, by_me)]
        self.edited = edited
        self.views = views
        self.fwd = fwd                 # "forwarded from …"
        self.status = status           # pending, sent, read, failed (own messages only)
        self.grouped_id = grouped_id   # album: messages with the same id belong together
        self.links = links or []       # URLs in the message (for "Shared › Links")
        self.pinned = pinned           # pinned in the chat
        self.buttons = buttons         # bot buttons: [[(text, kind, url)]]
        self.comments = comments       # channel post: number of comments in the discussion group
        self.thread_id = thread_id     # forum topic or thread this message is in
        self.deleted = False           # deleted, but kept in light grey (keep_deleted option)
        self.stalked = None            # keyword (/stalk) that makes this message count as a mention

    def copy_meta(self):
        """Copy with only what _announce_reactions compares (reactions)."""
        c = Msg.__new__(Msg)
        c.reactions = list(self.reactions)
        return c

    @classmethod
    def info(cls, text, kind="info", html_text=None):
        return cls(kind=kind, html_text=html_text or plain_to_html(text), plain=text)

    @property
    def local(self):
        return self.id < 0

    def snippet(self, n=40):
        s = self.plain or (self.media.label if self.media else "")
        s = " ".join(s.split())
        return s if len(s) <= n else s[:n - 1] + "…"


class Member:
    def __init__(self, name, role="member", online=False, user_id=None, is_me=False):
        self.name, self.role, self.online = name, role, online
        self.user_id, self.is_me = user_id, is_me
        self.online_until = 0        # time (epoch) at which 'online' expires; 0 = don't track


class ChatInfo:
    """What we know about a chat without opening it (dialog list)."""

    def __init__(self, id, title, type, unread=0, mentions=0, can_send=True,
                 read_outbox_max_id=0, username=None, pinned=False, bot=False,
                 user_id=None, last="", muted=False, archived=False):
        self.id, self.title, self.type = id, title, type
        self.unread, self.mentions, self.can_send = unread, mentions, can_send
        self.read_outbox_max_id = read_outbox_max_id
        self.username, self.pinned, self.bot = username, pinned, bot
        self.user_id, self.last, self.muted = user_id, last, muted
        self.archived = archived     # in Telegram's archive (folder 1): hidden in the sidebar by default
        self.photo_id = None         # profile photo (None = none; then we show initials)
        self.online = False          # only for private chats
        self.online_until = 0        # time (epoch) at which 'online' expires; 0 = don't track
        self.phone = None            # phone number (digits only), if Telegram gives it
        self.rank = 0                # sort order in the sidebar (higher = more recent)
        self.blocked = False         # person I have blocked (known after opening)
        self.draft = ""              # draft Telegram keeps for this chat (all devices)
        self.folders = set()         # chat folders this chat is in (ids)
        self.left = False            # group/channel I am not a member of (yet)
        self.forum = False           # supergroup with topics
        self.contact = False         # person in my Telegram contacts (for chat folders)


class View:
    """A tab. chat is None for the Telegram (account) tab."""

    network_title = "Telegram"      # title of that tab: Telegram, Discord or MultiZilla (frame_backend)

    def __init__(self, chat=None):
        self.chat = chat
        self.msgs = []
        self.by_id = {}
        self.members = []
        self.header = []
        self.unread = 0
        self.activity = 0           # 0 none, 1 minor, 2 activity, 3 attention
        self.loaded = False
        self.has_older = True
        self.loading_older = False
        self.typing = {}            # name -> time
        self.early = []             # messages that came in while the chat was loading
        self.media_src = None       # media tab: (source View, Msg)
        self.saved_top = None       # shared-media tab: scroll position when you left it
        self.map_tab = False        # tab with the friends map
        self.pinned_tab = False     # pinned: at the front, compact, can't be closed by accident
        self.shared_chat = None     # "shared media" tab: ChatInfo
        self.shared_cat = "media"
        self.shared = {}            # category -> [Msg]
        self.shared_more = {}       # category -> more to load?
        self.shared_counts = {}     # category -> count according to Telegram
        self.shared_loading = set()  # categories that are loading now
        self.render_limit = 200     # only draw the last N messages (speed)
        self.flash_id = None        # message that lights up briefly (search result, jump to original)
        self.draft = ""             # half-typed text, kept when switching tabs
        self.new_from = None        # id of the first unread message: that is where "new messages" goes
        self.new_count = 0          # this many messages were unread when you opened the chat
        self.stick_bottom = True    # "stick" to the bottom until the user scrolls up
        self.thread = None          # thread tab: (id of the start message, title)

    @property
    def id(self):
        return self.chat.id if self.chat else None

    @property
    def title(self):
        if self.map_tab:
            return _("⌖ Friends map")
        if self.shared_chat:
            return _("▤ {chat}: shared").format(chat=self.shared_chat.title)
        if self.media_src:
            m = self.media_src[1]
            icon = {"photo": "▣", "sticker": "☺", "file": "▤"}.get(m.media.kind, "▶")
            t = f"{icon} {(m.nick or '').split(' ')[0]}: {m.media.label}"
            return t if len(t) <= 32 else t[:31] + "…"
        if self.thread and self.chat:
            t = f"{self.chat.title} › {self.thread[1]}"
            return t if len(t) <= 40 else t[:39] + "…"
        return self.chat.title if self.chat else View.network_title

    @property
    def thread_top(self):
        """Start message of the thread: new messages go as a reply to it."""
        return self.thread[0] if self.thread else None

    @property
    def type(self):
        if self.map_tab:
            return "map"
        if self.shared_chat:
            return "shared"
        if self.media_src:
            return "media"
        return self.chat.type if self.chat else "network"

    @property
    def can_send(self):
        return bool(self.chat and self.chat.can_send)

    def add(self, msg):
        """Adds or replaces (same id). Returns True if it is new."""
        old = self.by_id.get(msg.id)
        if old is not None:
            self.msgs[self.msgs.index(old)] = msg
            self.by_id[msg.id] = msg
            return False
        self.msgs.append(msg)
        self.by_id[msg.id] = msg
        if len(self.msgs) > 1 and self.msgs[-2].date > msg.date:
            self.msgs.sort(key=lambda m: m.date)   # stable: the same time stays in order
        return True

    def read_elsewhere(self, max_id, still_unread=None):
        """Everything up to max_id was read, e.g. on another device. Updates the unread
        counter, the activity colour and the "new messages" line, and returns how many
        messages are still unread. still_unread: Telegram's own count, if it sent one."""
        later = {m.id for m in self.msgs + self.early
                 if m.id > max_id and not m.out and m.kind == "msg" and not m.deleted}
        if self.loaded:
            left = min(self.unread, len(later))
        else:                       # messages not loaded yet: only Telegram knows the count
            left = min(self.unread, len(later) if still_unread is None else still_unread)
            self.new_count = min(self.new_count, left)
        self.unread = left
        if not left and self.activity >= 2:
            self.activity = 0
        if self.new_from is not None and self.new_from <= max_id:
            nxt = [m.id for m in self.msgs if m.id in later]
            self.new_from = nxt[0] if nxt else None
        return left

    def merge(self, msg):
        """Process a changed version of a message (reaction, edit, …) from Telegram.
        If only the text/media version stayed the same (e.g. a reaction), the existing
        message stays and only gets the new reactions, views, pin and buttons: that way
        nothing that was already loaded here gets lost (thumbnail, downloaded file,
        waveform, …). Returns (old, kept message) or (None, None)."""
        old = self.by_id.get(msg.id)
        if old is None:
            return None, None
        before = old.copy_meta()
        if old.html == msg.html and old.edited == msg.edited and \
                (old.media is None) == (msg.media is None) and \
                (old.media is None or old.media.kind == msg.media.kind):
            for k in ("reactions", "views", "pinned", "buttons", "comments", "status"):
                if getattr(msg, k) is not None or k in ("pinned", "reactions"):
                    setattr(old, k, getattr(msg, k))
            if old.media is not None and msg.media is not None and msg.media.poll:
                old.media.poll = msg.media.poll            # poll: new votes
            return before, old
        if old.media is not None and msg.media is not None and old.media.kind == msg.media.kind:
            for k in ("thumb", "w", "h", "path", "waveform"):      # already loaded: take it over
                if getattr(old.media, k) and not getattr(msg.media, k):
                    setattr(msg.media, k, getattr(old.media, k))
        msg.deleted, msg.stalked = old.deleted, old.stalked
        msg.mentioned = msg.mentioned or old.mentioned
        self.add(msg)
        return before, msg

    def prepend(self, msgs):
        new = [m for m in msgs if m.id not in self.by_id]
        for m in new:
            self.by_id[m.id] = m
        self.msgs[:0] = new
        return new

    def remove(self, msg_id):
        m = self.by_id.pop(msg_id, None)
        if m is not None:
            self.msgs.remove(m)
        return m

    def oldest_id(self):
        return next((m.id for m in self.msgs if m.id and m.id > 0), 0)

    def newest_id(self):
        return max((m.id for m in self.msgs if m.id and m.id > 0), default=0)
