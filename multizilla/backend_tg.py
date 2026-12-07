"""Telegram connection via Telethon (MTProto, user API).

Telethon runs in its own thread with its own asyncio loop. The interface
calls the public methods from the GUI thread; results and events go back
to the `ui` object via wx.CallAfter.
"""
import asyncio
import datetime as dt
import html as htmlmod
import os
import random
import threading
import time
import traceback

import wx
from PIL import Image
from telethon import TelegramClient, errors, events, functions, types, utils
from telethon.extensions import html as tg_html

from . import avatars, streamer
from .backend_tg_more import ExtrasMixin, GroupsMixin, MoreMixin, buttons_of, poll_data, when_text
from .config import APP, CACHEDIR, FILESDIR, SESSION, VERSION
from .mediautil import MAX_H, MAX_W, STICKER, duration_str, fit, make_thumb, size_str
from .model import ChatInfo, Media, Member, Msg
from .i18n import _, fmt_number, fmt_int

PAGE = 60   # messages per batch
AUTO_MAX = 200 * 1024 * 1024   # download files/audio/videos up to 200 MB automatically
AUTO_KINDS = ("video", "gif", "videonote", "file", "audio", "voice")


def describe(e):
    if isinstance(e, errors.FloodWaitError):
        return _("Telegram asks to wait {n} s (too many requests).").format(n=e.seconds)
    if isinstance(e, errors.PinnedDialogsTooMuchError):
        return _("You already have the maximum number of pinned chats (5, or 10 with Telegram Premium). Unpin one first.")
    if isinstance(e, errors.ReactionInvalidError):
        return _("That reaction is not allowed in this chat.")
    if isinstance(e, errors.ChatWriteForbiddenError):
        return _("You can't write in this chat.")
    if isinstance(e, errors.MessageNotModifiedError):
        return _("The message was not changed.")
    if isinstance(e, errors.UsernameOccupiedError):
        return _("That username is already taken.")
    if isinstance(e, (errors.UsernameInvalidError, errors.UsernameNotModifiedError)):
        return _("Invalid or unchanged username (at least 5 characters: letters, digits and _).")
    if isinstance(e, errors.ChatAdminRequiredError):
        return _("You need to be an admin in this chat for that.")
    if isinstance(e, errors.UserPrivacyRestrictedError):
        return _("This person doesn't allow you to add them (privacy settings).")
    if isinstance(e, errors.InviteHashExpiredError):
        return _("This invite link has expired.")
    if isinstance(e, errors.InviteRequestSentError):
        return _("Your request to join has been sent. An admin still has to approve it.")
    if isinstance(e, errors.UserAlreadyParticipantError):
        return _("You are already a member of this chat.")
    if isinstance(e, errors.ScheduleDateTooLateError):
        return _("That time is too far in the future (one year at most).")
    if isinstance(e, errors.FreshResetAuthorisationForbiddenError):
        return _("Telegram only allows this once this session is at least 24 hours old.")
    if isinstance(e, errors.RPCError):
        return _("Telegram error: {error}").format(error=e.message or type(e).__name__)
    if isinstance(e, ConnectionError):
        return _("No connection to Telegram.")
    return f"{type(e).__name__}: {e}"


ONLINE_GRACE = 60      # "online" = online now or in the last 60 seconds


def online_until(status, me=False):
    """Until when (epoch) someone counts as online: as long as Telegram reports 'online' (until
    expires), then ONLINE_GRACE more seconds after last seen. 0 = not online."""
    if me:
        return float("inf")
    if isinstance(status, types.UserStatusOnline):
        return max(status.expires.timestamp(), time.time() + ONLINE_GRACE)
    if isinstance(status, types.UserStatusOffline):
        return status.was_online.timestamp() + ONLINE_GRACE
    return 0


def status_text(status, bot=False, short=False):
    """"last seen at 14:05", "online", …; short=True gives "at 14:05" / "online now"
    (for the header, where the label already says "Last seen")."""
    if bot:
        return _("bot")
    T = types
    if isinstance(status, T.UserStatusOnline):
        return _("online now") if short else _("online")
    if isinstance(status, T.UserStatusOffline):
        d = status.was_online.astimezone()
        today = dt.date.today()
        if d.date() == today:
            when = _("at {time}").format(time=f"{d:%H:%M}")
        elif d.date() == today - dt.timedelta(days=1):
            when = _("yesterday at {time}").format(time=f"{d:%H:%M}")
        else:
            when = _("on {date}").format(date=f"{d:%d/%m/%Y}")
        return when if short else _("last seen {when}").format(when=when)
    if isinstance(status, T.UserStatusRecently):
        return _("seen recently")
    if isinstance(status, T.UserStatusLastWeek):
        return _("seen this week")
    if isinstance(status, T.UserStatusLastMonth):
        return _("seen this month")
    return _("seen a long time ago")


