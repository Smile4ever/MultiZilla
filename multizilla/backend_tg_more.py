"""Extra Telegram functions: muting, pinning messages, polls, sending silently or later,
blocking, profile, searching all chats and bot buttons.

Part of TelegramBackend (see backend_tg.py). All public methods are called from the
GUI thread; results come back to the GUI thread via cb."""
import datetime as dt
import os

from telethon import functions, types, utils

from .config import CACHEDIR, FILESDIR
from .i18n import _, N_

FOREVER = 2 ** 31 - 1          # "muted forever" according to Telegram


def poll_data(media_poll):
    """Convert a poll from Telethon into a dict for the interface."""
    p = media_poll.poll
    res = media_poll.results
    by_opt = {r.option: r for r in (res.results or [])} if res else {}
    options = []
    for a in p.answers:
        r = by_opt.get(a.option)
        options.append((getattr(a.text, "text", a.text), (r.voters or 0) if r else 0,
                        bool(r and r.chosen), bool(r and r.correct)))
    return dict(question=getattr(p.question, "text", p.question), options=options,
                total=(res.total_voters or 0) if res else 0, closed=bool(p.closed),
                multiple=bool(p.multiple_choice), quiz=bool(p.quiz), public=bool(p.public_voters),
                voted=any(o[2] for o in options))


def buttons_of(m):
    """Buttons below a bot message: [[(text, kind, url)]]; kind = url, text, callback or other."""
    rm = getattr(m, "reply_markup", None)
    if not isinstance(rm, (types.ReplyInlineMarkup, types.ReplyKeyboardMarkup)):
        return None
    rows = []
    for row in rm.rows:
        out = []
        for b in row.buttons:
            t = getattr(b, "type", None)
            if isinstance(t, types.InlineButtonTypeUrl):
                out.append((b.text, "url", t.url))
            elif isinstance(t, types.ButtonTypeDefault):
                out.append((b.text, "text", None))
            elif isinstance(t, (types.InlineButtonTypeCallback, types.InlineButtonTypeGame)):
                out.append((b.text, "callback", None))
            elif isinstance(t, types.InlineButtonTypeCopy):
                out.append((b.text, "copy", getattr(t, "copy_text", "")))
            else:
                out.append((b.text, "other", None))
        if out:
            rows.append(out)
    return rows or None


def when_text(d):
    d = d.astimezone()
    today = dt.date.today()
    if d.date() == today:
        return _("today at {time}").format(time=f"{d:%H:%M}")
    if d.date() == today + dt.timedelta(days=1):
        return _("tomorrow at {time}").format(time=f"{d:%H:%M}")
    return _("{date} at {time}").format(date=f"{d:%d/%m/%Y}", time=f"{d:%H:%M}")


