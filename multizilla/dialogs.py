"""Dialogs: first configuration, choosing a chat, preferences."""
import wx
import wx.adv

from .config import APP, APPDIR_HINT
from .osutil import IS_WIN
from . import i18n
from .i18n import _, ngettext
from .render import SCHEMES, TYPE_LABEL, scheme_label

# without own dictionaries (macOS, Linux) the system checks the input field itself
def system_spell_note():
    return _("Your system checks the spelling itself in the input field (right-click for suggestions).\n"
             "You choose the languages in the language settings of your system.")


def language_choices():
    """[(code, label)] for the interface language: automatic first, then every translation."""
    return [("auto", _("Automatic (system language)"))] + [
        (code, i18n.LANGUAGES.get(code, code)) for code in i18n.available()]

ID_DEMO = wx.NewIdRef()


class SetupDialog(wx.Dialog):
    """Asks for api_id / api_hash (once) or starts demo mode."""

    def __init__(self, parent, api_id="", api_hash=""):
        super().__init__(parent, title=_("{app} – connect to Telegram").format(app=APP),
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        p = wx.Panel(self)
        intro = wx.StaticText(p, label=_(
            "{app} is a Telegram client of its own and therefore needs its own API key.\n"
            "It is free and you only have to create it once:\n\n"
            "  1. Log in at my.telegram.org with your phone number\n"
            "  2. Choose ‘API development tools’ and create an app\n"
            "     (you may choose the name and short name, platform: Desktop)\n"
            "  3. Copy ‘App api_id’ and ‘App api_hash’ below\n\n"
            "The key and your session are only stored locally in {folder}.\n"
            "Don't share the session file with anyone: it gives access to your account.").format(app=APP, folder=APPDIR_HINT))
        link = wx.adv.HyperlinkCtrl(p, label="https://my.telegram.org/apps", url="https://my.telegram.org/apps")
        self.api_id = wx.TextCtrl(p, value=str(api_id or ""))
        self.api_hash = wx.TextCtrl(p, value=api_hash or "")
        self.api_id.SetHint(_("e.g. 1234567"))
        self.api_hash.SetHint(_("32 characters (hex)"))
        grid = wx.FlexGridSizer(2, 2, 6, 8)
        grid.AddGrowableCol(1)
        grid.Add(wx.StaticText(p, label="api_id:"), 0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self.api_id, 1, wx.EXPAND)
        grid.Add(wx.StaticText(p, label="api_hash:"), 0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self.api_hash, 1, wx.EXPAND)

        ok = wx.Button(p, wx.ID_OK, _("&Connect"))
        demo = wx.Button(p, ID_DEMO, _("&Demo mode (without an account)"))
        cancel = wx.Button(p, wx.ID_CANCEL, _("&Cancel"))
        ok.SetDefault()
        demo.Bind(wx.EVT_BUTTON, lambda e: self.EndModal(ID_DEMO))
        ok.Bind(wx.EVT_BUTTON, self.on_ok)
        btns = wx.BoxSizer(wx.HORIZONTAL)
        btns.Add(demo)
        btns.AddStretchSpacer()
        btns.Add(cancel, 0, wx.RIGHT, 6)
        btns.Add(ok)

        s = wx.BoxSizer(wx.VERTICAL)
        s.Add(intro, 0, wx.ALL, 12)
        s.Add(link, 0, wx.LEFT | wx.BOTTOM, 12)
        s.Add(grid, 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 12)
        s.Add(btns, 0, wx.EXPAND | wx.ALL, 12)
        p.SetSizer(s)
        s.Fit(self)
        self.SetMinSize(self.GetSize())
        self.CentreOnParent()

    def on_ok(self, _evt):
        aid, ahash = self.api_id.GetValue().strip(), self.api_hash.GetValue().strip()
        if not aid.isdigit() or len(ahash) != 32:
            wx.MessageBox(_("api_id must be a number and api_hash 32 characters long."), APP, wx.ICON_WARNING, self)
            return
        self.EndModal(wx.ID_OK)

    def values(self):
        return int(self.api_id.GetValue().strip()), self.api_hash.GetValue().strip()


class ChatPicker(wx.Dialog):
    """Searchable list of all chats (Ctrl+O or Ctrl+J)."""

    def __init__(self, parent, chats, title=None, exclude=()):
        super().__init__(parent, title=title or _("Open chat"), size=parent.FromDIP(wx.Size(520, 520)),
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self.all = [c for c in chats if c.id not in exclude]
        self.shown = []
        self.search = wx.SearchCtrl(self)
        self.search.ShowCancelButton(True)
        self.search.SetDescriptiveText(_("Search by name, or @username for someone outside your chats"))
        self.list = wx.ListCtrl(self, style=wx.LC_REPORT | wx.LC_SINGLE_SEL)
        for i, (name, w) in enumerate([(_("Chat"), 220), (_("Type"), 90), (_("Unread"), 80), (_("Last message"), 300)]):
            self.list.InsertColumn(i, name, width=parent.FromDIP(w))
        self.search.Bind(wx.EVT_TEXT, lambda e: self.fill())
        self.search.Bind(wx.EVT_TEXT_ENTER, self.on_enter)
        self.search.Bind(wx.EVT_KEY_DOWN, self.on_key)
        self.list.Bind(wx.EVT_LIST_ITEM_ACTIVATED, lambda e: self.EndModal(wx.ID_OK))
        self.archived = wx.CheckBox(self, label=_("Also archived chats"))   # small and grey: rarely needed
        self.archived.SetWindowVariant(wx.WINDOW_VARIANT_SMALL)
        self.archived.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
        self.archived.Bind(wx.EVT_CHECKBOX, lambda e: (self.fill(), self.search.SetFocus()))
        bottom = wx.BoxSizer(wx.HORIZONTAL)
        bottom.Add(self.archived, 0, wx.ALIGN_CENTER_VERTICAL)
        bottom.AddStretchSpacer()
        bottom.Add(self.CreateStdDialogButtonSizer(wx.OK | wx.CANCEL), 0)
        s = wx.BoxSizer(wx.VERTICAL)
        s.Add(self.search, 0, wx.EXPAND | wx.ALL, 8)
        s.Add(self.list, 1, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        s.Add(bottom, 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(s)
        self.fill()
        self.search.SetFocus()
        self.CentreOnParent()

    def fill(self):
        q = self.search.GetValue().strip().lower()
        arch = self.archived.GetValue()
        self.shown = [c for c in self.all if (arch or not c.archived)
                      and (q in c.title.lower() or (c.username and q.lstrip("@") in c.username.lower()))]
        self.shown.sort(key=lambda c: (bool(q) and not c.title.lower().startswith(q), not c.pinned))
        self.list.DeleteAllItems()
        for i, c in enumerate(self.shown[:300]):
            self.list.InsertItem(i, c.title)
            self.list.SetItem(i, 1, _(TYPE_LABEL[c.type]) if c.type in TYPE_LABEL else c.type)
            self.list.SetItem(i, 2, str(c.unread) if c.unread else "")
            self.list.SetItem(i, 3, c.last or "")
            if c.archived:
                self.list.SetItemTextColour(i, wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
            if c.unread:
                f = self.list.GetFont()
                f.MakeBold()
                self.list.SetItemFont(i, f)
        if self.shown:
            self.list.Select(0)

    def on_key(self, e):
        k = e.GetKeyCode()
        if k in (wx.WXK_DOWN, wx.WXK_UP) and self.list.GetItemCount():
            i = self.list.GetFirstSelected()
            i = max(0, min(self.list.GetItemCount() - 1, i + (1 if k == wx.WXK_DOWN else -1)))
            self.list.Select(i)
            self.list.EnsureVisible(i)
        else:
            e.Skip()

    def on_enter(self, _):
        self.EndModal(wx.ID_OK)

    def query(self):
        return self.search.GetValue().strip()

    def selection(self):
        i = self.list.GetFirstSelected()
        return self.shown[i] if 0 <= i < len(self.shown) else None


class SearchDialog(wx.Dialog):
    """Search the whole history of one chat (Ctrl+F). Stays open next to the window:
    Enter searches, double-click or Enter on a result jumps to it."""

    def __init__(self, frame, view):
        super().__init__(frame, title=_("Search in {name}").format(name=view.title), size=frame.FromDIP(wx.Size(620, 440)),
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self.frame, self.view, self.hits, self.busy, self.last_q = frame, view, [], 0, None
        self.search = wx.SearchCtrl(self, style=wx.TE_PROCESS_ENTER)
        self.search.ShowCancelButton(True)
        self.search.SetDescriptiveText(_("Search term, Enter to search"))
        self.list = wx.ListCtrl(self, style=wx.LC_REPORT | wx.LC_SINGLE_SEL)
        for i, (name, w) in enumerate([(_("Date"), 120), (_("From"), 130), (_("Message"), 340)]):
            self.list.InsertColumn(i, name, width=frame.FromDIP(w))
        self.status = wx.StaticText(self, label=_("Telegram searches the whole history of this chat."))
        self.status.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
        self.search.Bind(wx.EVT_TEXT_ENTER, lambda e: self.run())
        self.search.Bind(wx.EVT_SEARCH, lambda e: self.run())
        self.search.Bind(wx.EVT_KEY_DOWN, self.on_key)
        self.list.Bind(wx.EVT_LIST_ITEM_ACTIVATED, lambda e: self.jump(e.GetIndex()))
        self.Bind(wx.EVT_CHAR_HOOK, self.on_char_hook)
        self.Bind(wx.EVT_CLOSE, lambda e: self.Destroy())
        close = wx.Button(self, wx.ID_CLOSE, _("Close"))
        close.Bind(wx.EVT_BUTTON, lambda e: self.Destroy())
        bottom = wx.BoxSizer(wx.HORIZONTAL)
        bottom.Add(self.status, 1, wx.ALIGN_CENTER_VERTICAL)
        bottom.Add(close, 0, wx.LEFT, 8)
        s = wx.BoxSizer(wx.VERTICAL)
        s.Add(self.search, 0, wx.EXPAND | wx.ALL, 8)
        s.Add(self.list, 1, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        s.Add(bottom, 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(s)
        self.CentreOnParent()
        self.search.SetFocus()

    def Destroy(self):
        if self.frame and self.frame.search_dlg is self:
            self.frame.search_dlg = None
        return super().Destroy()

    def run(self):
        q = self.search.GetValue().strip()
        if not q:
            return
        if q == self.last_q and self.hits:      # Enter again: go to the chosen result
            self.jump(self.list.GetFirstSelected())
            return
        self.last_q = q
        self.busy += 1
        ticket = self.busy                      # only show the answer to the latest search
        self.status.SetLabel(_("Searching for “{text}”…").format(text=q))
        self.frame.search_chat(self.view, q, lambda hits: self.show(ticket, q, hits))

    def show(self, ticket, q, hits):
        if not self or ticket != self.busy:
            return
        self.hits = hits
        self.list.DeleteAllItems()
        for i, (_mid, date, nick, text) in enumerate(hits):
            self.list.InsertItem(i, date.strftime("%d-%m-%Y %H:%M"))
            self.list.SetItem(i, 1, nick or "")
            self.list.SetItem(i, 2, " ".join((text or "").split())[:300])
        if hits:
            self.list.Select(0)
            self.status.SetLabel(ngettext("{n} result for “{text}”. Double-click to go to a message.",
                                          "{n} results for “{text}”. Double-click to go to a message.",
                                          len(hits)).format(n=len(hits), text=q))
        else:
            self.status.SetLabel(_("Nothing found for “{text}”. Telegram searches for whole words and word beginnings.").format(text=q))
        self.status.GetParent().Layout()

    def jump(self, i):
        if 0 <= i < len(self.hits):
            self.frame.jump_to_message(self.view, self.hits[i][0])

    def on_key(self, e):
        k = e.GetKeyCode()
        if k in (wx.WXK_DOWN, wx.WXK_UP) and self.list.GetItemCount():
            i = self.list.GetFirstSelected()
            i = max(0, min(self.list.GetItemCount() - 1, i + (1 if k == wx.WXK_DOWN else -1)))
            self.list.Select(i)
            self.list.EnsureVisible(i)
        else:
            e.Skip()

    def on_char_hook(self, e):
        if e.GetKeyCode() == wx.WXK_ESCAPE:
            self.Destroy()
        else:
            e.Skip()


class PrefsDialog(wx.Dialog):
    """Preferences: categories on the left (General; Accounts › Telegram, Discord), the
    chosen page on the right. page: "general", "accounts", "tg" or "dc" to start on.
    An account button that needs a window of its own closes this one first (OK, so the
    settings are applied) and leaves what it wants to do in self.action."""

    def __init__(self, parent, cfg, page=None):
        super().__init__(parent, title=_("Preferences"), style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self.action = None
        self.book = wx.Treebook(self)
        p = wx.Panel(self.book)
        self.scheme_keys = list(SCHEMES)
        self.scheme = wx.Choice(p, choices=[scheme_label(k) for k in self.scheme_keys])
        self.scheme.SetSelection(self.scheme_keys.index(cfg["scheme"]) if cfg["scheme"] in self.scheme_keys else 0)
        self.languages = language_choices()
        self.language = wx.Choice(p, choices=[label for _code, label in self.languages])
        codes = [code for code, _label in self.languages]
        self.language.SetSelection(codes.index(cfg["language"]) if cfg["language"] in codes else 0)
        self.font = wx.SpinCtrl(p, min=7, max=20, initial=cfg["font_size"])
        self.emoji_keys = ["windows", "emesene"]
        self.emoji = wx.Choice(p, choices=[_("Colour emoji (system)"), "emesene"])
        self.emoji.SetSelection(self.emoji_keys.index(cfg["emoji_style"]) if cfg["emoji_style"] in self.emoji_keys else 0)
        self.notify = wx.CheckBox(p, label=_("Show notifications for private messages and mentions"))
        self.notify.SetValue(cfg["notify"])
        self.auto = wx.CheckBox(p, label=_("Open new private conversations in a tab automatically (like ChatZilla)"))
        self.auto.SetValue(cfg["auto_open_private"])
        self.tray = wx.CheckBox(p, label=_("Show an icon in the system tray, with the number of unread messages"))
        self.tray.SetValue(cfg["tray"])
        self.min_tray = wx.CheckBox(p, label=_("Minimize to the system tray"))
        self.min_tray.SetValue(cfg["minimize_to_tray"])
        self.close_tray = wx.CheckBox(p, label=_("Close to the system tray (quit with Ctrl+Q or via the icon)"))
        self.close_tray.SetValue(cfg["close_to_tray"])
        for cb in (self.min_tray, self.close_tray):
            cb.Enable(cfg["tray"])
        self.tray.Bind(wx.EVT_CHECKBOX, lambda e: [cb.Enable(e.IsChecked()) for cb in (self.min_tray, self.close_tray)])
        self.keep_deleted = wx.CheckBox(p, label=_("Keep deleted messages in light grey instead of removing them"))
        self.keep_deleted.SetValue(cfg["keep_deleted"])
        self.time = wx.CheckBox(p, label=_("Show timestamps"))
        self.time.SetValue(cfg["show_time"])
        # spell checking: languages Windows has a dictionary for
        self.spell = wx.CheckBox(p, label=_("Check spelling while typing"))
        self.spell.SetValue(cfg["spell_check"])
        speller = getattr(parent, "speller", None)
        self.spell_tags = speller.supported() if speller and speller.available else []
        from .spelling import default_languages, language_name
        chosen = cfg["spell_langs"] or [t for t in default_languages() if t in self.spell_tags]
        self.langs = wx.CheckListBox(p, choices=[f"{language_name(t)}  ({t})" for t in self.spell_tags],
                                     size=parent.FromDIP(wx.Size(-1, 110)) if parent else wx.DefaultSize)
        self.langs.SetCheckedItems([i for i, t in enumerate(self.spell_tags) if t in chosen])
        self.langs.Enable(cfg["spell_check"])
        self.spell.Bind(wx.EVT_CHECKBOX, lambda e: self.langs.Enable(e.IsChecked()))
        lang_note = wx.StaticText(p, label=wx.Control.EscapeMnemonics(
            _("The right language is chosen automatically for each message. More languages: add them in\n"
              "Windows Settings › Time & language › Language & region (with the ‘Spell checking’ feature).")
            if self.spell_tags else
            _("The spell checker of Windows is not available.") if IS_WIN else system_spell_note()))
        self.dclick_keys = ["none", "close", "read", "shared"]
        self.dclick = wx.Choice(p, choices=[_("Nothing (like ChatZilla)"), _("Close tab"),
                                            _("Mark as read"), _("Show shared media")])
        self.dclick.SetSelection(self.dclick_keys.index(cfg["tab_dblclick"])
                                 if cfg["tab_dblclick"] in self.dclick_keys else 0)
        self.stalk = wx.TextCtrl(p, value=", ".join(cfg["stalk_words"]), size=(320, -1))
        self.stalk.SetHint(_("e.g. bike, meeting, Anna"))
        self.stalk.SetToolTip(_("Messages with one of these words are highlighted and notify you "
                                "(like ChatZilla's stalk words). Separate with commas; also /stalk and /unstalk."))
        g = wx.FlexGridSizer(6, 2, 6, 8)
        g.Add(wx.StaticText(p, label=_("Language:")), 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self.language)
        g.Add(wx.StaticText(p, label=_("Colour scheme:")), 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self.scheme)
        g.Add(wx.StaticText(p, label=_("Text size:")), 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self.font)
        g.Add(wx.StaticText(p, label=_("Emoticons:")), 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self.emoji)
        g.Add(wx.StaticText(p, label=_("Double-click on a tab:")), 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self.dclick)
        g.Add(wx.StaticText(p, label=_("Keywords:")), 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self.stalk)
        s = wx.BoxSizer(wx.VERTICAL)
        title = wx.StaticText(p, label=_("General"))          # like the account pages
        font = title.GetFont()
        font.SetPointSize(font.GetPointSize() + 4)
        title.SetFont(font.Bold())
        s.Add(title, 0, wx.LEFT | wx.RIGHT | wx.TOP, 12)
        s.Add(g, 0, wx.ALL, 12)
        for cb in (self.time, self.keep_deleted, self.notify, self.auto, self.tray):
            s.Add(cb, 0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        for cb in (self.min_tray, self.close_tray):   # indented under the tray option
            row = wx.BoxSizer(wx.HORIZONTAL)
            row.AddSpacer(28)
            row.Add(cb)
            s.Add(row, 0, wx.RIGHT | wx.BOTTOM, 12)
        s.Add(self.spell, 0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        s.Add(self.langs, 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 28)
        s.AddSpacer(4)
        s.Add(lang_note, 0, wx.LEFT | wx.RIGHT, 28)
        lang_note.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
        p.SetSizer(s)
        self.book.AddPage(p, _("General"))
        pages = {"general": 0}
        if hasattr(parent, "accounts"):          # the main window: also the account pages
            from .accountcenter import NETS, AccountPages
            acc = AccountPages(self, parent, self._run)
            pages["accounts"] = self.book.GetPageCount()
            self.book.AddPage(acc.overview(self.book), _("Accounts"))
            for net, name in NETS:
                pages[net] = self.book.GetPageCount()
                self.book.AddSubPage(acc.page(self.book, net), name)
            self.book.ExpandNode(pages["accounts"])
            self.timer = wx.Timer(self)            # the account pages follow the connections live
            self.Bind(wx.EVT_TIMER, lambda _e: acc.refresh(), self.timer)
            self.timer.Start(1000)
            self.Bind(wx.EVT_WINDOW_DESTROY, self._on_destroy)
        self.book.GetTreeCtrl().SetMinSize(self.FromDIP(wx.Size(150, -1)))
        outer = wx.BoxSizer(wx.VERTICAL)        # buttons belong to the dialog, not to the pages
        outer.Add(self.book, 1, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.TOP, 12)
        outer.Add(self.CreateStdDialogButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 12)
        self.SetSizerAndFit(outer)
        self.book.SetSelection(pages.get(page, 0))
        self.CentreOnParent()

    def _on_destroy(self, e):
        if e.GetEventObject() is self:
            self.timer.Stop()
        e.Skip()

    def _run(self, fn):
        """An account button: close (as OK) and do fn afterwards, never a window on top of this one."""
        self.action = fn
        self.EndModal(wx.ID_OK)

    def apply(self, cfg):
        cfg["scheme"] = self.scheme_keys[self.scheme.GetSelection()]
        cfg["language"] = self.languages[self.language.GetSelection()][0]
        cfg["font_size"] = self.font.GetValue()
        cfg["emoji_style"] = self.emoji_keys[self.emoji.GetSelection()]
        cfg["spell_check"] = self.spell.GetValue()
        chosen = [self.spell_tags[i] for i in self.langs.GetCheckedItems()]
        cfg["spell_langs"] = chosen or None
        cfg["notify"] = self.notify.GetValue()
        cfg["auto_open_private"] = self.auto.GetValue()
        cfg["tray"] = self.tray.GetValue()
        cfg["minimize_to_tray"] = self.min_tray.GetValue()
        cfg["close_to_tray"] = self.close_tray.GetValue()
        cfg["show_time"] = self.time.GetValue()
        cfg["keep_deleted"] = self.keep_deleted.GetValue()
        cfg["stalk_words"] = [w.strip() for w in self.stalk.GetValue().split(",") if w.strip()]
        cfg["tab_dblclick"] = self.dclick_keys[self.dclick.GetSelection()]