class TelegramBackend(MoreMixin, GroupsMixin, ExtrasMixin):
    is_demo = False

    def __init__(self, ui, api_id, api_hash, session=SESSION):
        self.ui = ui
        self.session = session   # path without .session; one per account
        self.api_id, self.api_hash = int(api_id), api_hash
        self.loop = asyncio.new_event_loop()
        self.thread = threading.Thread(target=self._run, name="telethon", daemon=True)
        self.client = None
        self.me = None
        self.my_name = "ik"
        self.chats = {}          # chat_id -> ChatInfo
        self.entities = {}       # chat_id -> InputPeer
        self.raw = {}            # (chat_id, msg_id) -> telethon Message
        self.open = set()        # chat_ids with an open tab
        self.downloads = {}      # (chat_id, msg_id) -> asyncio.Task
        self.names = {}          # peer_id -> display name (for "who reacted")
        self.verbose_downloads = set()
        self.dl_started = set()   # downloads that are really running (no longer queued)
        self.sem = None
        self.photos = {}          # chat_id -> (photo_id, dc_id) of the profile photo
        self.avatar_sem = None    # don't download too many profile photos at once
        self.polls = {}           # poll id -> (chat_id, msg_id): update votes live
        self.picker_docs = {}     # stickers/GIFs from the picker: key -> Document

    # ------------------------------------------------------------------ infra
    def _run(self):
        asyncio.set_event_loop(self.loop)
        self.loop.run_forever()

    def _ui(self, name, *args):
        wx.CallAfter(lambda: getattr(self.ui, name)(*args))

    def _submit(self, coro, cb=None, err=None):
        fut = asyncio.run_coroutine_threadsafe(coro, self.loop)

        def done(f):
            try:
                res = f.result()
            except Exception as e:      # noqa: BLE001 - report everything back to the user
                if not isinstance(e, errors.RPCError):     # Telegram errors are in the app already
                    traceback.print_exc()
                msg = describe(e)
                wx.CallAfter(err or self.ui.on_error, msg)
                return
            if cb:
                wx.CallAfter(cb, res)
        fut.add_done_callback(done)
        return fut

    async def _prompt(self, kind, text):
        fut = self.loop.create_future()

        def ask():
            val = self.ui.prompt(kind, text)
            self.loop.call_soon_threadsafe(lambda: fut.done() or fut.set_result(val))
        wx.CallAfter(ask)
        return await fut

    async def _entity(self, chat_id):
        ent = self.entities.get(chat_id)
        if ent is None:
            ent = await self.client.get_input_entity(chat_id)
            self.entities[chat_id] = ent
        return ent

    # ------------------------------------------------------------- starting
    def start(self):
        self.thread.start()
        self._submit(self._main())

    def shutdown(self):
        if self.client is None:
            self.loop.call_soon_threadsafe(self.loop.stop)
            return

        async def disconnect():          # must be called inside the Telethon loop
            await self.client.disconnect()
        fut = asyncio.run_coroutine_threadsafe(disconnect(), self.loop)
        try:
            fut.result(timeout=2)        # write the session away properly, but don't wait forever
        except Exception:
            pass
        self.loop.call_soon_threadsafe(self.loop.stop)

    async def _main(self):
        self.sem = asyncio.Semaphore(3)
        self.dl_sem = asyncio.Semaphore(2)     # at most 2 automatic downloads at a time
        self.click_sem = asyncio.Semaphore(3)  # clicked files: their own, faster queue
        self.client = TelegramClient(self.session, self.api_id, self.api_hash,
                                     device_model=f"{APP} (wxPython)", app_version=VERSION,
                                     system_version="Windows", flood_sleep_threshold=30)
        self._ui("on_state", _("Connecting to Telegram…"), False)
        await self.client.connect()
        if not await self.client.is_user_authorized():
            self._ui("on_state", _("Logging in…"), False)
            if not await self._login():
                self._ui("on_state", _("Not logged in. Choose MultiZilla › Accounts… to try again."), False)
                return
        self.me = await self.client.get_me()
        self.my_name = utils.get_display_name(self.me) or _("me")
        self._register_handlers()
        try:
            from telethon.crypto import aes as _aes
            if getattr(_aes, "cryptg", None) is None:
                self._ui("on_error", _("Note: 'cryptg' is not installed. Downloads are then ~1000x slower "
                                       "and the app freezes while downloading. Install: pip install cryptg"))
        except Exception:
            pass
        dialogs = await self._load_dialogs()
        self._ui("on_ready", self.my_name, self.me.username, self.me.id, dialogs)
        self.loop.create_task(self._heartbeat())

    async def _login(self):
        c = self.client
        while True:
            phone = await self._prompt("phone", _("Your phone number, in international format (e.g. +32470123456):"))
            if not phone:
                return False
            try:
                sent = await c.send_code_request(phone.strip())
                break
            except errors.PhoneNumberInvalidError:
                self._ui("on_error", _("Invalid phone number."))
            except errors.FloodWaitError as e:
                self._ui("on_error", describe(e))
                return False
        in_app = isinstance(sent.type, types.auth.SentCodeTypeApp)
        for _try in range(5):
            code = await self._prompt("code", _("Telegram sent you a code in the Telegram app.\nEnter the code:") if in_app
                                      else _("Telegram sent you a code by text message.\nEnter the code:"))
            if not code:
                return False
            try:
                await c.sign_in(phone=phone.strip(), code=code.strip().replace(" ", ""))
                return True
            except errors.SessionPasswordNeededError:
                for _try2 in range(5):
                    pw = await self._prompt("password", _("Two-step verification is on.\nYour Telegram password:"))
                    if not pw:
                        return False
                    try:
                        await c.sign_in(password=pw)
                        return True
                    except errors.PasswordHashInvalidError:
                        self._ui("on_error", _("Wrong password."))
                return False
            except errors.PhoneCodeInvalidError:
                self._ui("on_error", _("Invalid code, try again."))
            except errors.PhoneCodeExpiredError:
                self._ui("on_error", _("The code has expired. Start again via MultiZilla › Accounts…."))
                return False
        return False

    async def _heartbeat(self):
        while True:
            await asyncio.sleep(20)
            if not self.client.is_connected():
                self._ui("on_state", _("connection lost, reconnecting…"), False)
                continue
            try:
                t0 = time.perf_counter()
                await self.client(functions.PingRequest(ping_id=random.getrandbits(63)))
                lag = time.perf_counter() - t0
                self._ui("on_state", _("connected · lag {seconds} s").format(seconds=fmt_number(lag, 2)), True, False)
            except Exception:
                self._ui("on_state", _("connection is struggling…"), False)

    async def _load_dialogs(self):
        out = []
        async for d in self.client.iter_dialogs(limit=400):
            info = self._chatinfo(d.entity, d)
            self.entities[info.id] = d.input_entity
            out.append(info)
        return out

    def _chatinfo(self, entity, d=None):
        T = types
        cid = utils.get_peer_id(entity)
        old = self.chats.get(cid)
        if isinstance(entity, T.User):
            typ = "private"
            title = _("Saved Messages") if entity.is_self else (utils.get_display_name(entity) or _("Deleted account"))
            can_send = not entity.deleted
        elif isinstance(entity, T.Chat):
            typ, title = "group", entity.title
            can_send = not (entity.left or entity.deactivated or getattr(entity, "migrated_to", None))
        elif isinstance(entity, T.Channel):
            title = entity.title
            if entity.broadcast:
                typ = "channel"
                can_send = bool(entity.creator or (entity.admin_rights and entity.admin_rights.post_messages))
            else:
                typ = "supergroup"
                banned = entity.default_banned_rights
                can_send = not entity.left and not (banned and banned.send_messages and not entity.admin_rights)
        else:
            typ, title, can_send = "group", utils.get_display_name(entity) or "?", False
        info = ChatInfo(cid, title, typ, can_send=can_send,
                        username=getattr(entity, "username", None),
                        bot=bool(getattr(entity, "bot", False)),
                        user_id=entity.id if isinstance(entity, T.User) else None)
        info.left = bool(getattr(entity, "left", False))
        info.forum = bool(getattr(entity, "forum", False))
        if d is not None:
            info.unread, info.mentions = d.unread_count, d.unread_mentions_count
            info.read_outbox_max_id = d.dialog.read_outbox_max_id
            info.archived = d.folder_id == 1
            info.pinned = d.pinned and not info.archived    # pinned inside the archive doesn't count here
            if d.date:
                info.rank = d.date.timestamp()          # latest activity
            mute = getattr(d.dialog.notify_settings, "mute_until", None)
            info.muted = bool(mute and mute > dt.datetime.now(dt.timezone.utc))
            if d.message is not None:
                info.last = " ".join((d.message.message or "").split())[:80]
            draft = getattr(d, "draft", None)
            info.draft = (getattr(draft, "text", "") or "") if draft is not None else ""
        elif old is not None:
            info.unread, info.read_outbox_max_id = old.unread, old.read_outbox_max_id
            info.pinned, info.muted, info.last = old.pinned, old.muted, old.last
            info.archived, info.draft = old.archived, old.draft
        if isinstance(entity, T.User):
            info.contact = bool(getattr(entity, "contact", False))
            info.online_until = online_until(entity.status, entity.is_self)
            info.online = info.online_until > time.time()
            info.phone = entity.phone or None
        photo = getattr(entity, "photo", None)
        if isinstance(photo, (T.UserProfilePhoto, T.ChatPhoto)) and not getattr(entity, "is_self", False):
            info.photo_id = photo.photo_id
            self.photos[cid] = (photo.photo_id, photo.dc_id)
        self.chats[cid] = info
        return info

    # ------------------------------------------------------------ converting
    def _remember(self, ent):
        if ent is not None and getattr(ent, "id", None):
            self.names[utils.get_peer_id(ent)] = utils.get_display_name(ent)

    async def _resolve_reactors(self, msgs):
        """Look up the names of who reacted, if we don't know them yet."""
        for m in msgs:
            rr = getattr(getattr(m, "reactions", None), "recent_reactions", None) or []
            for pr in rr:
                pid = utils.get_peer_id(pr.peer_id)
                if pid not in self.names and not pr.my:
                    try:
                        self._remember(await self.client.get_entity(pr.peer_id))
                    except Exception:
                        self.names[pid] = None

    def _nick(self, m, chat_id):
        if m.out:
            return self.my_name
        if getattr(m, "post", False):
            return m.post_author or self.chats.get(chat_id, ChatInfo(0, _("channel"), "channel")).title
        s = m.sender
        if s is not None:
            return utils.get_display_name(s) or _("Deleted account")
        return "?"

    def _service(self, m, chat_id):
        T = types
        a = m.action
        actor = self._nick(m, chat_id) if (m.sender or m.out) else _("Someone")
        names = ", ".join(utils.get_display_name(u) for u in (m.action_entities or []) if u) or _("someone")
        if isinstance(a, T.MessageActionChatAddUser):
            if a.users == [m.sender_id]:
                return "join", actor, _("joined")
            return "join", names, _("was added by {name}").format(name=actor)
        if isinstance(a, (T.MessageActionChatJoinedByLink, T.MessageActionChatJoinedByRequest)):
            return "join", actor, _("joined via an invite link")
        if isinstance(a, T.MessageActionChatDeleteUser):
            if a.user_id == m.sender_id:
                return "part", actor, _("left the group")
            return "part", names, _("was removed by {name}").format(name=actor)
        texts = {
            T.MessageActionChatEditTitle: lambda: _("changed the name to “{title}”").format(title=a.title),
            T.MessageActionChatEditPhoto: lambda: _("changed the group photo"),
            T.MessageActionChatDeletePhoto: lambda: _("removed the group photo"),
            T.MessageActionPinMessage: lambda: _("pinned a message"),
            T.MessageActionChatCreate: lambda: _("created the group “{title}”").format(title=a.title),
            T.MessageActionChannelCreate: lambda: _("created “{title}”").format(title=a.title),
            T.MessageActionHistoryClear: lambda: _("cleared the history"),
            T.MessageActionScreenshotTaken: lambda: _("took a screenshot"),
            T.MessageActionChatMigrateTo: lambda: _("converted the group to a supergroup"),
            T.MessageActionPhoneCall: lambda: (_("called ({duration})").format(duration=duration_str(a.duration))
                                               if a.duration else _("called (missed)")),
            T.MessageActionGroupCall: lambda: (_("started a video chat") if not a.duration else
                                               _("video chat ended ({duration})").format(duration=duration_str(a.duration))),
            T.MessageActionContactSignUp: lambda: _("joined Telegram"),
            T.MessageActionCustomAction: lambda: a.message,
        }
        fn = texts.get(type(a))
        return "service", actor, fn() if fn else type(a).__name__.replace("MessageAction", "").lower()

    def _paths(self, chat_id, msg_id):
        base = f"{abs(chat_id)}_{msg_id}"
        return os.path.join(CACHEDIR, f"t2_{base}"), os.path.join(FILESDIR, base)   # t2: large, no overlay

    def _media_of(self, m, chat_id):
        """Returns (Media, job); job describes what still has to be downloaded."""
        T = types
        f = m.file
        thumb_base, _full = self._paths(chat_id, m.id)
        md, job = None, None

        if m.photo:
            sizes = [s for s in m.photo.sizes if getattr(s, "w", None)]
            big = max(sizes, key=lambda s: s.w * s.h) if sizes else None
            md = Media("photo", _("Photo"))
            md.w, md.h = fit(big.w, big.h) if big else fit(None, None)
            md.thumb_target = thumb_base + ".jpg"
            job = "photo"
        elif m.sticker:
            attrs = m.document.attributes
            alt = next((a.alt for a in attrs if isinstance(a, T.DocumentAttributeSticker)), "")
            dims = next(((a.w, a.h) for a in attrs if isinstance(a, (T.DocumentAttributeImageSize, T.DocumentAttributeVideo))), (512, 512))
            md = Media("sticker", (_("Sticker") + " " + alt).strip())
            md.w, md.h = fit(*dims, STICKER, STICKER)
            md.thumb_target = os.path.join(CACHEDIR, f"stk2_{m.document.id}.png")
            job = "sticker" if f.mime_type == "image/webp" else ("thumb" if m.document.thumbs else None)
        elif m.voice:
            wf = next((a.waveform for a in m.document.attributes
                       if isinstance(a, T.DocumentAttributeAudio) and a.waveform), None)
            md = Media("voice", _("Voice message"), duration=f.duration, size=f.size,
                       waveform=utils.decode_waveform(wf) if wf else None)
        elif m.video_note:
            md = Media("videonote", _("Video message · {duration}").format(duration=duration_str(f.duration)), duration=f.duration, size=f.size)
            md.thumb_target = thumb_base + ".png"
            job = "thumb" if m.document.thumbs else None
        elif m.gif:
            md = Media("gif", "GIF", size=f.size)
            md.thumb_target = thumb_base + ".jpg"
            job = "thumb" if m.document.thumbs else None
        elif m.video:
            md = Media("video", _("Video · {duration} · {size}").format(duration=duration_str(f.duration), size=size_str(f.size)), duration=f.duration, size=f.size)
            md.thumb_target = thumb_base + ".jpg"
            job = "thumb" if m.document.thumbs else None
        elif m.audio:
            title = " – ".join(x for x in (f.performer, f.title) if x) or f.name or _("Audio")
            md = Media("audio", title, duration=f.duration, size=f.size)
        elif m.document:
            name = f.name or _("file")
            mime = f.mime_type or ""
            if mime in ("image/jpeg", "image/png", "image/gif", "image/webp", "image/bmp") and (f.size or 0) < 15_000_000:
                md = Media("photo", name, size=f.size)
                md.w, md.h = fit(None, None)
                md.thumb_target = thumb_base + ".png"
                job = "photo"
            else:
                md = Media("file", name, size=f.size)
        elif m.geo:
            g = m.geo
            title = getattr(m.media, "title", None)
            md = Media("location", title or _("Location {lat}, {long}").format(lat=f"{g.lat:.5f}", long=f"{g.long:.5f}"),
                       url=f"https://www.openstreetmap.org/?mlat={g.lat}&mlon={g.long}#map=16/{g.lat}/{g.long}")
        elif m.poll:
            p = m.poll.poll
            q = getattr(p.question, "text", p.question)
            votes = {}
            if m.poll.results and m.poll.results.results:
                votes = {r.option: (r.voters or 0) for r in m.poll.results.results}
            ans = " · ".join(f"{getattr(a.text, 'text', a.text)} ({votes.get(a.option, 0)})" for a in p.answers)
            md = Media("poll", _("Poll · {question}: {answers}").format(question=q, answers=ans), poll=poll_data(m.poll))
            self.polls[p.id] = (chat_id, m.id)
        elif m.contact:
            c = m.contact
            md = Media("contact", _("Contact · {name} · {phone}").format(
                name=f"{c.first_name} {c.last_name or ''}".strip(), phone=c.phone_number))
        elif m.web_preview:
            wp = m.web_preview
            label = " — ".join(x for x in (wp.site_name, wp.title) if x)
            if label:
                md = Media("webpage", label, url=wp.url)
        elif m.dice:
            md = Media("dice", f"{m.dice.emoticon} {m.dice.value}")
        elif m.media is not None and not isinstance(m.media, (T.MessageMediaEmpty, T.MessageMediaWebPage)):
            md = Media("other", type(m.media).__name__.replace("MessageMedia", ""))

        if md is not None:
            target = getattr(md, "thumb_target", None)
            if target and os.path.exists(target):
                md.thumb = target
                try:
                    with Image.open(target) as im:
                        md.w, md.h = im.size
                except Exception:
                    md.thumb = None
                if md.thumb:
                    job = None
            if md.path is None:
                md.path = self._downloaded(chat_id, m.id)     # already fully downloaded earlier
        return md, job

    def _convert(self, m, chat_id, replies=None):
        replies = replies or {}
        date = m.date.astimezone() if m.date else None
        if isinstance(m, types.MessageService):
            kind, nick, text = self._service(m, chat_id)
            return Msg(id=m.id, chat_id=chat_id, date=date, nick=nick, kind=kind, sender_id=m.sender_id,
                       html_text=htmlmod.escape(text), plain=f"{nick} {text}"), None

        text = m.message or ""
        body = tg_html.unparse(text, m.entities or []).replace("\n", "<br>") if text else ""
        reply = None
        rid = m.reply_to_msg_id
        if rid:
            r = replies.get(rid)
            if r is not None:
                snippet = " ".join((r.message or "").split()) or (self._media_of(r, chat_id)[0] or Media("", _("message"))).label
                reply = (self._nick(r, chat_id), snippet[:60] + ("…" if len(snippet) > 60 else ""), rid)
            else:
                reply = ("…", _("earlier message"), rid)
        media, job = self._media_of(m, chat_id)
        reactions = []
        if m.reactions and m.reactions.results:
            who = {}
            for pr in (m.reactions.recent_reactions or []):
                emo = getattr(pr.reaction, "emoticon", None) or "★"
                name = self.my_name if pr.my else self.names.get(utils.get_peer_id(pr.peer_id))
                if name:
                    who.setdefault(emo, []).append(name)
            for rc in m.reactions.results:
                emo = getattr(rc.reaction, "emoticon", None) or "★"
                reactions.append((emo, rc.count, rc.chosen_order is not None, who.get(emo, [])))
        fwd = None
        if m.fwd_from:
            f = m.forward
            ent = f.sender or f.chat
            fwd = utils.get_display_name(ent) if ent else (f.from_name or _("hidden sender"))
        info = self.chats.get(chat_id)
        status = None
        if m.out:
            status = "read" if info and m.id <= info.read_outbox_max_id else "sent"
            if info and info.type == "channel":
                status = None
        msg = Msg(id=m.id, chat_id=chat_id, date=date, nick=self._nick(m, chat_id), html_text=body,
                  plain=text, sender_id=m.sender_id, out=bool(m.out),
                  mentioned=bool(m.mentioned) and not m.out, reply=reply, media=media,
                  reactions=reactions, edited=bool(m.edit_date and not m.edit_hide),
                  views=m.views if info and info.type == "channel" else None, fwd=fwd, status=status,
                  grouped_id=m.grouped_id, links=self._links_of(m),
                  pinned=bool(getattr(m, "pinned", False)), buttons=buttons_of(m),
                  comments=(m.replies.replies if m.replies and m.replies.comments else None),
                  thread_id=(getattr(m.reply_to, "reply_to_top_id", None)
                             or getattr(m.reply_to, "reply_to_msg_id", None)) if m.reply_to else None)
        self.raw[(chat_id, m.id)] = m
        return msg, job

    @staticmethod
    def _links_of(m):
        out = []
        try:
            for ent, text in m.get_entities_text():
                if isinstance(ent, types.MessageEntityTextUrl):
                    out.append(ent.url)
                elif isinstance(ent, types.MessageEntityUrl):
                    out.append(text if "://" in text else "https://" + text)
        except Exception:
            pass
        wp = m.web_preview
        if wp is not None and getattr(wp, "url", None) and wp.url not in out:
            out.append(wp.url)
        return out

    async def _convert_many(self, ent, chat_id, msgs, auto=True):
        replies = {m.id: m for m in msgs}
        need = {m.reply_to_msg_id for m in msgs if getattr(m, "reply_to_msg_id", None)} - set(replies)
        if need:
            try:
                for r in await self.client.get_messages(ent, ids=list(need)):
                    if r:
                        replies[r.id] = r
            except Exception:
                pass
        for m in msgs:
            self._remember(getattr(m, "sender", None))
        await self._resolve_reactors(msgs)
        out = []
        for m in msgs:
            msg, job = self._convert(m, chat_id, replies)
            out.append(msg)
            if job:
                self.loop.create_task(self._fetch_media(m, chat_id, msg.media, job))
            if auto:
                self._auto_download(m, chat_id, msg.media)
        return out

    async def _fetch_media(self, m, chat_id, md, job, local=None):
        target = md.thumb_target
        async with self.sem:
            try:
                upd = {}
                if job == "photo":
                    full_dir = self._paths(chat_id, m.id)[1]
                    os.makedirs(full_dir, exist_ok=True)
                    ext = ".jpg" if m.photo else (os.path.splitext(m.file.name or "")[1] or m.file.ext or ".img")
                    full = os.path.join(full_dir, f"foto{ext}")
                    if local and os.path.exists(local):
                        full = local
                    elif not os.path.exists(full):
                        await self.client.download_media(m, file=full)
                    w, h = await self.loop.run_in_executor(None, make_thumb, full, target)
                    upd = dict(thumb=target, w=w, h=h, path=full)
                elif job == "sticker":
                    src = os.path.join(CACHEDIR, f"stk_{m.document.id}.webp")
                    if not os.path.exists(src):
                        await self.client.download_media(m, file=src)
                    w, h = await self.loop.run_in_executor(None, make_thumb, src, target, STICKER, STICKER)
                    upd = dict(thumb=target, w=w, h=h)
                elif job == "thumb":
                    src = target + ".src"
                    got = await self.client.download_media(m, file=src, thumb=-1)
                    if not got:
                        return
                    # play button, duration and round mask are drawn at display size (render.py)
                    size = (STICKER, STICKER) if md.kind == "sticker" else (MAX_W, MAX_H)
                    w, h = await self.loop.run_in_executor(None, make_thumb, got, target, *size)
                    try:
                        os.remove(got)
                    except OSError:
                        pass
                    upd = dict(thumb=target, w=w, h=h)
                if upd:
                    self._ui("on_media", chat_id, m.id, upd)
            except Exception:
                traceback.print_exc()

    # -------------------------------------------------------- events
    def _register_handlers(self):
        c = self.client

        @c.on(events.NewMessage)
        async def _new(ev):
            await self._incoming(ev, edited=False)

        @c.on(events.MessageEdited)
        async def _edit(ev):
            await self._incoming(ev, edited=True)

        @c.on(events.MessageDeleted)
        async def _deleted(ev):
            self._ui("on_delete", ev.chat_id, list(ev.deleted_ids))

        @c.on(events.MessageRead(inbox=False))
        async def _read_out(ev):
            info = self.chats.get(ev.chat_id)
            if info:
                info.read_outbox_max_id = max(info.read_outbox_max_id, ev.max_id)
            self._ui("on_read_outbox", ev.chat_id, ev.max_id)

        @c.on(events.MessageRead(inbox=True))
        async def _read_in(ev):
            still = getattr(ev.original_update, "still_unread_count", None)   # Telegram's own count
            self._ui("on_read_inbox", ev.chat_id, ev.max_id, still)

        @c.on(events.ChatAction)
        async def _action(ev):
            m = ev.action_message
            if m is None:
                return
            try:
                await m.get_sender()
                chat = await ev.get_chat()
            except Exception:
                chat = None
            info = self.chats.get(ev.chat_id) or (self._chatinfo(chat) if chat else None)
            if info:
                msg, _job = self._convert(m, ev.chat_id)
                self._ui("on_message", info, msg)

        @c.on(events.UserUpdate)
        async def _user(ev):
            status = getattr(ev, "status", None)
            if status is not None:
                seen = status.was_online.timestamp() if isinstance(status, types.UserStatusOffline) else None
                self._ui("on_user_status", ev.user_id, online_until(status), seen)
            action = getattr(ev, "action", None)
            if action is None or isinstance(action, types.SendMessageCancelAction):
                return
            verb = ("audio" if ev.recording else "file" if ev.uploading
                    else "video" if ev.round or ev.video else "typing")     # see frame_backend.TYPING
            try:
                user = await ev.get_user()
                name = utils.get_display_name(user)
            except Exception:
                name = _("Someone")
            if ev.chat_id is not None:
                self._ui("on_typing", ev.chat_id, name, verb)

        @c.on(events.Raw(types.UpdateDialogPinned))
        async def _pinned(upd):                     # (un)pinned on another device
            peer = getattr(upd.peer, "peer", None)
            if peer is not None and not upd.folder_id:
                self._ui("on_pinned", utils.get_peer_id(peer), bool(upd.pinned))   # the UI adjusts it

        @c.on(events.Raw(types.UpdateFolderPeers))
        async def _folders(upd):                    # (un)archived, here, elsewhere or by Telegram itself
            for fp in upd.folder_peers:
                self._ui("on_archived", utils.get_peer_id(fp.peer), fp.folder_id == 1)

        self._register_more_handlers()
        self._register_groups_handlers()

        @c.on(events.Raw(types.UpdateMessageReactions))
        async def _reactions(upd):
            chat_id = utils.get_peer_id(upd.peer)
            if chat_id in self.open:
                await self._refetch(chat_id, upd.msg_id)

    async def _incoming(self, ev, edited):
        m = ev.message
        chat_id = ev.chat_id
        try:
            await ev.get_sender()
            chat = await ev.get_chat()
        except Exception:
            chat = None
        info = self.chats.get(chat_id) or (self._chatinfo(chat) if chat else None)
        if info is None:
            return
        replies = {}
        if m.reply_to_msg_id:
            try:
                r = await m.get_reply_message()
                if r:
                    replies[r.id] = r
            except Exception:
                pass
        msg, job = self._convert(m, chat_id, replies)
        if not edited:
            info.last = " ".join((m.message or "").split())[:80]
        self._ui("on_edit" if edited else "on_message", *((chat_id, msg) if edited else (info, msg)))
        if job:
            self.loop.create_task(self._fetch_media(m, chat_id, msg.media, job))
        if not edited:
            self._auto_download(m, chat_id, msg.media)

    async def _refetch(self, chat_id, msg_id):
        ent = await self._entity(chat_id)
        m = await self.client.get_messages(ent, ids=msg_id)
        if m:
            msgs = await self._convert_many(ent, chat_id, [m])
            self._ui("on_edit", chat_id, msgs[0])

    # ------------------------------------------------------ public actions
    def open_chat(self, chat_id, cb):
        self.open.add(chat_id)
        self._submit(self._open_chat(chat_id), cb)

    async def _open_chat(self, chat_id):
        ent = await self._entity(chat_id)
        info = self.chats.get(chat_id) or self._chatinfo(await self.client.get_entity(ent))
        raw = await self.client.get_messages(ent, limit=PAGE)
        msgs = await self._convert_many(ent, chat_id, list(reversed(raw)))
        self.loop.create_task(self._safe(self._header(chat_id, ent)))
        self.loop.create_task(self._safe(self._members(chat_id, ent)))
        return info, msgs, len(raw) >= PAGE

    def close_chat(self, chat_id):
        self.open.discard(chat_id)

    async def _safe(self, coro):
        try:
            await coro
        except Exception:
            traceback.print_exc()

    def load_older(self, chat_id, before_id, cb, thread=None):
        if thread:
            self.load_thread_older(chat_id, thread, before_id, cb)
            return

        async def go():
            ent = await self._entity(chat_id)
            raw = await self.client.get_messages(ent, limit=PAGE, max_id=before_id)
            return await self._convert_many(ent, chat_id, list(reversed(raw))), len(raw) >= PAGE
        self._submit(go(), lambda r: cb(*r))

    def search(self, chat_id, query, cb, limit=200):
        """Search the whole history of a chat, on Telegram's server (as in the
        official app: by words and word beginnings). Returns [(id, date, sender, text)], newest first."""
        async def go():
            ent = await self._entity(chat_id)
            out = []
            for m in await self.client.get_messages(ent, search=query, limit=limit):
                if not isinstance(m, types.Message):
                    continue
                self._remember(getattr(m, "sender", None))
                text = m.message or (m.file.name if m.file and m.file.name else "")
                out.append((m.id, m.date.astimezone(), self._nick(m, chat_id), text))
            return out
        self._submit(go(), cb)

    def export_history(self, chat_id, progress, cb):
        """Full history for 'Save conversation', oldest first, as light rows
        (date, kind, sender, text, media, forwarded from); without downloading anything."""
        async def go():
            ent = await self._entity(chat_id)
            rows = []
            async for m in self.client.iter_messages(ent, reverse=True):
                date = m.date.astimezone()
                if isinstance(m, types.MessageService):
                    kind, nick, text = self._service(m, chat_id)
                    rows.append((date, kind, nick, f"{nick} {text}", "", ""))
                else:
                    self._remember(getattr(m, "sender", None))
                    fwd = ""
                    if m.fwd_from:
                        f = m.forward
                        src = f.sender or f.chat
                        fwd = utils.get_display_name(src) if src else (f.from_name or _("hidden sender"))
                    md = self._media_label(m)
                    rows.append((date, "msg", self._nick(m, chat_id), m.message or "", md, fwd))
                if len(rows) % 500 == 0:
                    wx.CallAfter(progress, len(rows))
            return rows
        self._submit(go(), cb)

    @staticmethod
    def _media_label(m):
        """Short description of attachments for the text export (without opening files)."""
        f = m.file
        if m.photo:
            return _("Photo")
        if m.sticker:
            return _("Sticker")
        if m.voice:
            return _("Voice message · {duration}").format(duration=duration_str(f.duration))
        if m.video_note:
            return _("Video message")
        if m.gif:
            return "GIF"
        if m.video:
            return _("Video · {duration}").format(duration=duration_str(f.duration))
        if m.audio:
            return " – ".join(x for x in (f.performer, f.title) if x) or f.name or _("Audio")
        if m.document:
            return _("File: {name}").format(name=f.name or _("file"))
        if m.geo:
            return _("Location {lat}, {long}").format(lat=f"{m.geo.lat:.5f}", long=f"{m.geo.long:.5f}")
        if m.poll:
            q = m.poll.poll.question
            return _("Poll: {question}").format(question=getattr(q, 'text', q))
        if m.contact:
            c = m.contact
            return _("Contact: {name} {phone}").format(name=f"{c.first_name} {c.last_name or ''}".strip(),
                                                      phone=c.phone_number)
        return ""

    def load_range(self, chat_id, before_id, down_to_id, cb, cap=5000):
        """All messages between down_to_id (included) and before_id (not included): to jump
        to an old search result without a gap in the loaded history."""
        async def go():
            ent = await self._entity(chat_id)
            raw = await self.client.get_messages(ent, limit=cap, max_id=before_id, min_id=max(0, down_to_id - 1))
            more = await self.client.get_messages(ent, limit=1, max_id=min((m.id for m in raw), default=before_id))
            msgs = await self._convert_many(ent, chat_id, list(reversed(raw)), auto=False)
            return msgs, bool(more), len(raw) >= cap
        self._submit(go(), lambda r: cb(*r))

    async def _header(self, chat_id, ent):
        """Header. People: last seen, username, phone.
        Groups/channels: members, online, admins, created on, link."""
        F, T = functions, types
        info = self.chats[chat_id]
        entity = await self.client.get_entity(ent)
        if isinstance(entity, T.User):
            line = [(_("Last seen"), status_text(entity.status, entity.bot, short=True)),
                    (_("Username"), "@" + entity.username if entity.username else "–"),
                    (_("Phone"), "+" + entity.phone if entity.phone else _("hidden"))]
            if not entity.is_self:
                try:
                    full = (await self.client(F.users.GetFullUserRequest(ent))).full_user
                    info.blocked = bool(full.blocked)
                    if full.about:
                        line.append((_("Bio"), " ".join(full.about.split())))
                    if full.common_chats_count:
                        line.append((_("Together in"), f"common:{chat_id}:{full.common_chats_count}"))
                except Exception:
                    pass
            pin = await self._pinned_line(ent, chat_id)
            self._ui("on_header", chat_id, [line] + ([[pin]] if pin else []))
            return

        online = admins = None
        if isinstance(entity, T.Channel):
            fc = (await self.client(F.channels.GetFullChannelRequest(ent))).full_chat
            count = fc.participants_count or 0
            online = getattr(fc, "online_count", None)
            admins = getattr(fc, "admins_count", None)
        else:
            fc = (await self.client(F.messages.GetFullChatRequest(entity.id))).full_chat
            parts = getattr(fc.participants, "participants", None)
            count = len(parts) if parts is not None else (entity.participants_count or 0)
            if parts is not None:
                admins = sum(isinstance(p, (T.ChatParticipantAdmin, T.ChatParticipantCreator)) for p in parts)

        # creation date: the chat's first (service) message; otherwise the entity's date
        created = None
        try:
            first = await self.client.get_messages(ent, ids=1)
            if first is not None and first.date:
                created = first.date
        except Exception:
            pass
        if created is None and isinstance(entity, T.Chat):
            created = entity.date

        line = [(_("Subscribers") if info.type == "channel" else _("Members"), fmt_int(count))]
        if online:
            line.append((_("Online"), fmt_int(online)))
        if admins:
            line.append((_("Admins"), str(admins)))
        if created:
            line.append((_("Created on"), created.astimezone().strftime("%d/%m/%Y")))
        if info.username:
            line.append((_("Link"), f"https://t.me/{info.username}"))
        if getattr(entity, "forum", False):
            line.append((_("Forum"), f"topics:{chat_id}"))
        lines = [line]
        pin = await self._pinned_line(ent, chat_id)
        if pin:
            lines.append([pin])
        about = (getattr(fc, "about", "") or "").strip()
        if about:
            lines.append([(_("Description"), " ".join(about.split())[:300])])
        self._ui("on_header", chat_id, lines)

        ar = getattr(fc, "available_reactions", None)
        if isinstance(ar, T.ChatReactionsSome):
            allowed = [r.emoticon for r in ar.reactions if isinstance(r, T.ReactionEmoji)]
        elif isinstance(ar, T.ChatReactionsNone):
            allowed = []
        else:
            allowed = None          # all default reactions
        self._ui("on_reactions", chat_id, allowed)

    async def _members(self, chat_id, ent):
        T = types
        info = self.chats[chat_id]
        if info.type == "private":
            u = await self.client.get_entity(ent)
            users = [u] if u.id == self.me.id else [u, self.me]
        else:
            try:
                if info.type == "channel":
                    users = await self.client.get_participants(ent, filter=T.ChannelParticipantsAdmins)
                else:
                    users = await self.client.get_participants(ent, limit=500)
            except Exception:
                users = []
        members = []
        for u in users:
            p = getattr(u, "participant", None)
            if isinstance(p, (T.ChannelParticipantCreator, T.ChatParticipantCreator)):
                role = "owner"
            elif isinstance(p, (T.ChannelParticipantAdmin, T.ChatParticipantAdmin)):
                role = "admin"
            elif getattr(u, "bot", False):
                role = "bot"
            else:
                role = "member"
            until = online_until(getattr(u, "status", None), u.is_self)
            mem = Member(utils.get_display_name(u) or _("Deleted account"), role, until > time.time(), u.id, u.is_self)
            mem.online_until = until
            members.append(mem)
        self._ui("on_members", chat_id, members)

    def send_text(self, chat_id, text, reply_to, cb, err, silent=False, schedule=None):
        """silent: without a notification for the recipient. schedule: datetime → it is scheduled
        (cb then gets ("scheduled", date) instead of a message)."""
        async def go():
            ent = await self._entity(chat_id)
            m = await self.client.send_message(ent, text, reply_to=reply_to, silent=silent or None,
                                               schedule=schedule)
            if schedule is not None:
                return ("scheduled", when_text(schedule))
            self._ensure_reply(m, reply_to)
            return (await self._convert_many(ent, chat_id, [m]))[0]
        self._submit(go(), cb, err)

    @staticmethod
    def _ensure_reply(m, reply_to):
        """Telegram often answers a sent message (certainly in private chats) briefly
        (UpdateShortSentMessage); Telethon builds a message from that without reply_to.
        Then the quote block would disappear as soon as the confirmed message replaced the local one."""
        if reply_to and m is not None and not getattr(m, "reply_to", None):
            try:
                m.reply_to = types.MessageReplyHeader(reply_to_msg_id=reply_to)
            except Exception:
                pass

    def send_files(self, chat_id, paths, caption, reply_to, cb, err):
        async def go():
            ent = await self._entity(chat_id)
            last = [0.0]

            def progress(done, total):
                if time.monotonic() - last[0] > 0.3:
                    last[0] = time.monotonic()
                    self._ui("on_status", _("Uploading… {percent}%").format(percent=done * 100 // max(total, 1)))
            res = await self.client.send_file(ent, paths if len(paths) > 1 else paths[0],
                                              caption=caption or None, reply_to=reply_to,
                                              progress_callback=progress)
            sent = res if isinstance(res, list) else [res]
            out = []
            for m, local in zip(sent, paths):
                self._ensure_reply(m, reply_to)
                msg, job = self._convert(m, chat_id)
                out.append(msg)
                if job:
                    self.loop.create_task(self._fetch_media(m, chat_id, msg.media, job, local=local))
            self._ui("on_status", "")
            return out
        self._submit(go(), cb, err)

    def edit_text(self, chat_id, msg_id, text, cb):
        async def go():
            ent = await self._entity(chat_id)
            m = await self.client.edit_message(ent, msg_id, text)
            return (await self._convert_many(ent, chat_id, [m]))[0]
        self._submit(go(), cb)

    def delete(self, chat_id, ids, cb):
        async def go():
            await self.client.delete_messages(await self._entity(chat_id), ids, revoke=True)
            return ids
        self._submit(go(), cb)

    def react(self, chat_id, msg_id, emoji):
        async def go():
            ent = await self._entity(chat_id)
            reaction = [types.ReactionEmoji(emoticon=emoji)] if emoji else []
            await self.client(functions.messages.SendReactionRequest(peer=ent, msg_id=msg_id, reaction=reaction))
            await self._refetch(chat_id, msg_id)
        self._submit(go())

    def forward(self, from_chat, msg_ids, to_chat, cb):
        async def go():
            res = await self.client.forward_messages(await self._entity(to_chat), msg_ids, await self._entity(from_chat))
            res = res if isinstance(res, list) else [res]
            return to_chat, await self._convert_many(await self._entity(to_chat), to_chat, [m for m in res if m])
        self._submit(go(), lambda r: cb(*r))

    def mark_read(self, chat_id, max_id):
        async def go():
            await self.client.send_read_acknowledge(await self._entity(chat_id), max_id=max_id)
            info = self.chats.get(chat_id)
            if info:
                info.unread = 0
        self._submit(go(), err=lambda e: None)

    def typing(self, chat_id):
        async def go():
            await self.client(functions.messages.SetTypingRequest(
                peer=await self._entity(chat_id), action=types.SendMessageTypingAction()))
        self._submit(go(), err=lambda e: None)

    def _downloaded(self, chat_id, msg_id):
        """Path of a file that is already fully downloaded, or None."""
        folder = self._paths(chat_id, msg_id)[1]
        if os.path.isdir(folder):
            for x in os.listdir(folder):
                p = os.path.join(folder, x)
                if os.path.isfile(p):
                    return p
        return None

    def _download_task(self, chat_id, msg_id, m=None, verbose=True):
        """One download per message: whoever asks later waits for the same task."""
        key = (chat_id, msg_id)
        task = self.downloads.get(key)
        if task is not None and verbose and not task.done() and key not in self.dl_started:
            task.cancel()                     # still queued: a click gets priority
            task = None
        if task is None or task.done() and (task.cancelled() or task.exception() is not None):
            task = self.loop.create_task(self._download_file(chat_id, msg_id, m, priority=verbose))
            self.downloads[key] = task
        if verbose:
            self.verbose_downloads.add(key)
        return task

    async def _download_file(self, chat_id, msg_id, m=None, priority=False):
        done_path = self._downloaded(chat_id, msg_id)
        if done_path:
            return done_path
        m = m or self.raw.get((chat_id, msg_id))
        if m is None:
            m = await self.client.get_messages(await self._entity(chat_id), ids=msg_id)
        if m is None or m.media is None:
            raise RuntimeError(_("This message has no file (any more)."))
        _thumb, folder = self._paths(chat_id, msg_id)
        tmp = folder + ".partial"              # only moved to the real folder after a complete download
        os.makedirs(tmp, exist_ok=True)
        last = [0.0]
        key = (chat_id, msg_id)

        def progress(done, total):
            if key in self.verbose_downloads and time.monotonic() - last[0] > 0.25:
                last[0] = time.monotonic()
                self._ui("on_status", _("Downloading… {percent}% of {size}").format(percent=done * 100 // max(total, 1), size=size_str(total)))
                self._ui("on_download_progress", chat_id, msg_id, done, total)
        # automatic downloads: at most 2 at a time in the queue; what you click goes separately
        async with (self.click_sem if priority else self.dl_sem):
            self.dl_started.add(key)
            try:
                path = await self.client.download_media(m, file=tmp + os.sep, progress_callback=progress)
            finally:
                self.dl_started.discard(key)
        os.makedirs(folder, exist_ok=True)
        final = os.path.join(folder, os.path.basename(path))
        for attempt in range(20):             # the video stream may have it open for a moment
            try:
                os.replace(path, final)
                break
            except PermissionError:
                if attempt == 19:
                    raise
                await asyncio.sleep(0.1)
        try:
            os.rmdir(tmp)
        except OSError:
            pass
        if key in self.verbose_downloads:
            self._ui("on_status", "")
            self.verbose_downloads.discard(key)
        self._ui("on_media", chat_id, msg_id, {"path": final})
        return final

    def _auto_download(self, m, chat_id, md):
        """Fetch files, audio and videos in view in the background (up to 200 MB),
        so that a click opens them at once. Photos and stickers already go via the thumbnails."""
        if md and md.kind in AUTO_KINDS and (md.size or 0) <= AUTO_MAX:
            if not self._downloaded(chat_id, m.id):
                self._download_task(chat_id, m.id, m, verbose=False)

    def download(self, chat_id, msg_id, cb):
        async def go():
            return await self._download_task(chat_id, msg_id)
        self._submit(go(), cb)

    STREAM_MIME = ("video/mp4", "video/webm")

    def stream_url(self, chat_id, msg_id):
        """URL at which the viewer can already play a video while it downloads (see
        streamer.py), or None: not a streamable video, or not known here."""
        m = self.raw.get((chat_id, msg_id))
        f = m.file if m is not None and m.document else None
        if f is None or not f.size or (f.mime_type or "") not in self.STREAM_MIME:
            return None
        doc, size = m.document, f.size
        tmp = self._paths(chat_id, msg_id)[1] + ".partial"

        def where():
            done = self._downloaded(chat_id, msg_id)
            if done:
                return done
            try:
                names = os.listdir(tmp)
            except OSError:
                return None
            return os.path.join(tmp, names[0]) if len(names) == 1 else None

        def fetch(offset):              # a piece the download has not reached yet (seeking)
            async def go():
                base = offset - offset % streamer.CHUNK          # Telegram wants aligned pieces
                out = bytearray()
                async for chunk in self.client.iter_download(doc, offset=base, request_size=streamer.CHUNK,
                                                             limit=4, file_size=size):
                    out += chunk
                return bytes(out[offset - base:])
            try:
                return asyncio.run_coroutine_threadsafe(go(), self.loop).result(60)
            except Exception:
                return None
        return streamer.register((chat_id, msg_id), size, f.mime_type, streamer.file_locator(where), fetch)

    SHARED_FILTERS = {
        "media": types.InputMessagesFilterPhotoVideo,
        "files": types.InputMessagesFilterDocument,
        "links": types.InputMessagesFilterUrl,
        "music": types.InputMessagesFilterMusic,
        "voice": types.InputMessagesFilterRoundVoice,
    }

    def shared(self, chat_id, cat, before_id, cb):
        """Shared media/files/links of a chat (like 'Shared media' in Telegram)."""
        async def go():
            ent = await self._entity(chat_id)
            raw = await self.client.get_messages(ent, limit=80, max_id=before_id or 0,
                                                 filter=self.SHARED_FILTERS[cat]())
            return await self._convert_many(ent, chat_id, list(raw), auto=False), len(raw) >= 80
        self._submit(go(), lambda r: cb(*r))

    def delete_chat(self, chat_id, revoke, cb):
        """Person: clear the history (revoke = for the other person too). Group/channel: leave.
        Telethon's delete_dialog picks the right Telegram call itself."""
        async def go():
            ent = await self._entity(chat_id)
            await self.client.delete_dialog(ent, revoke=revoke)
            self.open.discard(chat_id)
            return chat_id
        self._submit(go(), cb)

    def set_pinned(self, chat_id, pinned, cb):
        """Pin or unpin a chat (in Telegram itself, so on all your devices)."""
        async def go():
            ent = await self._entity(chat_id)
            await self.client(functions.messages.ToggleDialogPinRequest(
                peer=types.InputDialogPeer(peer=ent), pinned=pinned))
            return pinned
        self._submit(go(), cb)

    def avatar(self, chat_id, cb):
        """Download the small profile photo (160×160) to the cache; cb(path), or cb(None) if that fails."""
        async def go():
            if chat_id not in self.photos:
                return None
            photo_id, dc_id = self.photos[chat_id]
            path = avatars.photo_path(chat_id, photo_id)
            if os.path.exists(path):
                return path
            if self.avatar_sem is None:
                self.avatar_sem = asyncio.Semaphore(4)
            async with self.avatar_sem:
                ent = await self._entity(chat_id)
                loc = types.InputPeerPhotoFileLocation(peer=ent, photo_id=photo_id, big=False)
                tmp = path + ".part"
                await self.client.download_file(loc, tmp, dc_id=dc_id)
            os.replace(tmp, path)
            return path

        def failed(msg):                  # no photo is no disaster: the initials stay
            print("profielfoto", chat_id, msg)
        self._submit(go(), cb, failed)

    def set_archived(self, chat_id, archived, cb):
        """Move a chat to the archive (folder 1) or out of it (folder 0), on all your devices."""
        async def go():
            ent = await self._entity(chat_id)
            await self.client.edit_folder(ent, 1 if archived else 0)
            return archived
        self._submit(go(), cb)

    def common_chats(self, user_id, cb):
        """Groups this person and I are both in."""
        async def go():
            ent = await self._entity(user_id)
            res = await self.client(functions.messages.GetCommonChatsRequest(user_id=ent, max_id=0, limit=100))
            out = []
            for ch in res.chats:
                cid = utils.get_peer_id(ch)
                info = self.chats.get(cid) or self._chatinfo(ch)
                self.entities.setdefault(cid, utils.get_input_peer(ch))
                out.append(info)
            return out
        self._submit(go(), cb)

    def shared_counts(self, chat_id, cb):
        async def go():
            ent = await self._entity(chat_id)
            names = list(self.SHARED_FILTERS)
            res = await self.client(functions.messages.GetSearchCountersRequest(
                peer=ent, filters=[self.SHARED_FILTERS[n]() for n in names]))
            by_type = {type(c.filter): c.count for c in res}
            return {n: by_type.get(self.SHARED_FILTERS[n], 0) for n in names}
        self._submit(go(), cb, err=lambda e: None)

    def set_name(self, name, cb):
        async def go():
            first, _, last = name.partition(" ")
            self.me = await self.client(functions.account.UpdateProfileRequest(first_name=first, last_name=last))
            self.my_name = utils.get_display_name(self.me)
            return self.my_name
        self._submit(go(), cb)

    def find_chat(self, query, cb):
        """@username, t.me link, phone number or (part of) a chat name."""
        async def go():
            q = query.strip()
            if q.startswith(("@", "https://t.me/", "t.me/", "+")):
                ent = await self.client.get_entity(q)
                info = self._chatinfo(ent)
                self.entities[info.id] = utils.get_input_peer(ent)
                return info
            ql = q.lower()
            hits = [c for c in self.chats.values() if ql in c.title.lower()]
            hits.sort(key=lambda c: (not c.title.lower().startswith(ql), len(c.title)))
            return hits[0] if hits else None
        self._submit(go(), cb)

    def chat_for_user(self, user_id, cb):
        async def go():
            if user_id in self.chats:
                return self.chats[user_id]
            ent = await self.client.get_entity(user_id)
            info = self._chatinfo(ent)
            self.entities[info.id] = utils.get_input_peer(ent)
            return info
        self._submit(go(), cb)

    def whois(self, query, cb):
        """cb((lines, path_to_profile_photo_or_None))"""
        async def go():
            q = query.strip()
            target = int(q) if q.lstrip("-").isdigit() else q
            if isinstance(target, str) and not target.startswith(("@", "+", "t.me", "https://")):
                info = next((c for c in self.chats.values() if c.type == "private" and q.lower() in c.title.lower()), None)
                if info is None:
                    return [_("No contact found for “{text}”. Try @username.").format(text=q)], None
                target = info.id
            u = await self.client.get_entity(target)
            if not isinstance(u, types.User):
                return [_("{name} is not a user (id {id}).").format(name=utils.get_display_name(u), id=utils.get_peer_id(u))], None
            full = (await self.client(functions.users.GetFullUserRequest(u))).full_user
            out = [f"{utils.get_display_name(u)}" + (f" (@{u.username})" if u.username else "") + f" · id {u.id}"]
            if u.phone:
                out.append(_("Phone: {phone}").format(phone="+" + u.phone))
            out.append(_("Status: {status}").format(status=status_text(u.status, u.bot)))
            if full.about:
                out.append(_("Bio: {text}").format(text=full.about))
            out.append(_("Groups in common: {n}").format(n=full.common_chats_count))
            photo = None
            pid = getattr(u.photo, "photo_id", None)
            if pid:                       # large version (640×640), separate from the small sidebar photos
                path = os.path.join(avatars.AVATARDIR, f"whois_{u.id}_{pid}.jpg")
                try:
                    if not os.path.exists(path):
                        await self.client.download_profile_photo(u, file=path + ".part.jpg", download_big=True)
                        os.replace(path + ".part.jpg", path)
                    photo = path
                except Exception:
                    traceback.print_exc()     # no photo is no disaster: the text is there anyway
            return out, photo
        self._submit(go(), cb)

    def sent_times(self, chat_ids, days, each, done):
        """Per private chat: when did I last send something there in the last `days` days?
        each(chat_id, [time]) or each(chat_id, []) if I sent nothing (acquaintance).
        Background work, chat by chat."""
        async def go():
            start = dt.datetime.now(dt.timezone.utc) - dt.timedelta(days=days)
            for cid in chat_ids:
                times = []
                try:
                    ent = await self._entity(cid)
                    # plain history: Telegram ignores from_id in private chats
                    async for m in self.client.iter_messages(ent, limit=400):
                        if m.date < start:
                            break
                        if m.out:
                            times.append(m.date.timestamp())
                            break
                except errors.FloodWaitError:
                    break                     # try again later; what we have still counts
                except Exception:              # noqa: BLE001 - one chat must not hold up the rest
                    continue
                wx.CallAfter(each, cid, times)
        self._submit(go(), lambda _: done())

    def refresh_dialogs(self, cb):
        self._submit(self._load_dialogs(), cb)

    def identity(self):
        """Who is logged in: dict(name, username, phone, email), for Preferences › Accounts."""
        me = self.me
        if me is None:
            return None
        return dict(name=self.my_name, username=me.username,
                    phone=("+" + me.phone) if getattr(me, "phone", None) else None, email=None)

    def logout(self, cb):
        async def go():
            await self.client.log_out()
        self._submit(go(), lambda _: cb())