class MoreMixin:
    # ------------------------------------------------------------- muting
    def set_muted(self, chat_id, seconds, cb):
        """seconds: 0 = unmute, None = forever, otherwise that many seconds."""
        async def go():
            ent = await self._entity(chat_id)
            if seconds == 0:
                until = dt.datetime.fromtimestamp(0, dt.timezone.utc)
            elif seconds is None:
                until = dt.datetime.fromtimestamp(FOREVER, dt.timezone.utc)
            else:
                until = dt.datetime.now(dt.timezone.utc) + dt.timedelta(seconds=seconds)
            await self.client(functions.account.UpdateNotifySettingsRequest(
                peer=types.InputNotifyPeer(peer=ent),
                settings=types.InputPeerNotifySettings(mute_until=until)))
            info = self.chats.get(chat_id)
            if info:
                info.muted = seconds != 0
            return seconds != 0
        self._submit(go(), cb)

    # -------------------------------------------------- pinning messages
    def pin_message(self, chat_id, msg_id, pin, cb, notify=False):
        async def go():
            ent = await self._entity(chat_id)
            if pin:
                await self.client.pin_message(ent, msg_id, notify=notify)
            else:
                await self.client.unpin_message(ent, msg_id)
            await self._refetch(chat_id, msg_id)
            await self._header(chat_id, ent)
            return pin
        self._submit(go(), cb)

    async def _pinned_line(self, ent, chat_id):
        """(Pinned, "pin:chat:id:text") for the header, or None."""
        try:
            m = await self.client.get_messages(ent, ids=types.InputMessagePinned())
        except Exception:
            return None
        if not m:
            return None
        self._remember(getattr(m, "sender", None))
        what = " ".join((m.message or "").split()) or self._media_label(m) or _("message")
        text = f"{self._nick(m, chat_id)}: {what}"
        return (_("Pinned"), f"pin:{chat_id}:{m.id}:{text[:120]}")

    # ------------------------------------------------------------ polls
    def vote(self, chat_id, msg_id, indices, cb):
        """Vote for the options with these indexes; an empty list retracts your vote."""
        async def go():
            ent = await self._entity(chat_id)
            m = self.raw.get((chat_id, msg_id)) or await self.client.get_messages(ent, ids=msg_id)
            if not m or not m.poll:
                raise RuntimeError(_("This poll no longer exists."))
            answers = m.poll.poll.answers
            opts = [answers[i].option for i in indices if 0 <= i < len(answers)]
            await self.client(functions.messages.SendVoteRequest(peer=ent, msg_id=msg_id, options=opts))
            await self._refetch(chat_id, msg_id)
            return bool(opts)
        self._submit(go(), cb)

    def send_poll(self, chat_id, question, options, cb, multiple=False, quiz_answer=None, anonymous=True):
        async def go():
            ent = await self._entity(chat_id)
            answers = [types.PollAnswer(text=types.TextWithEntities(o, []), option=bytes([i]))
                       for i, o in enumerate(options)]
            poll = types.Poll(id=0, question=types.TextWithEntities(question, []), answers=answers, hash=0,
                              multiple_choice=multiple or None, quiz=quiz_answer is not None or None,
                              public_voters=not anonymous or None)
            media = types.InputMediaPoll(poll=poll, correct_answers=[quiz_answer] if quiz_answer is not None else None)
            m = await self.client.send_message(ent, file=media)
            return (await self._convert_many(ent, chat_id, [m]))[0]
        self._submit(go(), cb)

    # --------------------------------------------- sending silently and later
    def scheduled(self, chat_id, cb):
        """Scheduled messages of a chat: [(id, date, text)]."""
        async def go():
            ent = await self._entity(chat_id)
            res = await self.client(functions.messages.GetScheduledHistoryRequest(peer=ent, hash=0))
            out = []
            for m in getattr(res, "messages", []):
                if isinstance(m, types.Message):
                    out.append((m.id, m.date, m.message or self._media_label(m) or "bericht"))
            return sorted(out, key=lambda x: x[1])
        self._submit(go(), cb)

    def delete_scheduled(self, chat_id, ids, cb):
        async def go():
            ent = await self._entity(chat_id)
            await self.client(functions.messages.DeleteScheduledMessagesRequest(peer=ent, id=list(ids)))
            return ids
        self._submit(go(), cb)

    def send_scheduled_now(self, chat_id, ids, cb):
        async def go():
            ent = await self._entity(chat_id)
            await self.client(functions.messages.SendScheduledMessagesRequest(peer=ent, id=list(ids)))
            return ids
        self._submit(go(), cb)

    # ------------------------------------------------------------ blocking
    def set_blocked(self, chat_id, blocked, cb):
        async def go():
            ent = await self._entity(chat_id)
            req = functions.contacts.BlockRequest if blocked else functions.contacts.UnblockRequest
            await self.client(req(id=ent))
            return blocked
        self._submit(go(), cb)

    def blocked_list(self, cb):
        async def go():
            res = await self.client(functions.contacts.GetBlockedRequest(offset=0, limit=200))
            out = []
            for u in res.users:
                self.entities.setdefault(u.id, utils.get_input_peer(u))
                out.append((u.id, utils.get_display_name(u) or _("Deleted account"),
                            getattr(u, "username", None)))
            return out
        self._submit(go(), cb)

    def is_blocked(self, user_id, cb):
        async def go():
            full = await self.client(functions.users.GetFullUserRequest(await self._entity(user_id)))
            return bool(full.full_user.blocked)
        self._submit(go(), cb, err=lambda e: cb(False))

    # -------------------------------------------------------------- profile
    def profile(self, cb):
        """(first name, last name, username, bio) of myself."""
        async def go():
            full = await self.client(functions.users.GetFullUserRequest(types.InputUserSelf()))
            u = next((x for x in full.users if x.id == self.me.id), self.me)
            return u.first_name or "", u.last_name or "", u.username or "", full.full_user.about or ""
        self._submit(go(), cb)

    def set_bio(self, text, cb):
        async def go():
            await self.client(functions.account.UpdateProfileRequest(about=text))
            return text
        self._submit(go(), cb)

    def set_username(self, name, cb):
        async def go():
            self.me = await self.client(functions.account.UpdateUsernameRequest(username=name.lstrip("@")))
            return self.me.username or ""
        self._submit(go(), cb)

    def set_photo(self, path, cb):
        async def go():
            f = await self.client.upload_file(path)
            await self.client(functions.photos.UploadProfilePhotoRequest(file=f))
            return path
        self._submit(go(), cb)

    def delete_photo(self, cb):
        async def go():
            photos = await self.client.get_profile_photos("me", limit=1)
            if not photos:
                return False
            await self.client(functions.photos.DeletePhotosRequest(
                id=[types.InputPhoto(id=p.id, access_hash=p.access_hash, file_reference=p.file_reference)
                    for p in photos]))
            return True
        self._submit(go(), cb)

    # ------------------------------------------------- searching all chats
    def search_global(self, query, cb, limit=100):
        """Results in all your chats: [(ChatInfo, id, date, sender, text)], newest first."""
        async def go():
            out = []
            for m in await self.client.get_messages(None, search=query, limit=limit):
                if not isinstance(m, types.Message):
                    continue
                chat = m.chat or await m.get_chat()
                if chat is None:
                    continue
                cid = utils.get_peer_id(chat)
                info = self.chats.get(cid) or self._chatinfo(chat)
                self.entities.setdefault(cid, utils.get_input_peer(chat))
                self._remember(getattr(m, "sender", None))
                text = m.message or self._media_label(m)
                out.append((info, m.id, m.date.astimezone(), self._nick(m, cid), text))
            return out
        self._submit(go(), cb)

    # ------------------------------------------------------------ bot buttons
    def press_button(self, chat_id, msg_id, row, col, cb):
        """Press a bot's button. cb(text from the bot or None)."""
        async def go():
            ent = await self._entity(chat_id)
            m = self.raw.get((chat_id, msg_id)) or await self.client.get_messages(ent, ids=msg_id)
            if m is None:
                raise RuntimeError(_("This message no longer exists."))
            res = await m.click(row, col)
            if isinstance(res, types.messages.BotCallbackAnswer):
                if res.url:
                    return ("url", res.url)
                return ("alert" if res.alert else "info", res.message) if res.message else None
            if isinstance(res, str):
                return ("url", res)
            return None
        self._submit(go(), cb)

    # -------------------------------------------------- live updates
    def _register_more_handlers(self):
        from telethon import events
        c = self.client

        @c.on(events.Raw(types.UpdateNotifySettings))
        async def _notify(upd):
            peer = getattr(upd.peer, "peer", None)
            if peer is None:
                return
            mute = getattr(upd.notify_settings, "mute_until", None)
            muted = bool(mute and mute > dt.datetime.now(dt.timezone.utc))
            cid = utils.get_peer_id(peer)
            if cid in self.chats:
                self.chats[cid].muted = muted
            self._ui("on_muted", cid, muted)

        @c.on(events.Raw((types.UpdatePinnedMessages, types.UpdatePinnedChannelMessages)))
        async def _pinned_msgs(upd):
            if isinstance(upd, types.UpdatePinnedChannelMessages):
                cid = utils.get_peer_id(types.PeerChannel(upd.channel_id))
            else:
                cid = utils.get_peer_id(upd.peer)
            if cid not in self.open:
                return
            for mid in upd.messages[:20]:
                await self._safe(self._refetch(cid, mid))
            await self._safe(self._header(cid, await self._entity(cid)))

        @c.on(events.Raw(types.UpdateDialogFilters))
        async def _filters(upd):
            self._ui("on_folders_changed")

        @c.on(events.Raw(types.UpdateMessagePoll))
        async def _poll(upd):
            where = self.polls.get(upd.poll_id)
            if where and where[0] in self.open:
                await self._safe(self._refetch(*where))


