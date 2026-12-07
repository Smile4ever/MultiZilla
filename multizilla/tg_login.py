"""Add a Telegram account: one window that guides you through phone number, code and (with
two-step verification) password, and shows who you are logged in as at the end.

The login runs on a Telegram connection of its own, next to the account that is connected
now (which stays connected the whole time); only when it worked is the new account added
to the list. Its session file gets a name of its own (telegram-<name>.session); the name
is made up here, you never have to think of one: the list shows name and phone number.
"""
import asyncio
import os
import re
import threading

import wx
from wx.lib.wordwrap import wordwrap

from .config import APP, APPDIR, VERSION
from .i18n import _

TEMP = os.path.join(APPDIR, "telegram-new-login")      # + .session while logging in
RED = wx.Colour(200, 40, 40)
TEXT_W = 430                                           # width of the texts, in DIP


class AddTelegramAccount(wx.Dialog):
    def __init__(self, frame, api_id, api_hash):
        super().__init__(frame, title=_("Add a Telegram account"),
                         style=wx.DEFAULT_DIALOG_STYLE)
        self.frame = frame
        self.api_id, self.api_hash = api_id, api_hash
        self.client = None
        self.phone = None
        self.result = None                   # name of the new account in the list, once logged in
        self.texts = {}                      # StaticText -> its text, unwrapped
        self.switch = False                  # "Switch now" at the end
        self.loop = asyncio.new_event_loop()
        threading.Thread(target=self.loop.run_forever, daemon=True).start()
        dip = self.FromDIP

        self.book = wx.Simplebook(self)
        self.book.AddPage(self._phone_page(), "phone")
        self.book.AddPage(self._code_page(), "code")
        self.book.AddPage(self._password_page(), "password")
        self.book.AddPage(self._done_page(), "done")

        self.back = wx.Button(self, label=_("&Back"))
        self.next = wx.Button(self, wx.ID_OK, _("&Next"))
        self.cancel = wx.Button(self, wx.ID_CANCEL, _("&Cancel"))
        self.next.SetDefault()
        self.back.Bind(wx.EVT_BUTTON, lambda _e: self.go(0))
        self.next.Bind(wx.EVT_BUTTON, self.on_next)
        self.cancel.Bind(wx.EVT_BUTTON, lambda _e: self.EndModal(wx.ID_CANCEL))
        btns = wx.BoxSizer(wx.HORIZONTAL)
        btns.Add(self.back)
        btns.AddStretchSpacer()
        btns.Add(self.cancel, 0, wx.RIGHT, dip(6))
        btns.Add(self.next)

        s = wx.BoxSizer(wx.VERTICAL)
        s.Add(self.book, 1, wx.EXPAND | wx.ALL, dip(16))
        s.Add(wx.StaticLine(self), 0, wx.EXPAND)
        s.Add(btns, 0, wx.EXPAND | wx.ALL, dip(12))
        self.SetSizer(s)
        self.SetClientSize(dip(TEXT_W) + 2 * dip(16), s.CalcMin().height)
        self.CentreOnParent()
        self.go(0)
        self.Bind(wx.EVT_WINDOW_DESTROY, self._on_destroy)

    # ------------------------------------------------------------ pages
    def _page(self, title, text):
        p = wx.Panel(self.book)
        s = wx.BoxSizer(wx.VERTICAL)
        t = wx.StaticText(p, label=title)
        font = t.GetFont()
        font.SetPointSize(font.GetPointSize() + 4)
        t.SetFont(font.Bold())
        s.Add(t)
        intro = wx.StaticText(p, label="")
        self.set_text(intro, text)
        s.Add(intro, 0, wx.TOP, self.FromDIP(8))
        p.SetSizer(s)
        return p, s, intro

    def _field(self, p, s, ctrl):
        s.Add(ctrl, 0, wx.EXPAND | wx.TOP, self.FromDIP(14))
        err = wx.StaticText(p, label="")
        err.SetForegroundColour(RED)
        s.Add(err, 0, wx.TOP, self.FromDIP(6))
        return err

    def _phone_page(self):
        p, s, _i = self._page(_("Phone number"), _(
            "Enter the phone number of the Telegram account you want to add, in international "
            "format. Telegram then sends you a code."))
        self.phone_in = wx.TextCtrl(p)
        self.phone_in.SetHint(_("e.g. +32 470 12 34 56"))
        self.phone_err = self._field(p, s, self.phone_in)
        note = wx.StaticText(p, label="")
        self.set_text(note, _("The account you are using now stays connected while you do this."))
        note.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
        s.Add(note, 0, wx.TOP, self.FromDIP(8))
        return p

    def _code_page(self):
        p, s, self.code_intro = self._page(_("Code"), "")
        self.code_in = wx.TextCtrl(p)
        self.code_in.SetHint(_("e.g. 12345"))
        self.code_err = self._field(p, s, self.code_in)
        return p

    def _password_page(self):
        p, s, _i = self._page(_("Password"), _(
            "This account has two-step verification. Enter its Telegram password "
            "(not the code, and not the password of your e-mail)."))
        self.pw_in = wx.TextCtrl(p, style=wx.TE_PASSWORD)
        self.pw_err = self._field(p, s, self.pw_in)
        return p

    def _done_page(self):
        p, s, self.done_intro = self._page(_("Account added"), "")
        return p

    def set_text(self, st, text):
        """Text in the window's fixed width (StaticText.Wrap doesn't rewrap a changed label)."""
        self.texts[st] = text
        st.SetLabel(wordwrap(text, self.FromDIP(TEXT_W), wx.ClientDC(st)) if text else "")

    def set_error(self, st, text):
        self.set_text(st, text)
        self.fit()

    def fit(self):
        """Fit the height to the page; the width stays the same. Texts are wrapped again
        (the text size may have changed since: frame.scale_dialog)."""
        for st, text in list(self.texts.items()):
            self.set_text(st, text)
        self.Layout()
        w = self.GetClientSize().width
        self.SetClientSize(w, self.GetSizer().CalcMin().height)

    # ------------------------------------------------------------ flow
    def go(self, i):
        self.book.SetSelection(i)
        self.back.Show(i in (1, 2))
        self.cancel.Show(i != 3)
        self.next.SetLabel(_("&Switch now") if i == 3 else _("&Next"))
        if i == 3 and getattr(self, "later", None) is None:     # the end: "Later" next to "Switch now"
            self.later = wx.Button(self, label=_("&Later"))
            self.later.Bind(wx.EVT_BUTTON, lambda _e: self.EndModal(wx.ID_OK))
            self.GetSizer().GetItem(2).GetSizer().Insert(2, self.later, 0, wx.RIGHT, self.FromDIP(6))
        self.busy(False)
        self.fit()
        focus = {0: self.phone_in, 1: self.code_in, 2: self.pw_in}.get(i)
        if focus:
            focus.SetFocus()
            focus.SelectAll()

    def Show(self, show=True):               # noqa: N802 - after scale_dialog: wrap the texts in the new size
        if show:
            self.fit()
        return super().Show(show)

    def ShowModal(self):                     # noqa: N802
        self.fit()
        self.CentreOnParent()
        return super().ShowModal()

    def busy(self, on):
        self.next.Enable(not on)
        self.back.Enable(not on)
        if on:
            wx.BeginBusyCursor()
        elif wx.IsBusy():
            wx.EndBusyCursor()

    def on_next(self, _e):
        page = self.book.GetSelection()
        if page == 0:
            self.send_code()
        elif page == 1:
            self.sign_in(code=self.code_in.GetValue())
        elif page == 2:
            self.sign_in(password=self.pw_in.GetValue())
        else:
            self.switch = True
            self.EndModal(wx.ID_OK)

    def run(self, coro, done):
        """Run coro on the login connection; done(result, error) on the GUI thread."""
        self.busy(True)
        fut = asyncio.run_coroutine_threadsafe(coro, self.loop)

        def finished(f):
            try:
                res, err = f.result(), None
            except Exception as e:      # noqa: BLE001 - shown in the window
                res, err = None, e
            wx.CallAfter(self._finished, done, res, err)
        fut.add_done_callback(finished)

    def _finished(self, done, res, err):
        if not self:                    # the window was closed meanwhile
            return
        self.busy(False)
        done(res, err)

    # ------------------------------------------------------------ Telegram
    async def _client(self):
        if self.client is None:
            from telethon import TelegramClient
            for ext in (".session", ".session-journal"):
                try:
                    os.remove(TEMP + ext)
                except OSError:
                    pass
            self.client = TelegramClient(TEMP, self.api_id, self.api_hash, device_model=f"{APP} (wxPython)",
                                         app_version=VERSION, system_version="Windows")
        if not self.client.is_connected():
            await self.client.connect()
        return self.client

    def send_code(self):
        phone = re.sub(r"[\s().-]", "", self.phone_in.GetValue())
        if not re.fullmatch(r"\+?\d{6,15}", phone):
            self.set_error(self.phone_err, _("That doesn't look like a phone number. Start with + and the country code."))
            return
        if not phone.startswith("+"):
            phone = "+" + phone
        if phone in self._known_phones():
            self.set_error(self.phone_err, _("This account is already in your list."))
            return
        self.phone_err.SetLabel("")

        async def go():
            c = await self._client()
            return await c.send_code_request(phone)

        def done(sent, err):
            from telethon import errors, types
            if err is not None:
                if isinstance(err, errors.PhoneNumberInvalidError):
                    msg = _("Telegram doesn't know this phone number.")
                elif isinstance(err, errors.FloodWaitError):
                    msg = _("Telegram asks to wait {n} s (too many requests).").format(n=err.seconds)
                else:
                    msg = str(err)
                self.set_error(self.phone_err, msg)
                return
            self.phone = phone
            if isinstance(sent.type, types.auth.SentCodeTypeApp):
                where = _("Telegram sent a code to the Telegram app on your other devices (a message "
                          "from “Telegram”), for {phone}.").format(phone=phone)
            else:
                where = _("Telegram sent a code by text message to {phone}.").format(phone=phone)
            self.set_text(self.code_intro, where)
            self.code_in.SetValue("")
            self.code_err.SetLabel("")
            self.go(1)
        self.run(go(), done)

    def sign_in(self, code=None, password=None):
        async def go():
            c = await self._client()
            if password is not None:
                await c.sign_in(password=password)
            else:
                await c.sign_in(phone=self.phone, code=code.strip().replace(" ", "").replace("-", ""))
            return await c.get_me()

        def done(me, err):
            from telethon import errors
            if err is not None:
                if isinstance(err, errors.SessionPasswordNeededError):
                    self.pw_in.SetValue("")
                    self.pw_err.SetLabel("")
                    self.go(2)
                    return
                target = self.pw_err if password is not None else self.code_err
                if isinstance(err, errors.PasswordHashInvalidError):
                    msg = _("Wrong password.")
                elif isinstance(err, errors.PhoneCodeInvalidError):
                    msg = _("That code is not right. Check it and try again.")
                elif isinstance(err, errors.PhoneCodeExpiredError):
                    msg = _("This code has expired. Go back and ask for a new one.")
                elif isinstance(err, errors.FloodWaitError):
                    msg = _("Telegram asks to wait {n} s (too many requests).").format(n=err.seconds)
                else:
                    msg = str(err)
                self.set_error(target, msg)
                return
            self._added(me)
        self.run(go(), done)

    def _added(self, me):
        """Logged in: give the session its own file and put the account in the list."""
        from telethon import utils
        name = utils.get_display_name(me) or self.phone
        phone = "+" + me.phone if getattr(me, "phone", None) else self.phone
        who = f"{name} · {phone}"
        slug = self._slug(me)

        async def close():
            await self.client.disconnect()
            self.client.session.close()
        self.run(close(), lambda _r, _e: self._store(slug, who, name))

    def _store(self, slug, who, name):
        from .frame_extras import session_path
        try:
            os.replace(TEMP + ".session", session_path(slug) + ".session")
        except OSError as e:
            self.go(1)
            self.set_error(self.code_err, _("Could not save the session: {error}").format(error=e))
            return
        cfg = self.frame.cfg
        cfg["accounts"] = self.frame.accounts() + [slug]
        cfg.setdefault("account_labels", {})[slug] = who
        cfg.save()
        self.result = slug
        self.set_text(self.done_intro, _("You are now logged in as {who}.\n\nOne Telegram account is connected at a "
                                         "time. Switch now, or later via Preferences › Accounts › Telegram.").format(who=who))
        self.go(3)

    def _slug(self, me):
        base = (me.username or "").lower() or re.sub(r"\D", "", self.phone)[-6:] or "account"
        base = re.sub(r"[^a-z0-9_-]", "", base) or "account"
        taken = set(self.frame.accounts())
        slug, n = base, 2
        while slug in taken:
            slug, n = f"{base}{n}", n + 1
        return slug

    def _known_phones(self):
        labels = (self.frame.cfg.get("account_labels") or {}).values()
        return {m.group(0).replace(" ", "") for v in labels for m in [re.search(r"\+[\d ]+$", v)] if m}

    # ------------------------------------------------------------ closing
    def _on_destroy(self, e):
        if e.GetEventObject() is self:
            if wx.IsBusy():
                wx.EndBusyCursor()
            client, loop = self.client, self.loop

            async def stop():
                if client is not None and client.is_connected():
                    await client.disconnect()
            if self.result is None:             # cancelled: no half session left behind
                fut = asyncio.run_coroutine_threadsafe(stop(), loop)
                try:
                    fut.result(timeout=3)
                except Exception:
                    pass
                for ext in (".session", ".session-journal"):
                    try:
                        os.remove(TEMP + ext)
                    except OSError:
                        pass
            loop.call_soon_threadsafe(loop.stop)
        e.Skip()


def add_telegram_account(frame):
    """Preferences › Accounts › Telegram › Add account…"""
    from .config import read_keyfile
    keys = read_keyfile()
    api_id, api_hash = (keys[1], keys[2]) if keys else (frame.cfg.get("api_id"), frame.cfg.get("api_hash"))
    if not api_id or not api_hash:              # no API key yet: the usual first login does that
        frame.connect(force_setup=True)
        return
    dlg = AddTelegramAccount(frame, api_id, api_hash)
    frame.scale_dialog(dlg)
    try:
        dlg.ShowModal()
        slug, switch = dlg.result, dlg.switch
    finally:
        dlg.Destroy()
    if slug and switch:
        frame.switch_account(slug)
    elif slug:
        frame.add_info(None, _("Telegram account added. You switch to it via Preferences › Accounts › Telegram."))
