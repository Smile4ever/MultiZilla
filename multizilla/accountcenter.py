"""The account pages of Preferences (Accounts › Telegram, Discord, …).

Everything that belongs to one account (logging in and out, switching Telegram accounts,
profile, privacy, sessions, …) sits in the settings window, one page per network, so the
menu bar doesn't need a menu per network and no window opens on top of another: a button
that needs a window of its own asks the settings window to close first (with its settings
applied, as with OK), and only then runs the same function the menus used to call.

The pages stay up to date while the window is open: refresh() (called by a timer in the
settings window) updates the status, who is logged in and which buttons can be used.
"""
import wx

from .i18n import _

NETS = (("tg", "Telegram"), ("dc", "Discord"))
GREEN, GREY = wx.Colour(46, 160, 67), wx.Colour(150, 150, 150)


class AccountPages:
    """Builds the account pages for a settings dialog. `run(fn)` is called for a button:
    the dialog closes (OK) and fn runs afterwards."""

    def __init__(self, dialog, frame, run):
        self.dlg = dialog
        self.frame = frame
        self.run = run
        self.dip = dialog.FromDIP
        self.live = []                       # functions that bring a part of a page up to date
        self.pages = []

    # ------------------------------------------------------------ state
    def part(self, net):
        b = getattr(self.frame, "backend", None)
        if b is None:
            return None
        if not hasattr(b, "part"):               # demo mode: one backend, it plays Telegram
            return b if net == "tg" else None
        return b.part(net)

    def state(self, net):
        """(connected?, text): connected = that network is running and has its chats."""
        part = self.part(net)
        text = self.frame.net_states.get(net)
        if part is None:
            return False, _("not connected")
        ready = net in getattr(self.frame, "ready_nets", ()) or getattr(part, "is_demo", False)
        return ready, text or _("connecting…")

    def refresh(self):
        for fn in self.live:
            fn()
        for page in self.pages:
            page.Layout()

    # ------------------------------------------------------------ helpers
    def _do(self, fn):
        return lambda _e: self.run(fn)

    def _title(self, page, s, text):
        title = wx.StaticText(page, label=text)
        font = title.GetFont()
        font.SetPointSize(font.GetPointSize() + 4)
        title.SetFont(font.Bold())
        s.Add(title, 0)

    def _status(self, page, s, net, bold_name=None):
        row = wx.BoxSizer(wx.HORIZONTAL)
        dot = wx.StaticText(page, label="●")
        row.Add(dot, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, self.dip(6))
        if bold_name:
            name = wx.StaticText(page, label=bold_name)
            name.SetFont(name.GetFont().Bold())
            row.Add(name, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, self.dip(8))
        text = wx.StaticText(page, label="")
        row.Add(text, 0, wx.ALIGN_CENTER_VERTICAL)
        s.Add(row, 0, wx.TOP, self.dip(4 if not bold_name else 10))

        def update():
            on, t = self.state(net)
            if text.GetLabel() != t:
                text.SetLabel(t)
            dot.SetForegroundColour(GREEN if on else GREY)
            dot.Refresh()
        self.live.append(update)
        update()

    def _heading(self, page, s, text):
        row = wx.BoxSizer(wx.HORIZONTAL)
        st = wx.StaticText(page, label=text)
        st.SetFont(st.GetFont().Bold())
        row.Add(st, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, self.dip(8))
        row.Add(wx.StaticLine(page), 1, wx.ALIGN_CENTER_VERTICAL)
        s.Add(row, 0, wx.EXPAND | wx.TOP, self.dip(14))
        return row

    def _button(self, page, label, fn, net=None):
        """A button; with net: only usable while that network is connected."""
        b = wx.Button(page, label=label)
        b.Bind(wx.EVT_BUTTON, self._do(fn))
        if net:
            def update():
                b.Enable(self.state(net)[0])
            self.live.append(update)
            update()
        return b

    def _grid(self, page, s, buttons):
        """Buttons of equal width, two per row."""
        grid = wx.GridSizer(2, self.dip(6), self.dip(6))
        for b in buttons:
            grid.Add(b, 0, wx.EXPAND)
        s.Add(grid, 0, wx.EXPAND | wx.TOP, self.dip(8))

    def _note(self, page, s, text):
        note = wx.StaticText(page, label=text)
        note.Wrap(self.dip(560))
        note.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
        s.Add(note, 0, wx.TOP, self.dip(6))

    def _panel(self, parent, fill):
        page = wx.Panel(parent)
        s = wx.BoxSizer(wx.VERTICAL)
        fill(page, s)
        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(s, 1, wx.EXPAND | wx.ALL, self.dip(12))
        page.SetSizer(outer)
        self.pages.append(page)
        return page

    # ------------------------------------------------------------ pages
    def overview(self, parent):
        """Accounts: every network with its status."""
        def fill(page, s):
            self._title(page, s, _("Accounts"))
            for net, name in NETS:
                self._status(page, s, net, bold_name=name)
            self._note(page, s, _("Choose a network on the left to log in or out, or to manage its account."))
        return self._panel(parent, fill)

    def page(self, parent, net):
        name = dict(NETS)[net]

        def fill(page, s):
            self._title(page, s, name)
            self._status(page, s, net)
            self._who(page, s, net)
            (self._telegram if net == "tg" else self._discord)(page, s, net)
        return self._panel(parent, fill)

    def _who(self, page, s, net):
        """Logged in as: name, username, phone number and (Discord) e-mail address; shown
        as soon as the network is connected."""
        heading = self._heading(page, s, _("Logged in as"))
        g = wx.FlexGridSizer(2, self.dip(4), self.dip(16))
        fields = []
        for key, label in (("name", _("Name")), ("username", _("Username")),
                           ("phone", _("Phone number")), ("email", _("E-mail address"))):
            k = wx.StaticText(page, label=label)
            k.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
            v = wx.StaticText(page, label="")
            g.Add(k)
            g.Add(v)
            fields.append((key, k, v))
        s.Add(g, 0, wx.TOP, self.dip(8))

        def update():
            ident = getattr(self.part(net), "identity", lambda: None)() if self.state(net)[0] else None
            s.Show(heading, bool(ident))
            s.Show(g, bool(ident))
            for key, k, v in fields:
                value = (ident or {}).get(key)
                if value and key == "username":
                    value = "@" + value
                value = wx.Control.EscapeMnemonics(value) if value else ""
                if v.GetLabel() != value:
                    v.SetLabel(value)
                k.Show(bool(value))
                v.Show(bool(value))
        self.live.append(update)
        update()

    def _telegram(self, page, s, net):
        f = self.frame
        self._heading(page, s, _("Login"))
        self._grid(page, s, [
            self._button(page, _("Co&nnect / log in…"), lambda: f.connect(force_setup=True)),
            self._button(page, _("&Log out…"), f.logout, net),
        ])
        self._heading(page, s, _("Accounts on this computer"))
        accounts = f.accounts()
        current = f.cfg.get("account") or ""
        choice = wx.Choice(page, choices=[f.account_label(a) for a in accounts])
        choice.SetSelection(accounts.index(current) if current in accounts else 0)

        def chosen(_e):
            name = accounts[choice.GetSelection()]
            if name != current:
                self.run(lambda: f.switch_account(name))
        choice.Bind(wx.EVT_CHOICE, chosen)

        def labels():                            # who the connected account is, once known
            i = accounts.index(current) if current in accounts else 0
            label = f.account_label(accounts[i])
            if choice.GetString(i) != label:
                choice.SetString(i, label)
        self.live.append(labels)
        s.Add(choice, 0, wx.EXPAND | wx.TOP, self.dip(8))
        remove = self._button(page, _("&Remove this account from the list…"), lambda: f.remove_account(current))
        remove.Enable(bool(current))
        self._grid(page, s, [self._button(page, _("&Add account…"), f.add_account), remove])
        self._heading(page, s, _("Profile and privacy"))
        self._grid(page, s, [
            self._button(page, _("Edit &profile…"), f.edit_profile, net),
            self._button(page, _("Pri&vacy…"), f.edit_privacy, net),
            self._button(page, _("Active sess&ions"), f.show_sessions, net),
            self._button(page, _("&Blocked people"), f.show_blocked, net),
        ])

    def _discord(self, page, s, net):
        f = self.frame
        self._heading(page, s, _("Login"))
        login = self._button(page, _("&Log in…"), f.discord_login)

        def login_label():
            label = _("Log in &again…") if self.state(net)[0] else _("&Log in…")
            if login.GetLabel() != label:
                login.SetLabel(label)
        self.live.append(login_label)
        login_label()
        self._grid(page, s, [login, self._button(page, _("Log &out…"), f.discord_logout, net)])
        self._note(page, s, _("MultiZilla uses the real Discord web app for this. Discord doesn't allow that and "
                              "can block your account for it."))
        self._heading(page, s, _("Discord window"))
        window = self._button(page, _("Show the Discord &window"), f.discord_window)

        def window_enabled():                    # also while logging in (a captcha)
            window.Enable(self.part(net) is not None)
        self.live.append(window_enabled)
        window_enabled()
        s.Add(window, 0, wx.TOP, self.dip(8))
        self._note(page, s, _("The Discord page MultiZilla runs in the background, for a captcha "
                              "or a warning from Discord."))