PRIVACY_KEYS = [
    ("status", N_("Last seen & online"), types.InputPrivacyKeyStatusTimestamp),
    ("photo", N_("Profile photo"), types.InputPrivacyKeyProfilePhoto),
    ("phone", N_("Phone number"), types.InputPrivacyKeyPhoneNumber),
    ("about", N_("Bio"), types.InputPrivacyKeyAbout),
    ("forwards", N_("Link forwarded messages to your account"), types.InputPrivacyKeyForwards),
    ("invite", N_("Adding you to groups"), types.InputPrivacyKeyChatInvite),
    ("call", N_("Calling you"), types.InputPrivacyKeyPhoneCall),
]
_BASE_VALUE = {types.PrivacyValueAllowAll: "all", types.PrivacyValueAllowContacts: "contacts",
               types.PrivacyValueDisallowAll: "nobody"}
_BASE_INPUT = {"all": types.InputPrivacyValueAllowAll, "contacts": types.InputPrivacyValueAllowContacts,
               "nobody": types.InputPrivacyValueDisallowAll}


def invite_hash(link):
    """Hash from an invite link (t.me/+abc or t.me/joinchat/abc), or None."""
    t = (link or "").strip()
    for pre in ("https://", "http://"):
        if t.startswith(pre):
            t = t[len(pre):]
    for pre in ("t.me/+", "telegram.me/+", "t.me/joinchat/", "telegram.me/joinchat/"):
        if t.startswith(pre):
            return t[len(pre):].split("?")[0].strip("/") or None
    return None


