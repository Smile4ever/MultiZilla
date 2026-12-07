"""Setup wizard: the most important preferences step by step.

Starts by itself the first time, and later via MultiZilla › Setup wizard….
Everything here is also in Preferences; the wizard only explains it."""
import wx
import wx.adv

from .config import APP
from .dialogs import language_choices, system_spell_note
from .i18n import _
from .osutil import IS_WIN
from .render import SCHEMES, scheme_label


def _page(wiz, title, intro):
    page = wx.adv.WizardPageSimple(wiz)
    s = wx.BoxSizer(wx.VERTICAL)
    head = wx.StaticText(page, label=title)
    f = head.GetFont()
    f.MakeBold()
    f.SetPointSize(f.GetPointSize() + 3)
    head.SetFont(f)
    s.Add(head, 0, wx.BOTTOM, 8)
    if intro:
        txt = wx.StaticText(page, label=intro)
        txt.Wrap(page.FromDIP(440))
        s.Add(txt, 0, wx.BOTTOM, 14)
    page.SetSizer(s)
    return page, s


def _row(page, s, label, ctrl):
    r = wx.BoxSizer(wx.HORIZONTAL)
    r.Add(wx.StaticText(page, label=label), 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
    r.Add(ctrl)
    s.Add(r, 0, wx.BOTTOM, 8)


def _check(page, s, label, value, indent=0):
    cb = wx.CheckBox(page, label=label)
    cb.SetValue(value)
    r = wx.BoxSizer(wx.HORIZONTAL)
    r.AddSpacer(page.FromDIP(indent))
    r.Add(cb)
    s.Add(r, 0, wx.BOTTOM, 8)
    return cb


class SettingsWizard(wx.adv.Wizard):
    def __init__(self, frame, cfg):
        super().__init__(frame, title=_("{app} – settings wizard").format(app=APP))
        self.frame = frame

        # 1. welcome (with the interface language)
        welcome, s = _page(self, _("Welcome to {app}").format(app=APP), _(
            "This wizard helps you choose the most important settings in a few steps: "
            "the networks you use, the appearance, how conversations open, notifications, the system tray and the spell checker.\n\n"
            "You can change everything later via {app} › Preferences (Ctrl+,), or start this wizard "
            "again via {app} › Settings wizard…").format(app=APP))
        self.languages = language_choices()
        self.language = wx.Choice(welcome, choices=[label for _code, label in self.languages])
        codes = [code for code, _label in self.languages]
        self.language.SetSelection(codes.index(cfg["language"]) if cfg["language"] in codes else 0)
        _row(welcome, s, _("Language:"), self.language)

        # 2. networks: which ones you use (Telegram, Discord or both)
        nets = frame.wanted_networks() if not cfg.is_new else set()
        net_page, s = _page(self, _("Networks"), _(
            "Which networks do you want to use in {app}? You can choose both: their chats then sit side by "
            "side in the same window. You log in to each right after this wizard.").format(app=APP))
        self.use_tg = _check(net_page, s, "Telegram", "tg" in nets)
        self.use_dc = _check(net_page, s, "Discord", "dc" in nets)
        note = wx.StaticText(net_page, label=_(
            "Discord doesn't allow other programs to use your account and can block it for that. "
            "Only choose Discord if you accept that risk."))
        note.Wrap(net_page.FromDIP(420))
        note.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
        s.Add(note, 0, wx.LEFT | wx.BOTTOM, net_page.FromDIP(24))
        self.net_err = wx.StaticText(net_page, label="")
        self.net_err.SetForegroundColour(wx.Colour(200, 40, 40))
        s.Add(self.net_err, 0, wx.TOP, 4)
        self.net_page = net_page
        for cb in (self.use_tg, self.use_dc):
            cb.Bind(wx.EVT_CHECKBOX, lambda _e: self.net_err.SetLabel(""))

        # 3. look
        look, s = _page(self, _("Appearance"), _("How MultiZilla looks. A dark scheme is easy on the eyes in the evening."))
        self.scheme_keys = list(SCHEMES)
        self.scheme = wx.RadioBox(look, label=_("Colour scheme"), choices=[scheme_label(k) for k in self.scheme_keys],
                                  majorDimension=1, style=wx.RA_SPECIFY_COLS)
        self.scheme.SetSelection(self.scheme_keys.index(cfg["scheme"]) if cfg["scheme"] in self.scheme_keys else 0)
        s.Add(self.scheme, 0, wx.BOTTOM, 10)
        self.font = wx.SpinCtrl(look, min=7, max=20, initial=cfg["font_size"])
        _row(look, s, _("Text size (10 = normal):"), self.font)
        self.emoji_keys = ["windows", "emesene"]
        self.emoji = wx.Choice(look, choices=[_("Colour emoji (system)"), _("emesene (classic smileys)")])
        self.emoji.SetSelection(self.emoji_keys.index(cfg["emoji_style"]) if cfg["emoji_style"] in self.emoji_keys else 0)
        _row(look, s, _("Emoticons:"), self.emoji)
        self.time = _check(look, s, _("Show timestamps with every message"), cfg["show_time"])

        # 4. conversations
        chats, s = _page(self, _("Conversations"), _(
            "As in ChatZilla, every conversation has its own tab at the bottom. "
            "Middle-clicking a tab closes it."))
        self.auto = _check(chats, s, _("Open new private conversations in a tab automatically"), cfg["auto_open_private"])
        self.notify = _check(chats, s, _("Show a notification for private messages and when someone mentions me"),
                             cfg["notify"])
        self.dclick_keys = ["none", "close", "read", "shared"]
        self.dclick = wx.Choice(chats, choices=[_("Nothing (like ChatZilla)"), _("Close tab"),
                                               _("Mark as read"), _("Show shared media")])
        self.dclick.SetSelection(self.dclick_keys.index(cfg["tab_dblclick"])
                                 if cfg["tab_dblclick"] in self.dclick_keys else 0)
        _row(chats, s, _("Double-click on a tab:"), self.dclick)

        # 5. system tray
        tray, s = _page(self, _("System tray"), _(
            "An icon next to the clock shows how many unread messages there are. "
            "That way MultiZilla can keep running in the background without taking up room in the taskbar."))
        self.tray = _check(tray, s, _("Show an icon in the system tray"), cfg["tray"])
        self.min_tray = _check(tray, s, _("Minimize to the system tray"), cfg["minimize_to_tray"], indent=28)
        self.close_tray = _check(tray, s, _("Close to the system tray (really quit with Ctrl+Q or via the icon)"),
                                 cfg["close_to_tray"], indent=28)
        for cb in (self.min_tray, self.close_tray):
            cb.Enable(cfg["tray"])
        self.tray.Bind(wx.EVT_CHECKBOX, lambda e: [cb.Enable(e.IsChecked()) for cb in (self.min_tray, self.close_tray)])

        # 6. spelling
        spell, s = _page(self, _("Spell checking"), (
            _("Typos get a red wavy line; right-click for suggestions.") + " " +
            (_("MultiZilla uses the dictionaries of Windows and chooses the language for each message itself.")
             if IS_WIN else _("MultiZilla uses the spell checker of your system."))))
        self.spell = _check(spell, s, _("Check spelling while typing"), cfg["spell_check"])
        speller = getattr(frame, "speller", None)
        self.spell_tags = speller.supported() if speller and speller.available else []
        from .spelling import default_languages, language_name
        chosen = cfg["spell_langs"] or [t for t in default_languages() if t in self.spell_tags]
        self.langs = wx.CheckListBox(spell, choices=[f"{language_name(t)}  ({t})" for t in self.spell_tags],
                                     size=frame.FromDIP(wx.Size(320, 110)))
        self.langs.SetCheckedItems([i for i, t in enumerate(self.spell_tags) if t in chosen])
        self.langs.Enable(cfg["spell_check"] and bool(self.spell_tags))
        self.spell.Bind(wx.EVT_CHECKBOX, lambda e: self.langs.Enable(e.IsChecked() and bool(self.spell_tags)))
        s.Add(wx.StaticText(spell, label=_("Languages:")), 0, wx.LEFT | wx.BOTTOM, 4)
        s.Add(self.langs, 0, wx.LEFT, 8)
        if not self.spell_tags:
            note = wx.StaticText(spell, label=_("The spell checker of Windows is not available on this computer.")
                                 if IS_WIN else system_spell_note())
            note.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
            s.Add(note, 0, wx.TOP | wx.LEFT, 8)

        # 7. done
        done, s = _page(self, _("Done"), _(
            "Click Finish to apply the settings.\n\n"
            "Good to know:\n"
            "•  Ctrl+O opens a chat, Ctrl+K finds a friend or group, Ctrl+F searches in a conversation.\n"
            "•  Ctrl+S saves the current conversation as a text file.\n"
            "•  Type /help in the input field for all commands."))

        self.pages = [welcome, net_page, look, chats, tray, spell, done]
        for a, b in zip(self.pages, self.pages[1:]):
            wx.adv.WizardPageSimple.Chain(a, b)
        for p in self.pages:
            self.GetPageAreaSizer().Add(p)
        self.SetPageSize(frame.FromDIP(wx.Size(480, 330)))
        self._buttons()

    def _buttons(self):
        """Buttons in MultiZilla's language (by default they are in wxWidgets' language)."""
        for wid, label in ((wx.ID_BACKWARD, _("< &Back")), (wx.ID_FORWARD, _("&Next >")),
                           (wx.ID_CANCEL, _("Cancel")), (wx.ID_HELP, _("Help"))):
            b = self.FindWindowById(wid, self)
            if b:
                b.SetLabel(label)
        self.Bind(wx.adv.EVT_WIZARD_PAGE_CHANGED, self._on_changed)
        self.Bind(wx.adv.EVT_WIZARD_PAGE_CHANGING, self._on_changing)

    def _on_changing(self, e):
        """Forward from Networks only with at least one network chosen (said on the page itself)."""
        if e.GetPage() is self.net_page and e.GetDirection() and not (self.use_tg.GetValue() or self.use_dc.GetValue()):
            self.net_err.SetLabel(_("Choose at least one network."))
            self.net_page.Layout()
            e.Veto()
            return
        e.Skip()

    def _on_changed(self, e):
        e.Skip()
        b = self.FindWindowById(wx.ID_FORWARD, self)
        if b:
            b.SetLabel(_("&Finish") if e.GetPage() is self.pages[-1] else _("&Next >"))

    def run(self):
        return self.RunWizard(self.pages[0])

    def apply(self, cfg):
        cfg["language"] = self.languages[self.language.GetSelection()][0]
        cfg["networks"] = [n for n, cb in (("tg", self.use_tg), ("dc", self.use_dc)) if cb.GetValue()]
        cfg["scheme"] = self.scheme_keys[self.scheme.GetSelection()]
        cfg["font_size"] = self.font.GetValue()
        cfg["emoji_style"] = self.emoji_keys[self.emoji.GetSelection()]
        cfg["show_time"] = self.time.GetValue()
        cfg["auto_open_private"] = self.auto.GetValue()
        cfg["notify"] = self.notify.GetValue()
        cfg["tab_dblclick"] = self.dclick_keys[self.dclick.GetSelection()]
        cfg["tray"] = self.tray.GetValue()
        cfg["minimize_to_tray"] = self.min_tray.GetValue()
        cfg["close_to_tray"] = self.close_tray.GetValue()
        cfg["spell_check"] = self.spell.GetValue()
        chosen = [self.spell_tags[i] for i in self.langs.GetCheckedItems()]
        cfg["spell_langs"] = chosen or None