class GroupsMixin:
    # ------------------------------------------------------- new chats
    def create_chat(self, title, about, user_ids, broadcast, cb):
        """New group (supergroup) or channel; members are invited right away."""
        async def go():
            res = await self.client(functions.channels.CreateChannelRequest(
                title=title, about=about or "", broadcast=broadcast or None, megagroup=not broadcast or None))
            ch = res.chats[0]
            cid = utils.get_peer_id(ch)
            self.entities[cid] = utils.get_input_peer(ch)
            failed = []
            if user_ids:
                users = []
                for uid in user_ids:
                    try:
                        users.append(await self._entity(uid))
                    except Exception:
                        failed.append(uid)
                try:
                    await self.client(functions.channels.InviteToChannelRequest(channel=ch, users=users))
                except Exception:
                    failed = list(user_ids)
            return self._chatinfo(ch), failed
        self._submit(go(), lambda r: cb(*r))

    # -------------------------------------------------------- managing members
    async def _user(self, query):
        """Find a user by id, @name, phone number or name from my private chats."""
        if isinstance(query, int):
            return await self._entity(query)
        q = query.strip()
        if q.lstrip("-").isdigit():
            return await self._entity(int(q))
        if q.startswith(("@", "+", "t.me/", "https://t.me/")):
            return utils.get_input_peer(await self.client.get_entity(q))
        ql = q.lower()
        hits = [c for c in self.chats.values() if c.type == "private" and ql in c.title.lower()]
        hits.sort(key=lambda c: (not c.title.lower().startswith(ql), len(c.title)))
        if not hits:
            raise RuntimeError(_("Nobody found for “{text}”. Try @username.").format(text=q))
        return await self._entity(hits[0].id)

    def add_members(self, chat_id, users, cb):
        """users: ids or search terms. cb(number added)."""
        async def go():
            ent = await self._entity(chat_id)
            inputs = [await self._user(u) for u in users]
            if isinstance(ent, types.InputPeerChat):
                for u in inputs:
                    await self.client(functions.messages.AddChatUserRequest(chat_id=ent.chat_id, user_id=u, fwd_limit=50))
            else:
                await self.client(functions.channels.InviteToChannelRequest(channel=ent, users=inputs))
            return len(inputs)
        self._submit(go(), cb)

    def kick(self, chat_id, user, cb):
        async def go():
            u = await self._user(user)
            await self.client.kick_participant(await self._entity(chat_id), u)
            return utils.get_display_name(await self.client.get_entity(u))
        self._submit(go(), cb)

    def ban(self, chat_id, user, banned, cb):
        async def go():
            u = await self._user(user)
            await self.client.edit_permissions(await self._entity(chat_id), u, view_messages=not banned)
            return utils.get_display_name(await self.client.get_entity(u))
        self._submit(go(), cb)

    def set_admin(self, chat_id, user, admin, cb):
        async def go():
            u = await self._user(user)
            await self.client.edit_admin(await self._entity(chat_id), u, is_admin=admin)
            return utils.get_display_name(await self.client.get_entity(u))
        self._submit(go(), cb)

    def set_chat_title(self, chat_id, title, cb):
        async def go():
            ent = await self._entity(chat_id)
            if isinstance(ent, types.InputPeerChat):
                await self.client(functions.messages.EditChatTitleRequest(chat_id=ent.chat_id, title=title))
            else:
                await self.client(functions.channels.EditTitleRequest(channel=ent, title=title))
            if chat_id in self.chats:
                self.chats[chat_id].title = title
            return title
        self._submit(go(), cb)

    def set_chat_about(self, chat_id, text, cb):
        async def go():
            ent = await self._entity(chat_id)
            await self.client(functions.messages.EditChatAboutRequest(peer=ent, about=text))
            await self._header(chat_id, ent)
            return text
        self._submit(go(), cb)

    def set_chat_photo(self, chat_id, path, cb):
        async def go():
            ent = await self._entity(chat_id)
            f = await self.client.upload_file(path)
            photo = types.InputChatUploadedPhoto(file=f)
            if isinstance(ent, types.InputPeerChat):
                await self.client(functions.messages.EditChatPhotoRequest(chat_id=ent.chat_id, photo=photo))
            else:
                await self.client(functions.channels.EditPhotoRequest(channel=ent, photo=photo))
            return path
        self._submit(go(), cb)

    def invite_link(self, chat_id, cb):
        async def go():
            res = await self.client(functions.messages.ExportChatInviteRequest(peer=await self._entity(chat_id)))
            return res.link
        self._submit(go(), cb)

    # -------------------------------------------------------- joining
    def check_invite(self, link, cb):
        """cb(("member", ChatInfo)) if you are a member already, otherwise cb(("invite", title, members, hash, kind))."""
        async def go():
            h = invite_hash(link)
            if not h:
                raise RuntimeError(_("That is not a valid invite link."))
            res = await self.client(functions.messages.CheckChatInviteRequest(hash=h))
            if isinstance(res, (types.ChatInviteAlready, types.ChatInvitePeek)):
                ch = res.chat
                cid = utils.get_peer_id(ch)
                self.entities[cid] = utils.get_input_peer(ch)
                return ("member", self.chats.get(cid) or self._chatinfo(ch))
            kind = "channel" if res.broadcast else "group"
            return ("invite", res.title, res.participants_count, h, kind)
        self._submit(go(), cb)

    def join_invite(self, h, cb):
        async def go():
            res = await self.client(functions.messages.ImportChatInviteRequest(hash=h))
            ch = res.chats[0]
            cid = utils.get_peer_id(ch)
            self.entities[cid] = utils.get_input_peer(ch)
            return self._chatinfo(ch)
        self._submit(go(), cb)

    def join_public(self, chat_id, cb):
        async def go():
            ent = await self._entity(chat_id)
            res = await self.client(functions.channels.JoinChannelRequest(channel=ent))
            ch = res.chats[0] if getattr(res, "chats", None) else await self.client.get_entity(ent)
            return self._chatinfo(ch)
        self._submit(go(), cb)

    # ----------------------------------------------------------- contacts
    def add_contact(self, phone, first, last, cb):
        """Add a phone number as a Telegram contact. cb(ChatInfo) or cb(None) if that number
        has no Telegram (or doesn't let itself be found)."""
        async def go():
            res = await self.client(functions.contacts.ImportContactsRequest(contacts=[
                types.InputPhoneContact(client_id=int.from_bytes(os.urandom(7), "big"), phone=phone,
                                        first_name=first, last_name=last or "")]))
            if not res.users:
                return None
            u = res.users[0]
            self.entities[u.id] = utils.get_input_peer(u)
            return self._chatinfo(u)
        self._submit(go(), cb)

    def send_location(self, chat_id, lat, lon, cb):
        async def go():
            ent = await self._entity(chat_id)
            m = await self.client.send_message(ent, file=types.InputMediaGeoPoint(
                geo_point=types.InputGeoPoint(lat=lat, long=lon)))
            return (await self._convert_many(ent, chat_id, [m]))[0]
        self._submit(go(), cb)

    def send_contact(self, chat_id, phone, first, last, cb):
        async def go():
            ent = await self._entity(chat_id)
            m = await self.client.send_message(ent, file=types.InputMediaContact(
                phone_number=phone, first_name=first, last_name=last or "", vcard=""))
            return (await self._convert_many(ent, chat_id, [m]))[0]
        self._submit(go(), cb)

    # ------------------------------------------------------------ drafts
    def save_draft(self, chat_id, text):
        """Keep a draft at Telegram, so it is on your other devices too."""
        async def go():
            await self.client(functions.messages.SaveDraftRequest(peer=await self._entity(chat_id), message=text or ""))
        self._submit(go(), err=lambda e: None)

    # ------------------------------------------------- sessions and privacy
    def sessions(self, cb):
        async def go():
            res = await self.client(functions.account.GetAuthorizationsRequest())
            out = []
            for a in res.authorizations:
                out.append(dict(hash=a.hash, current=bool(a.current), device=a.device_model, platform=a.platform,
                                system=a.system_version, app=f"{a.app_name} {a.app_version}".strip(),
                                ip=a.ip, place=", ".join(x for x in (a.region, a.country) if x),
                                active=a.date_active.astimezone() if a.date_active else None))
            return out
        self._submit(go(), cb)

    def end_session(self, h, cb):
        async def go():
            if h == "others":
                await self.client(functions.auth.ResetAuthorizationsRequest())
            else:
                await self.client(functions.account.ResetAuthorizationRequest(hash=h))
            return h
        self._submit(go(), cb)

    def privacy_get(self, cb):
        """{key: (base, number of exceptions)}; base = all, contacts or nobody."""
        async def go():
            out = {}
            for key, _label, cls in PRIVACY_KEYS:
                res = await self.client(functions.account.GetPrivacyRequest(key=cls()))
                base = next((_BASE_VALUE[type(r)] for r in res.rules if type(r) in _BASE_VALUE), "nobody")
                out[key] = (base, sum(1 for r in res.rules if type(r) not in _BASE_VALUE))
            return out
        self._submit(go(), cb)

    def privacy_set(self, key, value, cb):
        """Change the base rule; exceptions for people and groups are kept."""
        async def go():
            cls = next(c for k, _label, c in PRIVACY_KEYS if k == key)
            res = await self.client(functions.account.GetPrivacyRequest(key=cls()))
            users = {u.id: utils.get_input_user(u) for u in res.users}
            rules = []
            for r in res.rules:
                if isinstance(r, types.PrivacyValueAllowUsers):
                    rules.append(types.InputPrivacyValueAllowUsers(users=[users[i] for i in r.users if i in users]))
                elif isinstance(r, types.PrivacyValueDisallowUsers):
                    rules.append(types.InputPrivacyValueDisallowUsers(users=[users[i] for i in r.users if i in users]))
                elif isinstance(r, types.PrivacyValueAllowChatParticipants):
                    rules.append(types.InputPrivacyValueAllowChatParticipants(chats=r.chats))
                elif isinstance(r, types.PrivacyValueDisallowChatParticipants):
                    rules.append(types.InputPrivacyValueDisallowChatParticipants(chats=r.chats))
            rules.append(_BASE_INPUT[value]())
            await self.client(functions.account.SetPrivacyRequest(key=cls(), rules=rules))
            return key, value
        self._submit(go(), cb)

    def _register_groups_handlers(self):
        from telethon import events

        @self.client.on(events.Raw(types.UpdateDraftMessage))
        async def _draft(upd):
            if getattr(upd, "top_msg_id", None):
                return
            cid = utils.get_peer_id(upd.peer)
            text = getattr(upd.draft, "message", "") or ""
            if cid in self.chats:
                self.chats[cid].draft = text
            self._ui("on_draft", cid, text)


CACHEDIR_PICKER = os.path.join(CACHEDIR, "picker")
FILESDIR_STORIES = os.path.join(FILESDIR, "stories")
PAGE_THREAD = 60


class ExtrasMixin:
    # ---------------------------------------------------- stickers and GIFs
    def sticker_sources(self, cb):
        """[(source, title, count)]: recently used, saved GIFs and your sticker sets."""
        async def go():
            res = await self.client(functions.messages.GetAllStickersRequest(hash=0))
            sets = [(f"set:{s.id}:{s.access_hash}", s.title, s.count) for s in getattr(res, "sets", [])]
            return [("recent", _("Recently used"), None), ("gifs", _("Saved GIFs"), None)] + sets
        self._submit(go(), cb)

    def sticker_items(self, source, cb, each):
        """cb([(key, thumbnail_path, emoji)]) right away; each(key, path) as soon as a
        thumbnail has arrived."""
        async def go():
            if source == "recent":
                docs = (await self.client(functions.messages.GetRecentStickersRequest(hash=0))).stickers
            elif source == "gifs":
                docs = (await self.client(functions.messages.GetSavedGifsRequest(hash=0))).gifs
            else:
                _, sid, ah = source.split(":")
                docs = (await self.client(functions.messages.GetStickerSetRequest(
                    stickerset=types.InputStickerSetID(id=int(sid), access_hash=int(ah)), hash=0))).documents
            docs = [d for d in docs if isinstance(d, types.Document)][:150]
            items = []
            for d in docs:
                key = f"doc:{d.id}"
                self.picker_docs[key] = d
                alt = next((a.alt for a in d.attributes if isinstance(a, types.DocumentAttributeSticker)), "")
                items.append((key, self._picker_thumb(d), alt))
            self.loop.create_task(self._picker_thumbs(docs, each))
            return items
        self._submit(go(), cb)

    @staticmethod
    def _picker_thumb(d):
        return os.path.join(CACHEDIR_PICKER, f"{d.id}.png")

    async def _picker_thumbs(self, docs, each):
        import traceback
        import wx
        from .mediautil import make_thumb
        os.makedirs(CACHEDIR_PICKER, exist_ok=True)
        for d in docs:
            target = self._picker_thumb(d)
            if os.path.exists(target):
                continue
            try:
                async with self.sem:
                    if d.mime_type == "image/webp":
                        src = await self.client.download_media(d, file=target + ".webp")
                    elif d.thumbs:
                        src = await self.client.download_media(d, file=target + ".src", thumb=-1)
                    else:
                        continue
                if not src:
                    continue
                await self.loop.run_in_executor(None, make_thumb, src, target, 96, 96)
                try:
                    os.remove(src)
                except OSError:
                    pass
                wx.CallAfter(each, f"doc:{d.id}", target)
            except Exception:
                traceback.print_exc()

    def picker_video(self, key, cb):
        """The animated version of a GIF (usually MP4) from the picker: cb(path), in the cache."""
        d = self.picker_docs.get(key)
        if d is None:
            return

        async def go():
            mime = d.mime_type or ""
            ext = ".gif" if mime == "image/gif" else ".webm" if mime == "video/webm" else ".mp4"
            path = os.path.join(CACHEDIR_PICKER, f"{d.id}{ext}")
            if not os.path.exists(path):
                os.makedirs(CACHEDIR_PICKER, exist_ok=True)
                async with self.sem:
                    tmp = await self.client.download_media(d, file=path + ".part")
                os.replace(tmp, path)
            return path
        self._submit(go(), cb, lambda msg: None)      # failed: then the still thumbnail stays

    def send_document(self, chat_id, key, reply_to, cb):
        """Send a sticker or GIF from the picker."""
        async def go():
            ent = await self._entity(chat_id)
            m = await self.client.send_file(ent, self.picker_docs[key], reply_to=reply_to)
            return (await self._convert_many(ent, chat_id, [m]))[0]
        self._submit(go(), cb)

    # ------------------------------------------------------- voice messages
    def send_voice(self, chat_id, path, duration, waveform, reply_to, cb, err):
        async def go():
            ent = await self._entity(chat_id)
            attrs = [types.DocumentAttributeAudio(duration=int(round(duration)), voice=True,
                                                  waveform=utils.encode_waveform(bytes(waveform)) if waveform else None)]
            m = await self.client.send_file(ent, path, voice_note=True, attributes=attrs, reply_to=reply_to,
                                            mime_type="audio/ogg")
            return (await self._convert_many(ent, chat_id, [m]))[0]
        self._submit(go(), cb, err)

    # ----------------------------------------------------------- chat folders
    def dialog_filters(self, cb):
        """Chat folders: [dict(id, title, include, exclude, pinned, flags)] with chat ids."""
        async def go():
            res = await self.client(functions.messages.GetDialogFiltersRequest())
            out = []
            for f in getattr(res, "filters", res):
                if not isinstance(f, (types.DialogFilter, types.DialogFilterChatlist)):
                    continue
                ids = lambda peers: {utils.get_peer_id(p) for p in peers}   # noqa: E731
                flags = {k: bool(getattr(f, k, False)) for k in (
                    "contacts", "non_contacts", "groups", "broadcasts", "bots",
                    "exclude_muted", "exclude_read", "exclude_archived")}
                out.append(dict(id=f.id, title=getattr(f.title, "text", f.title),
                                include=ids(f.include_peers) | ids(f.pinned_peers),
                                exclude=ids(getattr(f, "exclude_peers", [])), flags=flags))
            return out
        self._submit(go(), cb, err=lambda e: cb([]))

    # ------------------------------------------- forum topics and comments
    def topics(self, chat_id, cb):
        """[(id, title, unread)] of a forum group."""
        async def go():
            ent = await self._entity(chat_id)
            res = await self.client(functions.messages.GetForumTopicsRequest(
                peer=ent, offset_date=None, offset_id=0, offset_topic=0, limit=100))
            return [(t.id, t.title, t.unread_count) for t in res.topics if isinstance(t, types.ForumTopic)]
        self._submit(go(), cb)

    def discussion(self, chat_id, msg_id, cb):
        """Discussion group of a channel post: cb((ChatInfo of the group, id of the start message))."""
        async def go():
            ent = await self._entity(chat_id)
            res = await self.client(functions.messages.GetDiscussionMessageRequest(peer=ent, msg_id=msg_id))
            top = min(res.messages, key=lambda m: m.id)
            gid = utils.get_peer_id(top.peer_id)
            ch = next(c for c in res.chats if utils.get_peer_id(c) == gid)
            self.entities[gid] = utils.get_input_peer(ch)
            return self.chats.get(gid) or self._chatinfo(ch), top.id
        self._submit(go(), cb)

    def open_thread(self, chat_id, top_id, cb):
        """Messages of a thread (forum topic or comments): cb((ChatInfo, [Msg], more?))."""
        self.open.add(chat_id)

        async def go():
            ent = await self._entity(chat_id)
            info = self.chats.get(chat_id) or self._chatinfo(await self.client.get_entity(ent))
            raw = await self.client.get_messages(ent, limit=PAGE_THREAD, reply_to=top_id)
            msgs = list(reversed(raw))
            if len(raw) < PAGE_THREAD:
                top = await self.client.get_messages(ent, ids=top_id)
                if top:
                    msgs.insert(0, top)
            return info, await self._convert_many(ent, chat_id, msgs), len(raw) >= PAGE_THREAD
        self._submit(go(), cb)

    def load_thread_older(self, chat_id, top_id, before_id, cb):
        async def go():
            ent = await self._entity(chat_id)
            raw = await self.client.get_messages(ent, limit=PAGE_THREAD, max_id=before_id, reply_to=top_id)
            msgs = list(reversed(raw))
            if len(raw) < PAGE_THREAD:
                top = await self.client.get_messages(ent, ids=top_id)
                if top and top.id < before_id:
                    msgs.insert(0, top)
            return await self._convert_many(ent, chat_id, msgs), len(raw) >= PAGE_THREAD
        self._submit(go(), lambda r: cb(*r))

    # -------------------------------------------------------------- stories
    def stories(self, cb):
        """[(name, peer_id, [(story_id, date, kind, caption)], read_up_to)] of your contacts and channels."""
        async def go():
            res = await self.client(functions.stories.GetAllStoriesRequest())
            names = {utils.get_peer_id(x): utils.get_display_name(x) for x in list(res.users) + list(res.chats)}
            for x in list(res.users) + list(res.chats):
                self.entities.setdefault(utils.get_peer_id(x), utils.get_input_peer(x))
            out = []
            for ps in res.peer_stories:
                pid = utils.get_peer_id(ps.peer)
                items = []
                for st in ps.stories:
                    if not isinstance(st, types.StoryItem):
                        continue
                    kind = "video" if isinstance(st.media, types.MessageMediaDocument) else "photo"
                    items.append((st.id, st.date.astimezone() if st.date else None, kind, st.caption or ""))
                if items:
                    out.append((names.get(pid, "?"), pid, items, ps.max_read_id or 0))
            return out
        self._submit(go(), cb)

    def story_file(self, peer_id, story_id, cb):
        """Download a story (and mark it as read). cb(path)."""
        async def go():
            ent = await self._entity(peer_id)
            res = await self.client(functions.stories.GetStoriesByIDRequest(peer=ent, id=[story_id]))
            st = next((s for s in res.stories if isinstance(s, types.StoryItem)), None)
            if st is None:
                raise RuntimeError(_("This story is no longer available."))
            folder = os.path.join(FILESDIR_STORIES, f"{abs(peer_id)}_{story_id}")
            os.makedirs(folder, exist_ok=True)
            done = next((os.path.join(folder, f) for f in os.listdir(folder)), None)
            path = done or await self.client.download_media(st.media, file=folder + os.sep)
            try:
                await self.client(functions.stories.ReadStoriesRequest(peer=ent, max_id=story_id))
            except Exception:
                pass
            return path
        self._submit(go(), cb)
